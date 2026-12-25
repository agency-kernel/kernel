//! People sent to an outside CRM (ADR 041), one way: nothing comes back. The kernel says who and with which values;
//! the adapter keeps the fields the agency chose, under the agency's names, and calls the CRM.
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;

use crate::{PortResult, RequestCtx, Uuid};

/// One person to send.
#[derive(Clone, PartialEq, Eq)]
pub struct CrmPerson {
    /// The person's key in the CRM: made for this agency's sync alone, so it names no one and links to nothing.
    pub key: Uuid,
    /// The values by the product's field name (`None`: the field is empty). More may be given than leaves.
    pub fields: BTreeMap<String, Option<String>>,
    /// The CRM's names the caller has stored for this person: what may have been sent before, and what is about to be
    /// (`Crm::plan`). One no longer sent is emptied there; one that is not here is never sent, or nobody would know to
    /// remove it.
    pub noted: BTreeSet<String>,
}

/// Its values are personal: none reaches a log or an error.
impl std::fmt::Debug for CrmPerson {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CrmPerson({}, {} fields)", self.key, self.fields.len())
    }
}

/// What a person sent now would leave as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrmPlan {
    /// The CRM's names of the fields; none when the agency chose no field.
    pub names: BTreeSet<String>,
    /// It changes whenever the same person would have to be sent again: another account, other fields or names.
    pub stamp: String,
}

/// The agency's CRM. `put` and `remove` may be repeated: the result is the same.
pub trait Crm: Send + Sync {
    /// What a `put` would send now, or why it would send nothing.
    fn plan(&self, ctx: &RequestCtx) -> impl Future<Output = PortResult<CrmPlan>> + Send;

    /// Creates or updates the person; the CRM's names of what was sent (the next `noted`).
    /// Refused with `crm.plan_changed` when it would send a name that is not `noted`.
    fn put(
        &self,
        ctx: &RequestCtx,
        person: &CrmPerson,
    ) -> impl Future<Output = PortResult<BTreeSet<String>>> + Send;

    /// Removes the person; a key the CRM does not have is removed already. It works with the sync switched off.
    fn remove(&self, ctx: &RequestCtx, key: Uuid) -> impl Future<Output = PortResult<()>> + Send;
}
