//! Write checks: module code that judges a record's every create and every change, on every write path (a route,
//! a command, an import, a cascade), inside the write's own transaction. A module declares the entities it checks
//! (`provides.write_checks`) and the host registers its [`WriteCheck`]; while the module is on, a write of one of
//! those entities with no check registered is refused, so a missing registration never lets a write through.
use std::future::Future;
use std::pin::Pin;

use crate::{ListQuery, PortResult, Record, RecordId, RequestCtx};

/// A boxed future, so a check can be held as a trait object.
pub type CheckFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The write a check judges: the entity, the record before (`None` for a create) and as written.
#[derive(Debug, Clone, Copy)]
pub struct Written<'a> {
    pub entity: &'a str,
    pub before: Option<&'a Record>,
    pub after: &'a Record,
}

/// Reads inside the write's transaction, as any principal of its tenant (the writer, or a principal the pack
/// declares): what the write itself did is visible. Nothing can be written through it.
pub trait WriteReads: Send + Sync {
    fn list<'a>(
        &'a self,
        ctx: &'a RequestCtx,
        entity: &'a str,
        query: ListQuery,
    ) -> CheckFuture<'a, PortResult<Vec<Record>>>;
    fn get<'a>(
        &'a self,
        ctx: &'a RequestCtx,
        entity: &'a str,
        id: RecordId,
    ) -> CheckFuture<'a, PortResult<Record>>;
    /// The tenant's value of a declared config key, as saved in the transaction.
    fn setting<'a>(
        &'a self,
        ctx: &'a RequestCtx,
        key: &'a str,
    ) -> CheckFuture<'a, PortResult<serde_json::Value>>;
}

/// A module's check of the writes of the entities it declares. An error refuses the write and undoes the unit of
/// work; a refusal's reason is what the writer gets, so it must not tell what the writer may not read.
pub trait WriteCheck: Send + Sync {
    /// The module that declares the check (`provides.write_checks`).
    fn module(&self) -> &str;
    /// Judges one write. `ctx` is the writer's.
    fn check<'a>(
        &'a self,
        ctx: &'a RequestCtx,
        write: Written<'a>,
        reads: &'a dyn WriteReads,
    ) -> CheckFuture<'a, PortResult<()>>;
}
