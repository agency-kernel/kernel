//! S5 spike: a WASM plugin host (wasmtime, component model) with declared scopes and per-call limits.
//!
//! Per call: a fresh `Store` (fuel budget, epoch deadline, memory limiter, host-byte budget), an instance from a
//! pre-linked `InstancePre`, one export call, then the store is dropped. Nothing survives between calls, so one
//! tenant's call can never observe another's state. Host functions are only the narrow WIT door (`host`
//! interface), written against the guest's memory (`WasmStr`, `WasmList`) so every length is checked before the
//! host copies a byte.

pub mod data;
pub mod manifest;
pub mod reason;

use crate::data::{Data, Principal};
use crate::manifest::Manifest;
use crate::reason::{clip, Reason, Refusal, DETAIL_MAX};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use wasmtime::component::{
    Component, ComponentType, HasSelf, Lift, Linker, LinkerInstance, WasmList, WasmStr,
};
use wasmtime::{
    AsContext, Config, Engine, InstanceAllocationStrategy, PoolingAllocationConfig, ResourceLimiter, Store,
    StoreContextMut, Trap,
};

pub mod bind {
    pub mod scorer {
        wasmtime::component::bindgen!({ world: "scorer", path: "wit" });
    }
    pub mod handler {
        wasmtime::component::bindgen!({ world: "event-handler", path: "wit" });
    }
    pub mod clock {
        wasmtime::component::bindgen!({
            world: "clock-reader",
            path: "wit",
            imports: { default: trappable },
            with: {
                "agency:plugin/types": super::handler::agency::plugin::types,
                "agency:plugin/host": super::handler::agency::plugin::host,
            },
        });
    }
}

pub use bind::handler::agency::plugin::types::{Event, Field, Level, Row};
pub use bind::scorer::exports::agency::plugin::matching::{Beneficiary, Candidate};

const HOST_IFACE: &str = "agency:plugin/host@0.1.0";
const TYPES_IFACE: &str = "agency:plugin/types@0.1.0";
const WALL_CLOCK_IFACE: &str = "wasi:clocks/wall-clock@0.2.0";
const LOG_LINE_MAX: usize = 1024;
/// Collection names and ids a plugin may pass to the query port.
const NAME_MAX: usize = 64;
const ID_MAX: usize = 128;
const EVENT_FIELDS_MAX: usize = 64;
/// Epoch tick: the wall-clock deadline resolution.
const EPOCH_TICK: Duration = Duration::from_millis(1);

#[derive(Clone, Copy, Debug)]
pub struct HostConfig {
    /// Pooling instance allocator (pre-reserved slots) instead of on-demand mmap per instance.
    pub pooling: bool,
    /// Fuel metering (deterministic CPU budget). Epoch deadline is always on.
    pub fuel: bool,
}

