//! A step that sends to the address its own record holds (`notify.address`: an invitation's email), because the person
//! has no contact point yet. The outbox never stores it: the record is read when the message is sent, so a corrected
//! address is followed and an erased one reaches nobody. The loader allows it for one person of the record only.
use chrono::{DateTime, Utc};
use kernel_api::messaging::Audience;
use kernel_api::{Reason, Record, TenantId, Value};
use uuid::Uuid;

use super::recipients::{Own, Request, Resolved, no_contact, opted_out};
use crate::access::Residual;
use crate::db::{self, tx::TenantTx};
use crate::inbox::text_of;
use crate::{Kernel, KernelError, query};

/// When a message is still sent: the states its record must be in (none: any), and the field that says until when.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Due {
    pub while_in: Vec<String>,
    pub until: Option<String>,
}

impl Due {
    fn still(&self, r: &Record, state: Option<&str>, now: DateTime<Utc>) -> bool {
        let in_time = match self.until.as_ref().and_then(|f| r.get(f)) {
            Some(Value::Time(end)) => now < *end,
            _ => true,
        };
        let state = text_of(state.and_then(|f| r.get(f)));
        in_time && (self.while_in.is_empty() || self.while_in.contains(&state))
    }
}

impl Kernel {
    /// The address in `field` of the record `id` of `table`. An opt-out of the person on the channel and purpose still
    /// wins, nobody else is reached instead, and an inbox channel, which has no address, reaches nobody.
    pub(super) async fn resolve_address(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        req: &Request<'_>,
        (table, id): (&str, Uuid),
        (field, due): (&str, &Due),
    ) -> Result<Result<Resolved, Reason>, KernelError> {
        if req.inbox.iter().any(|c| c == req.channel) {
            return Ok(Err(no_contact(req)));
        }
        let own = self
            .own_contact(tx, tenant, req.party, req.channel, req.purpose)
            .await?;
        if let Own::OptedOut = own {
            return Ok(Err(opted_out(req)));
        }
        let t = self.exposed(table)?;
        let rows = tx
            .query(&query::select_by_id(t, tenant, id, &Residual::Always)?)
            .await?;
        let rec = rows.first().map(|r| db::decode(t, r)).transpose()?;
        // What the message is about may be over since it was queued: an invitation withdrawn, used or expired.
        let state = t.lifecycle.as_ref().map(|lc| lc.field.as_str());
        if rec
            .as_ref()
            .is_some_and(|r| !due.still(r, state, self.clock.now(tenant)))
        {
            return Ok(Err(Reason::new("messaging.no_longer_due")));
        }
        let address = match rec.as_ref().and_then(|r| r.get(field)) {
            Some(Value::Text(v)) if !v.trim().is_empty() => v.trim().to_string(),
            _ => return Ok(Err(no_contact(req))),
        };
        Ok(Ok(Resolved {
            reached: req.party,
            address: Some(address),
            audience: Audience::Recipient,
            record: rec,
        }))
    }
}
