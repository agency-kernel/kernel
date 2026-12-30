//! The platform's values of the declared config keys (ADR 029 item 5): what operators set, for every tenant, inside the
//! bounds each key declares. A `ceiling` key's platform value stays the most a pack or a tenant can have.
//!
//! - **One document, versioned.** A change writes the next version and its audit rows in one platform transaction; a
//!   change computed from an older version is refused (`record.stale`). Before the first one, the host's own values hold.
//! - **Read live enough.** Each server keeps the newest version in memory: background work reads it again every round
//!   (a paused flow stops at the next round), a request when the copy is older than the placement cache's time.
//! - **Only what a running server reads.** A key read once at start-up is shown, not editable: a change that does
//!   nothing until a restart would look like one that worked.
//! - **No secret.** A secret key's platform value stays with the host (ADR 034): never editable.
//!
//! A version holds editable keys only. Every other key's platform value is the host's, whatever the version.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{LazyLock, RwLock};
use std::time::{Duration, Instant};

use kernel_api::{ConfigKey, PortResult, Reason};
use manifest::{KeyDecl, KeyType, Scope};
use serde_json::Value as J;
use tokio_postgres::types::ToSql;

use super::audit::Why;
use super::tx::PlatformTx;
use super::{Operator, access};
use crate::error::refused;
use crate::limits::Limits;
use crate::{DbResult, Kernel, KernelError};

/// Emitted by `kernel::schema` after the audit log; the same text as the migration.
pub(crate) const VALUES_SQL: &str = r#"-- Platform values (ADR 029 item 5): each row is one version of all the values operators set, the newest one holds.
-- Append-only, so the history stays; the reason and the change by key are in the audit log.
CREATE TABLE IF NOT EXISTS platform_values (
  version bigint PRIMARY KEY CHECK (version > 0),
  config jsonb NOT NULL CHECK (jsonb_typeof(config) = 'object'),
  set_at timestamptz NOT NULL DEFAULT now(),
  set_by uuid NOT NULL
);
REVOKE ALL ON platform_values FROM kernel_app;
GRANT SELECT, INSERT ON platform_values TO kernel_app;
"#;

const NEWEST: &str =
    "SELECT version, config FROM public.platform_values ORDER BY version DESC LIMIT 1";
/// Adds the next version only; a second writer of the same one adds nothing.
const ADD: &str = "INSERT INTO public.platform_values (version, config, set_by) VALUES ($1, $2, $3) \
     ON CONFLICT (version) DO NOTHING RETURNING version";

pub(super) fn static_sql() -> [&'static str; 2] {
    [NEWEST, ADD]
}

/// Platform keys a server reads once, when it starts: sign-in's (`SignIn::from_env`), which reads them through
/// `Kernel::setting_at_start`. The kernel's own are `Limits::keys`.
const SERVER_START: [&str; 8] = [
    "identity.jwks_cache_seconds",
    "identity.jwks_refetch_seconds",
    "identity.token_leeway_seconds",
    "identity.jwks_max_bytes",
    "identity.jwks_fetch_timeout_seconds",
    "identity.redeem_per_minute_subject",
    "identity.redeem_per_minute_address",
    "identity.redeem_limiter_keys_max",
];

static AT_START: LazyLock<BTreeSet<&'static str>> =
    LazyLock::new(|| Limits::keys().into_iter().chain(SERVER_START).collect());

/// Whether a change takes effect in running servers and may be kept in the table.
fn editable(d: &KeyDecl) -> bool {
    !d.secret && !AT_START.contains(d.key.as_str())
}

type Values = BTreeMap<String, J>;

/// The platform level of the config: the host's own values, replaced by the newest version once there is one.
#[derive(Default)]
pub(crate) struct PlatformValues {
    /// The host's values of editable keys: they hold until the first version, which starts from them.
    host: Values,
    /// The host's values of the other keys: they hold whatever the version, and no version copies them.
    own: Values,
    stored: RwLock<Option<Stored>>,
}

struct Stored {
    read: Instant,
    /// 0: no version yet.
    version: i64,
    values: Values,
}

/// A looked-up value, used like a map's answer.
pub(crate) struct Found(Option<J>);

impl Found {
    pub(crate) fn cloned(self) -> Option<J> {
        self.0
    }
}

impl PlatformValues {
    pub(crate) fn get(&self, key: &str) -> Found {
        if let Some(v) = self.own.get(key) {
            return Found(Some(v.clone()));
        }
        let g = self.stored.read().unwrap_or_else(|e| e.into_inner());
        let from = match &*g {
            Some(s) if s.version > 0 => &s.values,
            _ => &self.host,
        };
        Found(from.get(key).cloned())
    }

    pub(crate) fn insert(&mut self, d: &KeyDecl, value: J) {
        let to = if editable(d) {
            &mut self.host
        } else {
            &mut self.own
        };
        to.insert(d.key.clone(), value);
    }