impl Default for HostConfig {
    fn default() -> Self {
        HostConfig { pooling: true, fuel: true }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EmittedEvent {
    pub tenant: String,
    pub plugin: String,
    pub name: String,
    pub payload: Vec<(String, String)>,
}

#[derive(Debug)]
pub struct Outcome<T> {
    pub value: T,
    pub fuel_used: u64,
    pub events: Vec<EmittedEvent>,
    pub logs: Vec<String>,
    pub logs_dropped: usize,
    /// Host-side notes, e.g. records the plugin asked for and could not see.
    pub audit: Vec<String>,
    pub peak_memory: usize,
    /// Bytes the host copied out of the guest during the call (charged against `max_host_bytes`).
    pub host_bytes: usize,
}

pub type CallResult<T> = Result<Outcome<T>, Refusal>;

// ---------------------------------------------------------------------------------------------------------
// Per-call state

pub struct Limiter {
    max_memory: usize,
    pub hit: bool,
    pub peak: usize,
}

impl ResourceLimiter for Limiter {
    // A refused grow is not a trap: the guest may recover (`try_reserve`). The memory code is only given when
    // the call then dies on the abort that follows an unrecovered allocation failure (see `classify`).
    fn memory_growing(&mut self, _current: usize, desired: usize, _max: Option<usize>) -> wasmtime::Result<bool> {
        if desired > self.max_memory {
            self.hit = true;
            return Ok(false);
        }
        self.peak = self.peak.max(desired);
        Ok(true)
    }
    fn table_growing(&mut self, _current: usize, desired: usize, _max: Option<usize>) -> wasmtime::Result<bool> {
        Ok(desired <= 10_000)
    }
    fn instances(&self) -> usize {
        8
    }
    fn tables(&self) -> usize {
        8
    }
    fn memories(&self) -> usize {
        2
    }
}

pub struct CallState {
    tenant: String,
    principal: Principal,
    manifest: Arc<Manifest>,
    data: Arc<Data>,
    limiter: Limiter,
    /// Wall-clock deadline of the call, also enforced inside host functions (the epoch cannot interrupt them).
    deadline: Instant,
    denial: Option<(Reason, String)>,
    events: Vec<EmittedEvent>,
    logs: Vec<String>,
    logs_dropped: usize,
    audit: Vec<String>,
    output: Option<String>,
    host_bytes: usize,
}

impl CallState {
    fn deny<T>(&mut self, reason: Reason, detail: &str) -> wasmtime::Result<T> {
        let detail = clip(detail, DETAIL_MAX);
        self.host_bytes += detail.len();
        let msg = format!("{} {{{detail}}}", reason.code());
        self.denial = Some((reason, detail));
        Err(wasmtime::format_err!("{msg}"))
    }

    /// Charge `n` bytes about to be copied out of the guest. Refuses before the copy.
    fn charge(&mut self, n: usize) -> wasmtime::Result<()> {
        let max = self.manifest.limits.max_host_bytes;
        if self.host_bytes + n > max {
            let d = format!("{} + {n} > {max}", self.host_bytes);
            return self.deny(Reason::HostBudgetExceeded, &d);
        }
        self.host_bytes += n;
        Ok(())
    }

    fn check_deadline(&mut self, what: &str) -> wasmtime::Result<()> {
        if Instant::now() >= self.deadline {
            let d = format!("{} ms at {what}", self.manifest.limits.timeout_ms);
            return self.deny(Reason::DeadlineExceeded, &d);
        }
        Ok(())
    }
}

/// Length of a guest string, read in place (no host copy).
fn guest_len(cx: &StoreContextMut<'_, CallState>, s: &WasmStr) -> wasmtime::Result<usize> {
    Ok(s.to_str(cx.as_context())?.len())
}

/// Copy a guest string whose length was already checked.
fn guest_copy(cx: &StoreContextMut<'_, CallState>, s: &WasmStr) -> wasmtime::Result<String> {
    Ok(s.to_str(cx.as_context())?.into_owned())
}

/// Clipped preview of a guest string (copies at most `max` bytes).
fn guest_preview(cx: &StoreContextMut<'_, CallState>, s: &WasmStr, max: usize) -> wasmtime::Result<String> {
    Ok(clip(&s.to_str(cx.as_context())?, max))
}

/// Event payload field as it sits in guest memory.
#[derive(ComponentType, Lift)]
#[component(record)]
struct GuestField {
    name: WasmStr,
    value: WasmStr,
}

/// The `agency:plugin/host` door. Each function checks deadline, scope and lengths before copying.
fn link_host(mut i: LinkerInstance<'_, CallState>) -> wasmtime::Result<()> {
    i.func_wrap(
        "query-record",
        |mut cx: StoreContextMut<'_, CallState>, (collection, id): (WasmStr, WasmStr)| -> wasmtime::Result<(Option<Row>,)> {
            cx.data_mut().check_deadline("query-record")?;
            let (cl, il) = (guest_len(&cx, &collection)?, guest_len(&cx, &id)?);
            if cl > NAME_MAX {
                let p = guest_preview(&cx, &collection, 32)?;
                return cx.data_mut().deny(Reason::ScopeDenied, &format!("read:{p} ({cl} bytes)"));
            }
            cx.data_mut().charge(cl)?;
            let collection = guest_copy(&cx, &collection)?;
            let scope = format!("read:{collection}");
            if !cx.data().manifest.has_scope(&scope) {
                return cx.data_mut().deny(Reason::ScopeDenied, &scope);
            }
            if il > ID_MAX {
                // An id longer than any real id: nothing to find, nothing to copy.
                cx.data_mut().audit.push(format!("query {collection}/<{il} bytes>: not visible"));
                return Ok((None,));
            }
            cx.data_mut().charge(il)?;
            let id = guest_copy(&cx, &id)?;
            let st = cx.data_mut();
            match st.data.query_until(&st.tenant, &st.principal, &collection, &id, st.deadline) {
                Err(_) => {
                    let d = format!("{} ms in query port", st.manifest.limits.timeout_ms);
                    st.deny(Reason::DeadlineExceeded, &d)
                }
                Ok(Some(r)) => Ok((Some(Row {
                    collection: r.collection,
                    id: r.id,
                    fields: r.fields.into_iter().map(|(name, value)| Field { name, value }).collect(),
                }),)),
                Ok(None) => {
                    st.audit.push(format!("query {collection}/{}: not visible", clip(&id, 64)));
                    Ok((None,))
                }
            }
        },
    )?;
    i.func_wrap(
        "emit-event",
        |mut cx: StoreContextMut<'_, CallState>, (name, payload): (WasmStr, WasmList<GuestField>)| -> wasmtime::Result<()> {
            cx.data_mut().check_deadline("emit-event")?;
            if !cx.data().manifest.has_scope("emit:events") {
                return cx.data_mut().deny(Reason::ScopeDenied, "emit:events");
            }
            let (max_bytes, max_events) =
                (cx.data().manifest.limits.max_event_bytes, cx.data().manifest.limits.max_events);
            if cx.data().events.len() >= max_events {
                return cx.data_mut().deny(Reason::TooManyEvents, &format!("max {max_events}"));
            }
            if payload.len() > EVENT_FIELDS_MAX {
                let d = format!("{} fields > {EVENT_FIELDS_MAX}", payload.len());
                return cx.data_mut().deny(Reason::OutputTooLarge, &d);
            }
            let fields: Vec<GuestField> = payload.iter(&mut cx)?.collect::<wasmtime::Result<_>>()?;
            let mut size = guest_len(&cx, &name)?;
            for f in &fields {
                size += guest_len(&cx, &f.name)? + guest_len(&cx, &f.value)?;
            }
            if size > max_bytes {
                return cx.data_mut().deny(Reason::OutputTooLarge, &format!("event {size} > {max_bytes}"));
            }
            cx.data_mut().charge(size)?;
            let name = guest_copy(&cx, &name)?;
            let mut out = Vec::with_capacity(fields.len());
            for f in &fields {
                out.push((guest_copy(&cx, &f.name)?, guest_copy(&cx, &f.value)?));
            }
            let st = cx.data_mut();
            st.events.push(EmittedEvent {
                tenant: st.tenant.clone(),
                plugin: st.manifest.id.clone(),
                name,
                payload: out,
            });
            Ok(())
        },
    )?;
    i.func_wrap(
        "log",
        |mut cx: StoreContextMut<'_, CallState>, (level, message): (Level, WasmStr)| -> wasmtime::Result<()> {
            if cx.data().logs.len() >= cx.data().manifest.limits.max_log_lines {
                cx.data_mut().logs_dropped += 1;
                return Ok(());
            }
            let line = guest_preview(&cx, &message, LOG_LINE_MAX)?;
            let st = cx.data_mut();
            if st.host_bytes + line.len() > st.manifest.limits.max_host_bytes {
                st.logs_dropped += 1;
                return Ok(());
            }
            st.host_bytes += line.len();
            let level = match level {
                Level::Debug => "debug",
                Level::Info => "info",
                Level::Warn => "warn",
                Level::Error => "error",
            };
            st.logs.push(format!("{level}: {line}"));
            Ok(())
        },
    )?;
    i.func_wrap(
        "set-output",
        |mut cx: StoreContextMut<'_, CallState>, (text,): (WasmStr,)| -> wasmtime::Result<()> {
            let n = guest_len(&cx, &text)?;
            let max = cx.data().manifest.limits.max_output_bytes;
            if n > max {
                return cx.data_mut().deny(Reason::OutputTooLarge, &format!("{n} > {max}"));
            }
            cx.data_mut().charge(n)?;
            let s = guest_copy(&cx, &text)?;
            cx.data_mut().output = Some(s);
            Ok(())
        },
    )?;
    Ok(())
}

