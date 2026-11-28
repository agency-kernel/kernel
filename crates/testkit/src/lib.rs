//! Test API support (ADR 023). Compiled into the server only with its `testkit` feature, and the server refuses
//! it for production tenants.
//!
//! - [`ControlledClock`]: per tenant, a fixed instant or an offset from the wall clock; everything that reads
//!   time (Cedar `context.now`, timers, derived status, regeneration) reads it through the `Clock` port.
//! - [`scenarios`]: named worlds built through the same commands the app uses (memberships, periods, series),
//!   never through shortcut inserts.
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use chrono::{DateTime, TimeDelta, Utc};
use kernel_api::{Clock, TenantId};

pub mod scenarios;

#[derive(Debug, Clone, Copy)]
enum Mode {
    Fixed(DateTime<Utc>),
    Offset(TimeDelta),
}

/// Wall clock by default; a test tenant can be pinned to an instant or shifted, then advanced.
pub struct ControlledClock {
    base: Arc<dyn Clock>,
    modes: RwLock<HashMap<TenantId, Mode>>,
}

impl ControlledClock {
    pub fn new(base: Arc<dyn Clock>) -> Self {
        Self {
            base,
            modes: RwLock::new(HashMap::new()),
        }
    }

    /// Pins the tenant's clock to `at`.
    pub fn set(&self, tenant: TenantId, at: DateTime<Utc>) {
        if let Ok(mut m) = self.modes.write() {
            m.insert(tenant, Mode::Fixed(at));
        }
    }

    /// Moves the tenant's clock forward (or back) by `by`, pinned or not.
    pub fn advance(&self, tenant: TenantId, by: TimeDelta) {
        if let Ok(mut m) = self.modes.write() {
            let next = match m.get(&tenant).copied() {
                Some(Mode::Fixed(t)) => Mode::Fixed(t + by),
                Some(Mode::Offset(o)) => Mode::Offset(o + by),
                None => Mode::Offset(by),
            };
            m.insert(tenant, next);
        }
    }

    /// Back to the wall clock.
    pub fn reset(&self, tenant: TenantId) {
        if let Ok(mut m) = self.modes.write() {
            m.remove(&tenant);
        }
    }
}

impl Clock for ControlledClock {
    fn now(&self, tenant: TenantId) -> DateTime<Utc> {
        let mode = self.modes.read().ok().and_then(|m| m.get(&tenant).copied());
        match mode {
            Some(Mode::Fixed(t)) => t,
            Some(Mode::Offset(o)) => self.base.now(tenant) + o,
            None => self.base.now(tenant),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernel_api::Uuid;

    struct Wall(DateTime<Utc>);
    impl Clock for Wall {
        fn now(&self, _: TenantId) -> DateTime<Utc> {
            self.0
        }
    }

    #[test]
    fn per_tenant_control() {
        let w = DateTime::from_timestamp(1_800_000_000, 0).unwrap();
        let c = ControlledClock::new(Arc::new(Wall(w)));
        let (a, b) = (TenantId(Uuid::new_v4()), TenantId(Uuid::new_v4()));
        c.advance(a, TimeDelta::minutes(5));
        assert_eq!(c.now(a), w + TimeDelta::minutes(5));
        assert_eq!(c.now(b), w);
        c.set(b, w - TimeDelta::days(1));
        c.advance(b, TimeDelta::hours(1));
        assert_eq!(c.now(b), w - TimeDelta::hours(23));
        c.reset(a);
        assert_eq!(c.now(a), w);
    }
}
