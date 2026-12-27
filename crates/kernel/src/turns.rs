//! Turns at a read that may last: each holds a connection of the pool every agency shares, so one agency has only a few
//! at once, and so has the process. Nobody waits for one: a request that waits holds what the others need.
//!
//! A turn lasts as long as the statement, not the request: a request given up (the client left) closes its connection,
//! and the database runs the statement on until its time limit. The turn is given back then, never before.
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use kernel_api::{Reason, TenantId};

use crate::KernelError;

#[derive(Debug, Clone)]
pub(crate) struct Turns {
    /// Most for one agency, and for all of them together.
    each: usize,
    all: usize,
    on: Arc<Mutex<Vec<TenantId>>>,
}

/// An agency's turn at a statement the database stops after `lasts`.
#[derive(Debug)]
pub(crate) struct Turn {
    on: Arc<Mutex<Vec<TenantId>>>,
    tenant: TenantId,
    /// None once the statement is known to be over.
    lasts: Option<Duration>,
}

impl Turns {
    pub(crate) fn new(each: usize, all: usize) -> Self {
        let on = Arc::default();
        Self { each, all, on }
    }

    pub(crate) fn take(&self, tenant: TenantId, lasts: Duration) -> Result<Turn, KernelError> {
        let mut on = self.on.lock().unwrap_or_else(PoisonError::into_inner);
        let own = on.iter().filter(|t| **t == tenant).count();
        if own >= self.each || on.len() >= self.all {
            return Err(KernelError::Unavailable(Reason::new("filters.busy")));
        }
        on.push(tenant);
        Ok(Turn {
            on: self.on.clone(),
            tenant,
            lasts: Some(lasts),
        })
    }
}

impl Turn {
    /// The statement has answered, or failed: the turn is free at once.
    pub(crate) fn over(mut self) {
        self.lasts = None;
    }
}

fn give_back(on: &Mutex<Vec<TenantId>>, tenant: TenantId) {
    let mut on = on.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(i) = on.iter().position(|t| *t == tenant) {
        on.swap_remove(i);
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let runtime = tokio::runtime::Handle::try_current();
        match (self.lasts, runtime) {
            (Some(lasts), Ok(runtime)) => {
                let (on, tenant) = (self.on.clone(), self.tenant);
                runtime.spawn(async move {
                    tokio::time::sleep(lasts).await;
                    give_back(&on, tenant);
                });
            }
            _ => give_back(&self.on, self.tenant),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LASTS: Duration = Duration::from_millis(200);

    #[tokio::test]
    async fn an_agency_has_its_turns_and_no_more() {
        let on = Turns::new(2, 3);
        let [a, b, c] = [1, 2, 3].map(|n| TenantId(uuid::Uuid::from_u128(n)));
        let (first, second) = (on.take(a, LASTS), on.take(a, LASTS));
        assert!(first.is_ok() && second.is_ok(), "two for one agency");
        assert!(on.take(a, LASTS).is_err(), "MORE THAN ITS OWN");
        let third = on.take(b, LASTS);
        assert!(
            third.is_ok() && on.take(c, LASTS).is_err(),
            "TOO MANY AT ONCE"
        );
        first.unwrap().over();
        let again = on.take(a, LASTS);
        assert!(again.is_ok(), "a turn that is over");
        // Given up: the database is still at it.
        drop(again);
        assert!(on.take(a, LASTS).is_err(), "GIVEN UP IS NOT OVER");
        tokio::time::sleep(LASTS * 3).await;
        assert!(on.take(a, LASTS).is_ok(), "the statement is stopped by now");
    }
}
