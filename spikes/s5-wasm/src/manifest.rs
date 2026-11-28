//! Plugin manifest: what the plugin is, which hooks it serves, what it may touch, and its limits.
//! Installation consent shows exactly these scopes; the host checks them on every host call.

use crate::reason::{Reason, Refusal};
use serde::{Deserialize, Serialize};

pub const WORLDS: &[&str] = &["scorer", "event-handler", "clock-reader"];
pub const COLLECTIONS: &[&str] = &["occurrences", "invoices"];
/// WASI interfaces a manifest may ask for. Filesystem, sockets and HTTP are not on the list at all.
pub const WASI_ALLOWED: &[&str] = &["wasi:clocks/wall-clock"];

/// Platform ceilings: a manifest cannot ask for more than this.
pub const MAX_FUEL: u64 = 10_000_000_000;
pub const MAX_TIMEOUT_MS: u64 = 1_000;
pub const MAX_MEMORY: usize = 64 << 20;
pub const MAX_OUTPUT: usize = 4 << 20;
pub const MAX_EVENTS: usize = 1_000;
pub const MAX_EVENT_BYTES: usize = 256 << 10;
pub const MAX_LOG_LINES: usize = 1_000;
/// Per call, all bytes the host copies out of the guest (events, logs, output, refusal details).
pub const MAX_HOST_BYTES: usize = 8 << 20;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub fuel: u64,
    pub timeout_ms: u64,
    pub memory_bytes: usize,
    pub max_output_bytes: usize,
    pub max_events: usize,
    pub max_event_bytes: usize,
    pub max_log_lines: usize,
    pub max_host_bytes: usize,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub id: String,
    pub version: String,
    pub world: String,
    pub component: String,
    pub hooks: Vec<String>,
    pub scopes: Vec<String>,
    #[serde(default)]
    pub wasi: Vec<String>,
    pub limits: Limits,
}

impl Manifest {
    pub fn parse(json: &str) -> Result<Self, Refusal> {
        let m: Manifest =
            serde_json::from_str(json).map_err(|e| Refusal::new(Reason::ManifestInvalid, e.to_string()))?;
        m.validate()?;
        Ok(m)
    }

    /// Canonical bytes: lists sorted and deduplicated, fixed field order. Part of the plugin digest, so a tenant's
    /// consent covers the manifest (scopes, limits) as well as the code.
    pub fn canonical(&self) -> Vec<u8> {
        let mut m = self.clone();
        for v in [&mut m.hooks, &mut m.scopes, &mut m.wasi] {
            v.sort();
            v.dedup();
        }
        serde_json::to_vec(&m).expect("manifest serializes")
    }

    pub fn validate(&self) -> Result<(), Refusal> {
        let bad = |d: String| Err(Refusal::new(Reason::ManifestInvalid, d));
        if !WORLDS.contains(&self.world.as_str()) {
            return bad(format!("world {}", self.world));
        }
        for s in &self.scopes {
            let ok = s == "score:matching"
                || s == "emit:events"
                || s.strip_prefix("read:").is_some_and(|c| COLLECTIONS.contains(&c));
            if !ok {
                return bad(format!("scope {s}"));
            }
        }
        for h in &self.hooks {
            if h != "matching.score" && !h.starts_with("event:") {
                return bad(format!("hook {h}"));
            }
        }
        for w in &self.wasi {
            if !WASI_ALLOWED.contains(&w.as_str()) {
                return bad(format!("wasi {w}"));
            }
        }
        let l = &self.limits;
        if l.fuel == 0 || l.fuel > MAX_FUEL {
            return bad(format!("fuel {}", l.fuel));
        }
        if l.timeout_ms == 0 || l.timeout_ms > MAX_TIMEOUT_MS {
            return bad(format!("timeout_ms {}", l.timeout_ms));
        }
        if l.memory_bytes > MAX_MEMORY {
            return bad(format!("memory_bytes {}", l.memory_bytes));
        }
        if l.max_output_bytes > MAX_OUTPUT {
            return bad(format!("max_output_bytes {}", l.max_output_bytes));
        }
        if l.max_events > MAX_EVENTS {
            return bad(format!("max_events {}", l.max_events));
        }
        if l.max_event_bytes > MAX_EVENT_BYTES {
            return bad(format!("max_event_bytes {}", l.max_event_bytes));
        }
        if l.max_log_lines > MAX_LOG_LINES {
            return bad(format!("max_log_lines {}", l.max_log_lines));
        }
        if l.max_host_bytes > MAX_HOST_BYTES {
            return bad(format!("max_host_bytes {}", l.max_host_bytes));
        }
        Ok(())
    }

    pub fn has_scope(&self, s: &str) -> bool {
        self.scopes.iter().any(|x| x == s)
    }

    pub fn serves_event(&self, name: &str) -> bool {
        self.hooks.iter().any(|h| h == "event:*" || h.strip_prefix("event:") == Some(name))
    }
}
