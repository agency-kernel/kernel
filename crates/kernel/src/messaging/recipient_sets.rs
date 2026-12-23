//! Who a message step reaches (`notify.recipients`): the sets the pack declares, worked out from the step's record
//! when the message is queued, in the transaction of its cause.
//!
//! - Read as the kernel, inside the caller's tenant (RLS and the tenant predicate): the automation's principal need
//!   not see memberships or participants, and what it learns stays in the outbox.
//! - Each person once, whatever number of sets name them; the outbox key then keeps one row per person and channel.
//! - Bounded: a step that would reach more than `messaging.recipients_max` people is refused with
//!   `messaging.too_many_recipients` and reaches nobody. It is never cut, which would leave people out unseen.
//!
//! Where each person is reached (contact points, opt-out, guardian fallback) stays [`super::recipients`]'s decision,
//! at send time.
use kernel_api::{ConfigKey, Reason, Record, TenantId, Value};
use manifest::{Notify, RecipientSet};
use uuid::Uuid;

use super::recipients::GUARDIANS;
use crate::db::Param;
use crate::db::tx::TenantTx;
use crate::query::Binder;
use crate::{Kernel, KernelError};

const RECIPIENTS_MAX: ConfigKey = ConfigKey("messaging.recipients_max");

/// A declared set.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Source {
    Field(String),
    GuardiansOf(String),
}

/// The sets of one step (`to` is one field).
pub(crate) fn sources(n: &Notify) -> Vec<Source> {
    let set = |s: &RecipientSet| match s {
        RecipientSet::Field(f) => Source::Field(f.clone()),
        RecipientSet::GuardiansOf(f) => Source::GuardiansOf(f.clone()),
    };
    let to = n.to.iter().map(|f| Source::Field(f.clone()));
    to.chain(n.recipients.iter().map(set)).collect()
}

fn uuid_in(rec: &Record, field: &str) -> Option<Uuid> {
    match rec.get(field) {
        Some(Value::Uuid(u)) => Some(*u),
        _ => None,
    }
}

impl Kernel {
    /// The people a declared step reaches for its record `rec`: each once, in the order of the sets.
    pub(crate) async fn step_recipients(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        (flow, step): (String, String),
        rec: &Record,
    ) -> Result<Vec<Uuid>, KernelError> {
        let decl = self
            .config
            .as_ref()
            .and_then(|c| c.messaging.steps.get(&(flow, step)))
            .ok_or_else(|| KernelError::Config("the step is not declared".into()))?;
        let max = self
            .setting_in(tx, tenant, RECIPIENTS_MAX)
            .await?
            .as_u64()
            .unwrap_or(0) as usize;
        let mut out: Vec<Uuid> = vec![];
        for s in &decl.recipients {
            // One more than the cap tells that a set alone is over it.
            for p in self.set_members(tx, tenant, s, rec, max + 1).await? {
                if !out.contains(&p) {
                    out.push(p);
                }
            }
            if out.len() > max {
                return Err(KernelError::Refused(
                    Reason::new("messaging.too_many_recipients").with("max", max as i64),
                ));
            }
        }
        Ok(out)
    }

    async fn set_members(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        s: &Source,
        rec: &Record,
        limit: usize,
    ) -> Result<Vec<Uuid>, KernelError> {
        let party = match s {
            Source::Field(f) => return Ok(uuid_in(rec, f).into_iter().collect()),
            // A pack without memberships has no guardians.
            Source::GuardiansOf(_) if self.catalog.table(crate::MEMBERSHIPS).is_none() => None,
            Source::GuardiansOf(f) => uuid_in(rec, f),
        };
        let Some(party) = party else {
            return Ok(vec![]);
        };
        let mut b = Binder::new(tenant);
        b.bind(Param::Json(serde_json::json!([party.to_string()])));
        b.bind(Param::Int8(limit as i64));
        let q = b.finish(GUARDIANS.to_string());
        tx.query(&q)
            .await?
            .iter()
            .map(|r| {
                r.try_get::<_, Uuid>(0)
                    .map_err(|e| KernelError::Db(e.to_string()))
            })
            .collect()
    }
}
