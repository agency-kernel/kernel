//! Answers kept in memory for a while, per tenant: no tenant learns from the speed of an answer what another one typed.
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use kernel_api::{LookupKind, Suggestion, TenantId};

type Key = (TenantId, LookupKind, String);

#[derive(Default)]
pub struct Cache(Mutex<HashMap<Key, (Instant, Vec<Suggestion>)>>);

impl Cache {
    /// The answer to `text` for `tenant`, unless it is older than `ttl`.
    pub fn get(
        &self,
        tenant: TenantId,
        kind: LookupKind,
        text: &str,
        ttl: Duration,
        now: Instant,
    ) -> Option<Vec<Suggestion>> {
        let kept = self.0.lock().ok()?;
        let (at, found) = kept.get(&(tenant, kind, key(text)))?;
        (now.duration_since(*at) < ttl).then(|| found.clone())
    }

    /// Keeps an answer, dropping the oldest ones so that at most `max` stay.
    pub fn put(
        &self,
        tenant: TenantId,
        kind: LookupKind,
        text: &str,
        found: Vec<Suggestion>,
        max: usize,
        now: Instant,
    ) {
        let Ok(mut kept) = self.0.lock() else { return };
        kept.insert((tenant, kind, key(text)), (now, found));
        while kept.len() > max {
            let oldest = kept.iter().min_by_key(|(_, (at, _))| *at);
            let Some(k) = oldest.map(|(k, _)| k.clone()) else {
                return;
            };
            kept.remove(&k);
        }
    }
}

/// One entry for texts that differ in case or spacing only.
fn key(text: &str) -> String {
    let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernel_api::Uuid;

    #[test]
    fn an_answer_is_kept_for_its_tenant_and_time_only() {
        let c = Cache::default();
        let (a, b) = (TenantId(Uuid::new_v4()), TenantId(Uuid::new_v4()));
        let (t0, ttl) = (Instant::now(), Duration::from_secs(10));
        let get = |t, k, x, at| c.get(t, k, x, ttl, at).is_some();
        c.put(a, LookupKind::Address, "1  Quay", vec![], 2, t0);
        assert!(get(a, LookupKind::Address, "1 quay ", t0));
        assert!(!get(b, LookupKind::Address, "1 quay", t0), "another tenant");
        assert!(!get(a, LookupKind::Town, "1 quay", t0), "another kind");
        assert!(!get(a, LookupKind::Address, "1 quay", t0 + ttl), "expired");
        for (i, x) in ["b", "c"].into_iter().enumerate() {
            let at = t0 + Duration::from_secs(1 + i as u64);
            c.put(a, LookupKind::Address, x, vec![], 2, at);
        }
        assert!(
            !get(a, LookupKind::Address, "1 quay", t0),
            "the oldest leaves"
        );
        assert!(get(a, LookupKind::Address, "c", t0));
    }
}
