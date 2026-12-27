//! Modules' write checks (`kernel_api::write_check`): the entities a module declares in `provides.write_checks`
//! are judged by its registered check on every create ([`Kernel::insert_record`]) and every change
//! ([`Kernel::apply`]), the two doors every write path goes through (a route, a command, an import, a cascade), in
//! the write's own transaction. A module that is off checks nothing; one that is on with no check registered
//! refuses the write (fail closed).
use std::sync::Arc;

use kernel_api::write_check::{CheckFuture, WriteCheck, WriteReads, Written};
use kernel_api::{ListQuery, PortError, PortResult, Record, RecordId, RequestCtx};

use crate::catalog::Table;
use crate::{Kernel, KernelError, Session};

impl Kernel {
    /// Registers a module's write check: one per module, a later one replacing the earlier.
    pub fn with_write_check(self, check: Arc<dyn WriteCheck>) -> Self {
        self.register_write_check(check);
        self
    }

    /// [`Kernel::with_write_check`] on a kernel already shared: the host registers the checks of the modules it
    /// mounts when it builds its routes, so every kernel it serves has them.
    pub fn register_write_check(&self, check: Arc<dyn WriteCheck>) {
        let mut all = self
            .write_checks
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        all.retain(|c| c.module() != check.module());
        all.push(check);
    }

    /// At start, after the host registered its checks: every module that declares `write_checks` has one, or the
    /// kernel would refuse each of those writes later (fail closed, 500). A role that forgot to register stops here.
    pub fn check_write_checks(&self) -> Result<(), KernelError> {
        let Some(c) = self.config.as_ref() else {
            return Ok(());
        };
        let mut missing: Vec<&str> = c
            .modules
            .checked_by
            .values()
            .flatten()
            .map(|m| m.as_str())
            .filter(|m| self.write_check(m).is_none())
            .collect();
        missing.sort();
        missing.dedup();
        match missing.as_slice() {
            [] => Ok(()),
            ms => Err(KernelError::Config(format!(
                "module {} declares write checks, but no check is registered",
                ms.join(", ")
            ))),
        }
    }

    /// The check `module` registered, if any.
    fn write_check(&self, module: &str) -> Option<Arc<dyn WriteCheck>> {
        self.write_checks
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .iter()
            .find(|c| c.module() == module)
            .cloned()
    }

    /// Every check that judges a write of `t`: each module on for the tenant that declares it, in the write's
    /// session. `before` is `None` for a create.
    pub(crate) async fn check_writes(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        before: Option<&Record>,
        after: &Record,
    ) -> Result<(), KernelError> {
        let Some(modules) = self
            .config
            .as_ref()
            .and_then(|c| c.modules.checked_by.get(t.name))
        else {
            return Ok(());
        };
        let on = self.enabled_in(&s.tx, ctx.tenant).await?;
        let reads = SessionReads {
            kernel: self,
            session: s,
            writer: ctx,
        };
        for m in modules.iter().filter(|m| on.contains(*m)) {
            let check = self.write_check(m).ok_or_else(|| {
                KernelError::Config(format!(
                    "module {m} checks the writes of {}, but no check is registered",
                    t.name
                ))
            })?;
            let write = Written {
                entity: t.name,
                before,
                after,
            };
            check.check(ctx, write, &reads).await.map_err(from_port)?;
        }
        Ok(())
    }
}

/// A port error of a check as the write's refusal.
fn from_port(e: PortError) -> KernelError {
    match e {
        PortError::NotFound => KernelError::NotFound,
        PortError::Forbidden => KernelError::Forbidden,
        PortError::Invalid(r) => KernelError::Invalid(r),
        PortError::Refused(r) => KernelError::Refused(r),
        PortError::Unavailable(r) => KernelError::Unavailable(r),
        PortError::Internal(m) => KernelError::Config(m),
    }
}

/// Reads in a write's session: as the writer, or as a principal the pack declares (judged by its own role, as a
/// cascade's `run_as`). Any other context is refused: in this session it would be judged as the writer.
struct SessionReads<'a> {
    kernel: &'a Kernel,
    session: &'a Session,
    writer: &'a RequestCtx,
}

impl SessionReads<'_> {
    fn allowed(&self, ctx: &RequestCtx) -> Result<(), KernelError> {
        let declared = self.kernel.automation_role(ctx.actor).is_some();
        if ctx.tenant == self.writer.tenant && (ctx == self.writer || declared) {
            Ok(())
        } else {
            Err(KernelError::Forbidden)
        }
    }
}

impl WriteReads for SessionReads<'_> {
    fn list<'a>(
        &'a self,
        ctx: &'a RequestCtx,
        entity: &'a str,
        query: ListQuery,
    ) -> CheckFuture<'a, PortResult<Vec<Record>>> {
        Box::pin(async move {
            self.allowed(ctx)?;
            Ok(self.kernel.s_list(self.session, ctx, entity, query).await?)
        })
    }
    fn get<'a>(
        &'a self,
        ctx: &'a RequestCtx,
        entity: &'a str,
        id: RecordId,
    ) -> CheckFuture<'a, PortResult<Record>> {
        Box::pin(async move {
            self.allowed(ctx)?;
            Ok(self.kernel.s_get(self.session, ctx, entity, id).await?)
        })
    }
    fn setting<'a>(
        &'a self,
        ctx: &'a RequestCtx,
        key: &'a str,
    ) -> CheckFuture<'a, PortResult<serde_json::Value>> {
        Box::pin(async move {
            self.allowed(ctx)?;
            Ok(self
                .kernel
                .setting_in_str(&self.session.tx, ctx.tenant, key)
                .await?)
        })
    }
}