impl bind::handler::agency::plugin::types::Host for CallState {}

type Datetime = bind::clock::wasi::clocks::wall_clock::Datetime;

impl bind::clock::wasi::clocks::wall_clock::Host for CallState {
    // Coarsened to whole seconds: enough for business logic, useless as a timing side channel.
    fn now(&mut self) -> wasmtime::Result<Datetime> {
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
        Ok(Datetime { seconds: secs, nanoseconds: 0 })
    }
    fn resolution(&mut self) -> wasmtime::Result<Datetime> {
        Ok(Datetime { seconds: 1, nanoseconds: 0 })
    }
}

// ---------------------------------------------------------------------------------------------------------
// Registry: loaded plugins (by digest), versions, publishers, installs

enum Pre {
    Scorer(bind::scorer::ScorerPre<CallState>),
    Handler(bind::handler::EventHandlerPre<CallState>),
    Clock(bind::clock::ClockReaderPre<CallState>),
}

pub struct Loaded {
    pub manifest: Arc<Manifest>,
    pub digest: String,
    pub imports: Vec<String>,
    pre: Pre,
}

#[derive(Clone, Debug)]
pub struct Install {
    pub id: String,
    pub version: String,
    /// What the tenant consented to: code and manifest (scopes, limits).
    pub digest: String,
    pub enabled: bool,
}