    fn current(&self) -> (i64, Values) {
        let g = self.stored.read().unwrap_or_else(|e| e.into_inner());
        match &*g {
            Some(s) if s.version > 0 => (s.version, s.values.clone()),
            _ => (0, self.host.clone()),
        }
    }

    fn older_than(&self, age: Duration) -> bool {
        let g = self.stored.read().unwrap_or_else(|e| e.into_inner());
        g.as_ref().is_none_or(|s| s.read.elapsed() >= age)
    }

    fn keep(&self, version: i64, values: Values) {
        let mut g = self.stored.write().unwrap_or_else(|e| e.into_inner());
        // A slow read never puts an older version back.
        if g.as_ref().is_none_or(|s| s.version <= version) {
            *g = Some(Stored {
                read: Instant::now(),
                version,
                values,
            });
        }
    }
}

/// One key as the operator sees it. A secret key carries no value at any level.
#[derive(Debug, Clone, PartialEq)]
pub struct PlatformValue {
    pub key: String,
    pub ty: &'static str,
    pub label: String,
    pub secret: bool,
    /// What holds at the platform level now.
    pub value: J,
    pub default: J,
    /// An operator or the host set it; otherwise the declared default holds.
    pub set: bool,
    pub min: Option<i64>,
    pub max: Option<i64>,
    /// What it may be made of; empty: anything its type takes.
    pub options: Vec<String>,
    /// No pack or tenant value can exceed it.
    pub ceiling: bool,
    /// Whether a change takes effect in running servers, so may be made here.
    pub editable: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlatformValuesDoc {
    pub version: i64,
    pub items: Vec<PlatformValue>,
}

/// A change: `None` takes the operator's value away, so the declared default holds.
#[derive(Debug, Clone, Default)]
pub struct PlatformValuesChange {
    /// The version it was computed from.
    pub version: i64,
    pub values: BTreeMap<String, Option<J>>,
    pub reason: String,
}

fn row(rows: &[tokio_postgres::Row]) -> Result<(i64, Values), KernelError> {
    let Some(r) = rows.first() else {
        return Ok((0, Values::new()));
    };
    match r.try_get::<_, J>(1).db()? {
        J::Object(o) => Ok((r.try_get(0).db()?, o.into_iter().collect())),
        _ => Err(KernelError::Db("platform values".into())),
    }
}

impl Kernel {
    /// Brings the kept values up to the newest version when the copy is `age` old. Without config, nothing.
    pub(crate) async fn refresh_platform_values(&self, age: Duration) -> Result<(), KernelError> {
        let Some(cfg) = self.config.as_ref().filter(|c| c.platform.older_than(age)) else {
            return Ok(());
        };
        let tx = PlatformTx::read(self.router.shared()).await?;
        let (version, mut values) = row(&tx.query(NEWEST, &[]).await?)?;
        tx.commit().await?;
        // A key no longer editable since its value was kept (declared secret, or now read at start): the host's again,
        // and no later version repeats it.
        values.retain(|k, _| {
            cfg.registry
                .iter()
                .find(|d| d.key == *k)
                .is_none_or(editable)
        });
        cfg.platform.keep(version, values);
        Ok(())
    }

    /// The platform value of a key a server reads once, when it starts. Any other key is refused: read this way it would
    /// stay editable, and a change would do nothing until a restart.
    pub fn setting_at_start(&self, key: ConfigKey) -> PortResult<J> {
        if !SERVER_START.contains(&key.0) {
            return Err(
                KernelError::Config(format!("{} is not listed as read at start", key.0)).into(),
            );
        }
        self.platform_setting(key)
    }

    fn platform_keys(&self) -> Result<Vec<&KeyDecl>, KernelError> {
        let cfg = self
            .config
            .as_ref()
            .ok_or_else(|| KernelError::Config("no manifest: settings are off".into()))?;
        let at_platform = |d: &&KeyDecl| d.scopes.contains(&Scope::Platform);
        Ok(cfg.registry.iter().filter(at_platform).collect())
    }

    /// The refusal the platform value `v` of `key` gets, if any: the key's own type and bounds, nothing looser.
    fn platform_value_refusal(
        &self,
        key: &str,
        v: Option<&J>,
    ) -> Result<Option<Reason>, KernelError> {
        let no = |code: &str| Reason::new(code).with("key", key);
        let Some(d) = self.platform_keys()?.into_iter().find(|d| d.key == key) else {
            return Ok(Some(no("config.undeclared_key")));
        };
        if d.secret {
            return Ok(Some(no("platform.value_secret")));
        }
        if !editable(d) {
            return Ok(Some(no("platform.value_read_at_start")));
        }
        let Some(v) = v else {
            return Ok(None);
        };
        if d.ty == KeyType::Int
            && v.as_i64()
                .is_some_and(|x| d.min.is_some_and(|lo| x < lo) || d.max.is_some_and(|hi| x > hi))
        {
            let r = no("config.out_of_range");
            return Ok(Some(r.with("min", d.min).with("max", d.max)));
        }
        if !d.accepts(v) {
            return Ok(Some(no(match (d.ty, v.as_str()) {
                (KeyType::TimeZone, Some(_)) => "config.unknown_time_zone",
                _ => "config.bad_value",
            })));
        }
        let deep = match d.ty {
            KeyType::ModuleSet => self.check_module_set(v),
            KeyType::FlowSet => self.check_flow_set(key, v),
            _ => Ok(()),
        };
        match deep {
            Ok(()) => Ok(None),
            Err(KernelError::Invalid(r) | KernelError::Refused(r)) => Ok(Some(r)),
            Err(e) => Err(e),
        }
    }

