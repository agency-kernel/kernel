//! A step sent once per person and record (`notify.once`), however often its automation runs on the record.
use std::collections::BTreeSet;

use kernel_api::RequestCtx;
use uuid::Uuid;

use crate::db::Param;
use crate::query::Binder;
use crate::{Kernel, KernelError, Session};
use kernel_api::messaging::RESULT_UNKNOWN;

/// Who has the message of step `$4` (its id, whatever the version) of flow `$3` about record `$2`, or may still get it.
/// One that was refused or given up reached nobody, so a later run writes again; unless the person had it from another
/// row, or nobody could tell whether it arrived (`$5`).
pub(crate) const TOLD: &str = "SELECT DISTINCT recipient_id FROM deliveries WHERE tenant_id = $1 AND record_id = $2 \
     AND flow = $3 AND split_part(step, '.', 2) = $4 AND (state NOT IN ('refused', 'dead') \
     OR reason->>'code' = 'messaging.already_reached' \
     OR (state = 'dead' AND reason->'params'->>'last' = $5))";

impl Kernel {
    /// Read with the record locked by the run, so two runs on it never both find nobody.
    pub(crate) async fn told_once(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        (flow, notify): (&str, &str),
        record: Uuid,
    ) -> Result<BTreeSet<Uuid>, KernelError> {
        let mut b = Binder::new(ctx.tenant);
        b.bind(Param::Uuid(record));
        b.bind(Param::Text(flow.into()));
        b.bind(Param::Text(notify.into()));
        b.bind(Param::Text(RESULT_UNKNOWN.into()));
        let rows = s.tx.query(&b.finish(TOLD.to_string())).await?;
        Ok(rows.iter().map(|r| r.get::<_, Uuid>(0)).collect())
    }
}