#[derive(Default)]
struct Registry {
    /// Loaded entries by digest: an old digest stays usable while tenants pin it.
    loaded: HashMap<String, Arc<Loaded>>,
    /// id@version -> digest. A version is immutable once published, even after unload.
    versions: HashMap<(String, String), String>,
    /// id -> publisher that owns it.
    publishers: HashMap<String, String>,
    /// Global kill switch per digest.
    killed: HashSet<String>,
    /// (tenant, id) -> install.
    installs: HashMap<(String, String), Install>,
}

pub struct Host {
    engine: Engine,
    cfg: HostConfig,
    data: Arc<Data>,
    reg: RwLock<Registry>,
    /// Events of successful calls (the outbox, ADR 007). A failed call adds nothing.
    outbox: Mutex<Vec<EmittedEvent>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Host {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Plugin digest: SHA-256 over the canonical manifest and the component bytes.
pub fn digest(manifest: &Manifest, bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    let m = manifest.canonical();
    h.update((m.len() as u64).to_le_bytes());
    h.update(&m);
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

impl Host {
    pub fn new(cfg: HostConfig, data: Arc<Data>) -> wasmtime::Result<Self> {
        let mut c = Config::new();
        c.wasm_component_model(true);
        c.consume_fuel(cfg.fuel);
        c.epoch_interruption(true);
        if cfg.pooling {
            let mut p = PoolingAllocationConfig::default();
            p.total_component_instances(256);
            p.total_core_instances(256);
            p.total_memories(256);
            p.total_tables(256);
            p.max_memory_size(manifest::MAX_MEMORY);
            c.allocation_strategy(InstanceAllocationStrategy::Pooling(p));
        } else {
            c.allocation_strategy(InstanceAllocationStrategy::OnDemand);
        }
        let engine = Engine::new(&c)?;
        let stop = Arc::new(AtomicBool::new(false));
        {
            let engine = engine.clone();
            let stop = stop.clone();
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    std::thread::sleep(EPOCH_TICK);
                    engine.increment_epoch();
                }
            });
        }
        Ok(Host { engine, cfg, data, reg: Default::default(), outbox: Default::default(), stop })
    }

    pub fn config(&self) -> HostConfig {
        self.cfg
    }

    pub fn data(&self) -> &Arc<Data> {
        &self.data
    }

    pub fn outbox(&self) -> Vec<EmittedEvent> {
        self.outbox.lock().unwrap().clone()
    }