    /// Every key with a platform level, in registry order.
    pub async fn platform_values(&self, by: &Operator) -> PortResult<PlatformValuesDoc> {
        by.require(access::VIEW, access::VALUES)?;
        self.refresh_platform_values(Duration::ZERO).await?;
        Ok(self.platform_doc()?)
    }

    /// What a value may be made of: the declared choices, or the ids the pack declares for a key that names automations
    /// or modules; an automation that always runs is none of them, nor, for `automations.off`, one its live version
    /// does not let a tenant turn off (the check a write meets). The roles of `role:id` entries are no choices of the list itself.
    pub(super) fn choices_of(&self, d: &KeyDecl) -> Vec<String> {
        match (d.ty, &self.config) {
            (KeyType::FlowSet, Some(c)) => {
                let a = &c.automations;
                let mut ids: Vec<String> = a.ids.difference(&a.always).cloned().collect();
                if d.key == crate::automations::tuning::OFF {
                    ids.retain(|id| crate::automations::tuning::may_turn_off(&a.tuning, id));
                }
                ids
            }
            (KeyType::ModuleSet, Some(c)) => {
                c.modules.declared.iter().map(|m| m.id.clone()).collect()
            }
            _ if d.role_entries() => vec![],
            _ => d.allowed.clone(),
        }
    }

    fn platform_doc(&self) -> Result<PlatformValuesDoc, KernelError> {
        let keys = self.platform_keys()?;
        let (version, set) = self
            .config
            .as_ref()
            .map(|c| {
                let (version, mut all) = c.platform.current();
                all.extend(c.platform.own.clone());
                (version, all)
            })
            .unwrap_or_default();
        let hide = |d: &KeyDecl, v: J| if d.secret { J::Null } else { v };
        let items = keys
            .into_iter()
            .map(|d| PlatformValue {
                key: d.key.clone(),
                ty: d.ty.as_str(),
                label: d.label.clone(),
                secret: d.secret,
                value: hide(d, set.get(&d.key).unwrap_or(&d.default).clone()),
                default: hide(d, d.default.clone()),
                set: set.contains_key(&d.key),
                min: d.min,
                max: d.max,
                options: self.choices_of(d),
                ceiling: d.ceiling,
                editable: editable(d),
            })
            .collect();
        Ok(PlatformValuesDoc { version, items })
    }

    /// Changes platform values: all of them or none, each with its audit row.
    pub async fn set_platform_values(
        &self,
        by: &Operator,
        change: &PlatformValuesChange,
    ) -> PortResult<PlatformValuesDoc> {
        by.require(access::EDIT, access::VALUES)?;
        let why = Why::typed(&change.reason)?;
        if change.values.is_empty() {
            return Err(KernelError::Invalid(Reason::new("record.nothing_to_change")).into());
        }
        let mut bad = vec![];
        for (k, v) in &change.values {
            bad.extend(self.platform_value_refusal(k, v.as_ref())?);
        }
        crate::records::invalid_all(bad)?;

        self.refresh_platform_values(Duration::ZERO).await?;
        let cfg = self
            .config
            .as_ref()
            .ok_or_else(|| KernelError::Config("no manifest: settings are off".into()))?;
        let (current, mut values) = cfg.platform.current();
        let stale = |current: i64| {
            KernelError::Refused(
                refused("record.stale")
                    .with("entity", "platform_values")
                    .with("expected", change.version)
                    .with("current", current),
            )
        };
        if current != change.version {
            return Err(stale(current).into());
        }
        let mut rows = vec![];
        for (k, v) in &change.values {
            let old = match v {
                Some(v) => values.insert(k.clone(), v.clone()),
                None => values.remove(k),
            };
            if old != *v {
                rows.push((k, old, v.clone()));
            }
        }
        if rows.is_empty() {
            return Ok(self.platform_doc()?);
        }
        let next = current + 1;
        let tx = PlatformTx::write(self.router.shared()).await?;
        let doc = J::Object(values.clone().into_iter().collect());
        let args: [&(dyn ToSql + Sync); 3] = [&next, &doc, &by.id()];
        if tx.query(ADD, &args).await?.is_empty() {
            return Err(stale(next).into());
        }
        for (key, from, to) in rows {
            super::audit::append_platform(&tx, by, "platform.set", key, from, to, &why).await?;
        }
        tx.commit().await?;
        cfg.platform.keep(next, values);
        Ok(self.platform_doc()?)
    }
}
