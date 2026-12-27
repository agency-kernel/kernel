//! Command checks (ADR 047): module code a blueprint command declares (`checks`), run by the kernel on every path
//! that runs the command, in the command's own transaction, after its guards and `set` and before the write. A
//! check answers whether the change may happen from what only its module knows (a site's closed days, a room's
//! bookings). It reads through `unit`, bound to the command's transaction, as the declared principal of its
//! `provides.checks` entry only, and writes nothing. Its refusal is `PortError::Refused` with its reason: it names
//! what was refused (a day), never another record's data.
use std::future::Future;

use crate::{PortResult, Record, Records, RequestCtx, Settings};

/// What a check is asked about: one command on one record.
#[derive(Debug, Clone, Copy)]
pub struct CheckCall<'a> {
    /// The check's declared name, for example `scheduling.closed_day`.
    pub name: &'a str,
    /// The blueprint entity and the command.
    pub entity: &'a str,
    pub command: &'a str,
    /// The record before the command, and as the command would leave it (its `set` and fields applied).
    pub before: &'a Record,
    pub after: &'a Record,
}

/// Module code that runs the checks it declares.
pub trait CommandCheck: Send + Sync {
    /// Does this run the check `name`?
    fn handles(&self, name: &str) -> bool;
    /// `Ok(())` lets the command write; `Err(PortError::Refused(reason))` refuses it (409). Any other error refuses
    /// it too. `unit` accepts only `ctx`, the check's declared principal, and only reads.
    fn check<U: Records + Settings>(
        &self,
        unit: &U,
        ctx: &RequestCtx,
        call: &CheckCall<'_>,
    ) -> impl Future<Output = PortResult<()>> + Send;
}