    /// Publish (compile, check imports, pre-link) one plugin version. Returns its digest.
    /// An id belongs to its first publisher; a published id@version can never change.
    pub fn load(&self, publisher: &str, manifest: Manifest, bytes: &[u8]) -> Result<String, Refusal> {
        manifest.validate()?;
        let digest = digest(&manifest, bytes);
        {
            let reg = self.reg.read().unwrap();
            if let Some(owner) = reg.publishers.get(&manifest.id) {
                if owner != publisher {
                    return Err(Refusal::new(Reason::PublisherMismatch, format!("{} owned by {owner}", manifest.id)));
                }
            }
            match reg.versions.get(&(manifest.id.clone(), manifest.version.clone())) {
                Some(d) if *d != digest => {
                    return Err(Refusal::new(
                        Reason::VersionExists,
                        format!("{}@{}", manifest.id, manifest.version),
                    ))
                }
                Some(_) if reg.loaded.contains_key(&digest) => return Ok(digest),
                _ => {}
            }
        }
        let loaded = self.compile(manifest, bytes, digest.clone())?;
        let mut reg = self.reg.write().unwrap();
        // Re-check under the write lock (two publishes racing for the same version).
        let key = (loaded.manifest.id.clone(), loaded.manifest.version.clone());
        if let Some(d) = reg.versions.get(&key) {
            if *d != digest {
                return Err(Refusal::new(Reason::VersionExists, format!("{}@{}", key.0, key.1)));
            }
        }
        if let Some(owner) = reg.publishers.get(&key.0) {
            if owner != publisher {
                return Err(Refusal::new(Reason::PublisherMismatch, format!("{} owned by {owner}", key.0)));
            }
        }
        reg.publishers.insert(key.0.clone(), publisher.to_string());
        reg.versions.insert(key, digest.clone());
        reg.loaded.insert(digest.clone(), Arc::new(loaded));
        Ok(digest)
    }

    fn compile(&self, manifest: Manifest, bytes: &[u8], digest: String) -> Result<Loaded, Refusal> {
        let component = Component::new(&self.engine, bytes)
            .map_err(|e| Refusal::new(Reason::ComponentInvalid, format!("{e:#}")))?;

        // 1. Import check: the component may import only what its manifest declares.
        let mut allowed: HashSet<&str> = HashSet::from([TYPES_IFACE]);
        if manifest.world == "event-handler" || manifest.world == "clock-reader" {
            allowed.insert(HOST_IFACE);
        }
        if manifest.wasi.iter().any(|w| w == "wasi:clocks/wall-clock") {
            allowed.insert(WALL_CLOCK_IFACE);
        }
        let ty = component.component_type();
        let imports: Vec<String> = ty.imports(&self.engine).map(|(name, _)| name.to_string()).collect();
        for name in &imports {
            if !allowed.contains(name.as_str()) {
                return Err(Refusal::new(Reason::ImportDenied, name));
            }
        }

        // 2. Per-plugin linker: only the interfaces of its world (second wall if the check above were wrong).
        let mut linker: Linker<CallState> = Linker::new(&self.engine);
        let link_err = |e: wasmtime::Error| Refusal::new(Reason::ComponentInvalid, format!("{e:#}"));
        let pre = match manifest.world.as_str() {
            "scorer" => {
                let ip = linker.instantiate_pre(&component).map_err(link_err)?;
                Pre::Scorer(bind::scorer::ScorerPre::new(ip).map_err(link_err)?)
            }
            "event-handler" => {
                linker.instance(TYPES_IFACE).map_err(link_err)?;
                link_host(linker.instance(HOST_IFACE).map_err(link_err)?).map_err(link_err)?;
                let ip = linker.instantiate_pre(&component).map_err(link_err)?;
                Pre::Handler(bind::handler::EventHandlerPre::new(ip).map_err(link_err)?)
            }
            "clock-reader" => {
                linker.instance(TYPES_IFACE).map_err(link_err)?;
                link_host(linker.instance(HOST_IFACE).map_err(link_err)?).map_err(link_err)?;
                bind::clock::wasi::clocks::wall_clock::add_to_linker::<_, HasSelf<_>>(&mut linker, |s| s)
                    .map_err(link_err)?;
                let ip = linker.instantiate_pre(&component).map_err(link_err)?;
                Pre::Clock(bind::clock::ClockReaderPre::new(ip).map_err(link_err)?)
            }
            w => return Err(Refusal::new(Reason::ManifestInvalid, format!("world {w}"))),
        };
        Ok(Loaded { manifest: Arc::new(manifest), digest, imports, pre })
    }

    pub fn digest_of(&self, id: &str, version: &str) -> Option<String> {
        self.reg.read().unwrap().versions.get(&(id.into(), version.into())).cloned()
    }

    pub fn loaded_imports(&self, id: &str, version: &str) -> Option<Vec<String>> {
        let reg = self.reg.read().unwrap();
        let d = reg.versions.get(&(id.into(), version.into()))?;
        reg.loaded.get(d).map(|l| l.imports.clone())
    }

