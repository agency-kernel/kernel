//! What must be true of the rows around a step's record (`notify.still`), asked when the message is queued and again in
//! the transaction that sends it: a message held until the morning, or tried again, is dropped once the person has
//! arrived, answered or booked.
//!
//! Read as the kernel inside the agency (RLS and the tenant predicate), one bounded query for each entry; the loader
//! checked the entities, the fields and the values, and that no field is internal.
use kernel_api::TenantId;
use manifest::{Holds, Manifest, Notify, RowIs};
use uuid::Uuid;

use crate::db::tx::TenantTx;
use crate::{Kernel, KernelError, query};

/// A declared `still`, its entities resolved to their tables.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Still {
    /// Each with whether a row must be there, or must not.
    rows: Vec<(bool, String, RowIs)>,
}

impl Still {
    /// An entity the pack does not have was refused at load.
    pub(super) fn of(m: &Manifest, n: &Notify) -> Self {
        let some = n.still.some.iter().map(|r| (true, r));
        let all = some.chain(n.still.none.iter().map(|r| (false, r)));
        let rows = all.filter_map(|(wanted, r)| {
            let table = m.blueprint(&r.entity)?.table.clone();
            Some((wanted, table, r.clone()))
        });
        Self {
            rows: rows.collect(),
        }
    }
}

impl Kernel {
    /// Whether every row the message for `person` about the record `id` depends on is as it must be.
    pub(super) async fn still_holds(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        still: &Still,
        id: Uuid,
        person: Uuid,
    ) -> Result<bool, KernelError> {
        for (wanted, table, r) in &still.rows {
            let t = self.internal(table)?;
            let of = r.party.as_deref().map(|p| (p, person));
            let fields = r.where_is.iter().map(|(f, h)| match h {
                Holds::OneOf(v) => (f.as_str(), query::Asked::OneOf(v)),
                Holds::Set(s) => (f.as_str(), query::Asked::Set(s.set)),
            });
            let q = query::row_there(t, tenant, (&r.by, id), of, fields)?;
            if tx.query(&q).await?.is_empty() == *wanted {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
