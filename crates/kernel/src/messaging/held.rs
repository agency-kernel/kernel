//! Messages held for a connection in `testing` (ADR 037 decision 1). The dispatcher holds a message to a person
//! outside the test recipients when the channel's connection is proven: the row stays `pending` with reason
//! [`HELD`] and is looked at again later (no new state: held is `pending` with that reason, skipped is `refused`
//! with [`NOT_ON`]). The connection store calls these in its own transaction, under the tenant's connections lock:
//!
//! - [`settle_held`] when the connection is set `off` or moved to another provider: every held row of the channel
//!   settles `refused` (`connection.not_on`), so nothing held is sent by an unproven provider or after the admin
//!   stopped sending. Only rows this gate holds: a row deferred for another reason (quiet hours) meets the gate at
//!   its next claim.
//! - [`release_held`] when a test of the current version succeeds: the held rows are due now.
use chrono::{DateTime, Utc};
use kernel_api::{Reason, TenantId};

use crate::KernelError;
use crate::db::Param;
use crate::db::tx::TenantTx;
use crate::lease::reason_json;
use crate::query::Binder;

/// The reason of a held row.
pub(crate) const HELD: &str = "connection.held";
/// The reason of a row the connection gate refused (ADR 037's "skipped").
pub(crate) const NOT_ON: &str = "connection.not_on";

/// Held rows of `$2` (a channel) settle refused with `$3` (the reason).
pub(crate) const SETTLE_HELD: &str = "UPDATE deliveries SET state = 'refused', reason = $3 \
     WHERE tenant_id = $1 AND channel = $2 AND state = 'pending' AND reason->>'code' = 'connection.held'";
/// Held rows of `$2` are due at `$3`.
pub(crate) const RELEASE_HELD: &str = "UPDATE deliveries SET next_at = $3 \
     WHERE tenant_id = $1 AND channel = $2 AND state = 'pending' AND reason->>'code' = 'connection.held'";

pub(crate) fn static_sql() -> Vec<&'static str> {
    vec![SETTLE_HELD, RELEASE_HELD]
}

/// Every held row of `channel` settles refused (`connection.not_on`, with `why`), in the caller's transaction.
pub(crate) async fn settle_held(
    tx: &TenantTx,
    tenant: TenantId,
    channel: &str,
    why: &str,
) -> Result<(), KernelError> {
    let mut b = Binder::new(tenant);
    b.bind(Param::Text(channel.to_string()));
    b.bind(Param::Json(reason_json(
        &Reason::new(NOT_ON).with("why", why),
    )));
    tx.query(&b.finish(SETTLE_HELD.to_string())).await?;
    Ok(())
}

/// Every held row of `channel` is due at `now`, in the caller's transaction.
pub(crate) async fn release_held(
    tx: &TenantTx,
    tenant: TenantId,
    channel: &str,
    now: DateTime<Utc>,
) -> Result<(), KernelError> {
    let mut b = Binder::new(tenant);
    b.bind(Param::Text(channel.to_string()));
    b.bind(Param::Time(now));
    tx.query(&b.finish(RELEASE_HELD.to_string())).await?;
    Ok(())
}