    /// Install, upgrade or roll back for a tenant: the tenant consents to one digest (code + manifest).
    /// A re-install keeps the tenant's enabled/disabled state; only `set_enabled` changes it.
    pub fn install(&self, tenant: &str, digest: &str) -> Result<(), Refusal> {
        let mut reg = self.reg.write().unwrap();
        let l = reg
            .loaded
            .get(digest)
            .cloned()
            .ok_or_else(|| Refusal::new(Reason::VersionNotLoaded, digest))?;
        let key = (tenant.to_string(), l.manifest.id.clone());
        let enabled = reg.installs.get(&key).map(|i| i.enabled).unwrap_or(true);
        reg.installs.insert(
            key,
            Install { id: l.manifest.id.clone(), version: l.manifest.version.clone(), digest: digest.into(), enabled },
        );
        Ok(())
    }

    pub fn installed(&self, tenant: &str, id: &str) -> Option<Install> {
        self.reg.read().unwrap().installs.get(&(tenant.into(), id.into())).cloned()
    }

    /// Kill switch per tenant.
    pub fn set_enabled(&self, tenant: &str, id: &str, enabled: bool) {
        if let Some(i) = self.reg.write().unwrap().installs.get_mut(&(tenant.into(), id.into())) {
            i.enabled = enabled;
        }
    }

    /// Global kill switch for one digest (every tenant that pins it).
    pub fn set_killed(&self, digest: &str, killed: bool) {
        let mut reg = self.reg.write().unwrap();
        if killed {
            reg.killed.insert(digest.into());
        } else {
            reg.killed.remove(digest);
        }
    }

    /// Unload a digest. Refused while a tenant pins it. The id@version stays reserved.
    pub fn unload(&self, digest: &str) -> Result<(), Refusal> {
        let mut reg = self.reg.write().unwrap();
        if let Some(i) = reg.installs.values().find(|i| i.digest == digest) {
            return Err(Refusal::new(Reason::InUse, format!("{}@{} pinned", i.id, i.version)));
        }
        reg.loaded.remove(digest).map(|_| ()).ok_or_else(|| Refusal::new(Reason::VersionNotLoaded, digest))
    }

    fn resolve(&self, tenant: &str, p: &Principal, id: &str) -> Result<Arc<Loaded>, Refusal> {
        if p.tenant != tenant {
            return Err(Refusal::new(Reason::TenantMismatch, format!("{} != {tenant}", p.tenant)));
        }
        let reg = self.reg.read().unwrap();
        let inst = reg.installs.get(&(tenant.into(), id.into())).ok_or_else(|| Refusal::new(Reason::NotInstalled, id))?;
        if !inst.enabled {
            return Err(Refusal::new(Reason::Disabled, id));
        }
        if reg.killed.contains(&inst.digest) {
            return Err(Refusal::new(Reason::Killed, format!("{id}@{}", inst.version)));
        }
        reg.loaded
            .get(&inst.digest)
            .cloned()
            .ok_or_else(|| Refusal::new(Reason::VersionNotLoaded, format!("{id}@{}", inst.version)))
    }

    fn store(&self, l: &Loaded, tenant: &str, p: &Principal) -> Store<CallState> {
        let limits = &l.manifest.limits;
        let st = CallState {
            tenant: tenant.into(),
            principal: p.clone(),
            manifest: l.manifest.clone(),
            data: self.data.clone(),
            limiter: Limiter { max_memory: limits.memory_bytes, hit: false, peak: 0 },
            deadline: Instant::now() + Duration::from_millis(limits.timeout_ms),
            denial: None,
            events: Vec::new(),
            logs: Vec::new(),
            logs_dropped: 0,
            audit: Vec::new(),
            output: None,
            host_bytes: 0,
        };
        let mut store = Store::new(&self.engine, st);
        store.limiter(|s| &mut s.limiter);
        if self.cfg.fuel {
            store.set_fuel(limits.fuel).expect("fuel enabled");
        }
        store.set_epoch_deadline(limits.timeout_ms.max(1));
        store
    }

