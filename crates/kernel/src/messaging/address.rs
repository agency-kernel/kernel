//! A step that sends to the address its own record holds (`notify.address`: an invitation's email), because the person
//! has no contact point yet. The outbox never stores it: the record is read when the message is sent, so a corrected
//! address is followed and an erased one reaches nobody. The loader allows it for one person of the record only.
use kernel_api::messaging::Audience;
use kernel_api::{Reason, TenantId, Value};
use uuid::Uuid;

use super::recipients::{Own, Request, Resolved, no_contact, opted_out};
use crate::access::Residual;
use crate::db::{self, tx::TenantTx};
use crate::{Kernel, KernelError, query};

impl Kernel {
    /// The address in `field` of the record `id` of `table`. An opt-out of the person on the channel and purpose still
    /// wins, nobody else is reached instead, and an inbox channel, which has no address, reaches nobody.
    pub(super) async fn resolve_address(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        req: &Request<'_>,
        (table, id): (&str, Uuid),
        field: &str,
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