    fn finish<T>(&self, l: &Loaded, store: Store<CallState>, r: wasmtime::Result<T>) -> Result<(T, CallState, u64), Refusal> {
        let fuel_used = if self.cfg.fuel { l.manifest.limits.fuel - store.get_fuel().unwrap_or(0) } else { 0 };
        let st = store.into_data();
        match r {
            Ok(v) => Ok((v, st, fuel_used)),
            // Events emitted before a failure are dropped with the store: a failed call has no effects.
            Err(e) => {
                let (reason, detail) = classify(&e, &st);
                Err(Refusal::new(reason, detail).with_fuel(fuel_used))
            }
        }
    }

    fn outcome<T>(value: T, st: CallState, fuel_used: u64) -> Outcome<T> {
        Outcome {
            value,
            fuel_used,
            events: st.events,
            logs: st.logs,
            logs_dropped: st.logs_dropped,
            audit: st.audit,
            peak_memory: st.limiter.peak,
            host_bytes: st.host_bytes,
        }
    }

    fn scorer(&self, tenant: &str, p: &Principal, id: &str) -> Result<Arc<Loaded>, Refusal> {
        let l = self.resolve(tenant, p, id)?;
        if !l.manifest.hooks.iter().any(|h| h == "matching.score") || !matches!(l.pre, Pre::Scorer(_)) {
            return Err(Refusal::new(Reason::HookNotDeclared, "matching.score"));
        }
        if !l.manifest.has_scope("score:matching") {
            return Err(Refusal::new(Reason::ScopeDenied, "score:matching"));
        }
        Ok(l)
    }

    fn check_scores(scores: &[f32], n: usize, fuel: u64) -> Result<(), Refusal> {
        if scores.len() != n || scores.iter().any(|s| !s.is_finite()) {
            return Err(Refusal::new(Reason::OutputInvalid, format!("{} scores for {n} candidates", scores.len()))
                .with_fuel(fuel));
        }
        Ok(())
    }

    /// `matching.score` hook. The scorer world has no imports, so its only output is the returned list; the
    /// host's copy of it is bounded by the guest memory cap (`memory_bytes`) and checked against `n` here.
    pub fn score(
        &self,
        tenant: &str,
        p: &Principal,
        id: &str,
        who: Beneficiary,
        candidates: &[Candidate],
    ) -> CallResult<Vec<f32>> {
        let l = self.scorer(tenant, p, id)?;
        let Pre::Scorer(pre) = &l.pre else { unreachable!() };
        let mut store = self.store(&l, tenant, p);
        let r = pre
            .instantiate(&mut store)
            .and_then(|b| b.agency_plugin_matching().call_score(&mut store, who, candidates));
        let (scores, st, fuel) = self.finish(&l, store, r)?;
        Self::check_scores(&scores, candidates.len(), fuel)?;
        Ok(Self::outcome(scores, st, fuel))
    }

    /// Like `score`, but one call per candidate on ONE instance: the cost of not batching. Bench only.
    #[cfg(feature = "bench")]
    pub fn score_unbatched(
        &self,
        tenant: &str,
        p: &Principal,
        id: &str,
        who: Beneficiary,
        candidates: &[Candidate],
    ) -> CallResult<Vec<f32>> {
        let l = self.scorer(tenant, p, id)?;
        let Pre::Scorer(pre) = &l.pre else { unreachable!() };
        let mut store = self.store(&l, tenant, p);
        let r = pre.instantiate(&mut store).and_then(|b| {
            let mut all = Vec::with_capacity(candidates.len());
            for c in candidates {
                all.extend(b.agency_plugin_matching().call_score(&mut store, who, std::slice::from_ref(c))?);
            }
            Ok(all)
        });
        let (scores, st, fuel) = self.finish(&l, store, r)?;
        Self::check_scores(&scores, candidates.len(), fuel)?;
        Ok(Self::outcome(scores, st, fuel))
    }

    /// Event hook. The result text arrives through `host.set-output` (bounded before copy).
    pub fn on_event(&self, tenant: &str, p: &Principal, id: &str, e: &Event) -> CallResult<String> {
        let l = self.resolve(tenant, p, id)?;
        if !l.manifest.serves_event(&e.name) {
            return Err(Refusal::new(Reason::HookNotDeclared, format!("event:{}", e.name)));
        }
        let mut store = self.store(&l, tenant, p);
        let r = match &l.pre {
            Pre::Handler(pre) => {
                pre.instantiate(&mut store).and_then(|b| b.agency_plugin_handler().call_on_event(&mut store, e))
            }
            Pre::Clock(pre) => {
                pre.instantiate(&mut store).and_then(|b| b.agency_plugin_handler().call_on_event(&mut store, e))
            }
            Pre::Scorer(_) => return Err(Refusal::new(Reason::HookNotDeclared, format!("event:{}", e.name))),
        };
        let (res, mut st, fuel) = self.finish(&l, store, r)?;
        let text = st.output.take().unwrap_or_default();
        if res.is_err() {
            return Err(Refusal::new(Reason::ReturnedError, text).with_fuel(fuel));
        }
        self.outbox.lock().unwrap().extend(st.events.iter().cloned());
        Ok(Self::outcome(text, st, fuel))
    }
}

fn classify(e: &wasmtime::Error, st: &CallState) -> (Reason, String) {
    if let Some((r, d)) = &st.denial {
        return (*r, d.clone());
    }
    match e.downcast_ref::<Trap>() {
        Some(Trap::OutOfFuel) => (Reason::FuelExhausted, format!("{}", st.manifest.limits.fuel)),
        Some(Trap::Interrupt) => (Reason::DeadlineExceeded, format!("{} ms", st.manifest.limits.timeout_ms)),
        // A Rust guest that cannot allocate aborts (`unreachable`). Only that trap, after a refused grow, is a
        // memory-limit stop; a later unrelated trap keeps its own code.
        Some(Trap::UnreachableCodeReached) if st.limiter.hit => {
            (Reason::MemoryLimit, format!("> {} bytes", st.limiter.max_memory))
        }
        Some(Trap::UnreachableCodeReached) => (Reason::Panicked, "unreachable".into()),
        Some(t) => (Reason::Trapped, format!("{t}")),
        None => (Reason::Trapped, format!("{e:#}")),
    }
}

// ---------------------------------------------------------------------------------------------------------
// Fixtures shared by tests and the bench

pub mod fixtures {
    use super::*;

    pub fn plugins_dir() -> PathBuf {
        std::env::var_os("S5_PLUGINS")
            .map(PathBuf::from)
            .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("plugins-out"))
    }

    pub fn manifests_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("manifests")
    }

    pub fn manifest(name: &str) -> Manifest {
        let json = std::fs::read_to_string(manifests_dir().join(format!("{name}.json"))).expect("manifest file");
        Manifest::parse(&json).expect("valid manifest")
    }

    pub fn bytes(m: &Manifest) -> Vec<u8> {
        let p = plugins_dir().join(&m.component);
        std::fs::read(&p).unwrap_or_else(|_| panic!("missing {} (run ./build-plugins.sh)", p.display()))
    }

    /// Fixture publisher: the id's prefix (`acme.score` -> `acme`).
    pub fn publisher_of(id: &str) -> &str {
        id.split('.').next().unwrap_or(id)
    }

    /// Publish a manifest's plugin and install it for the given tenants. Returns the digest.
    pub fn load_install(h: &Host, name: &str, tenants: &[&str]) -> Result<String, Refusal> {
        let m = manifest(name);
        let publisher = publisher_of(&m.id).to_string();
        let b = bytes(&m);
        let d = h.load(&publisher, m, &b)?;
        for t in tenants {
            h.install(t, &d)?;
        }
        Ok(d)
    }

    /// Deterministic candidates (LCG).
    pub fn candidates(n: usize, seed: u64) -> Vec<Candidate> {
        let mut s = seed;
        let mut next = || {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (s >> 33) as u32
        };
        (0..n)
            .map(|i| Candidate {
                id: i as u64,
                level: (next() % 6) as u8,
                subjects: ((next() as u64) << 32) | next() as u64,
                gender: (next() % 3) as u8,
                lat: 48.0 + (next() % 1000) as f32 / 1000.0,
                lon: 2.0 + (next() % 1000) as f32 / 1000.0,
                load: (next() % 100) as f32 / 100.0,
                rating: (next() % 50) as f32 / 10.0,
            })
            .collect()
    }

    pub fn beneficiary() -> Beneficiary {
        Beneficiary { level: 3, subjects: 0b1011_0110, preferred_gender: 2, lat: 48.5, lon: 2.5 }
    }

    pub fn event(name: &str, subject: &str) -> Event {
        Event { name: name.into(), subject_id: subject.into(), payload: vec![] }
    }
}
