//! Command checks (ADR 047): the module code a blueprint command's `checks` name runs, inside the command's own
//! session (its transaction, its lock on the record), after the guards and `set` and before the write, on every path
//! (all of them end in `s_command`). A check reads as its declared principal only, through [`CheckUnit`], which
//! refuses every write: it may refuse the command, never change anything.
use std::future::Future;
use std::pin::Pin;

use kernel_api::{
    CheckCall, CommandCheck, ConfigKey, ListQuery, PortError, PortResult, Record, RecordId,
    Records, RequestCtx, Settings, Uuid, Write, targets::Targets,
};

use crate::{Kernel, KernelError, Session};

type Fut<'a> = Pin<Box<dyn Future<Output = PortResult<()>> + Send + 'a>>;

/// [`CommandCheck`] as an object the kernel holds, its unit fixed to [`CheckUnit`].
pub(crate) trait DynCheck: Send + Sync {
    fn handles(&self, name: &str) -> bool;
    fn run<'a>(
        &'a self,
        unit: &'a CheckUnit<'a>,
        ctx: &'a RequestCtx,
        call: CheckCall<'a>,
    ) -> Fut<'a>;
}

impl<C: CommandCheck> DynCheck for C {
    fn handles(&self, name: &str) -> bool {
        CommandCheck::handles(self, name)
    }
    fn run<'a>(
        &'a self,
        unit: &'a CheckUnit<'a>,
        ctx: &'a RequestCtx,
        call: CheckCall<'a>,
    ) -> Fut<'a> {
        Box::pin(async move { self.check(unit, ctx, &call).await })
    }
}

/// Reads bound to the command's session, for the check's declared principal only. Every write is refused.
pub(crate) struct CheckUnit<'a> {
    kernel: &'a Kernel,
    session: &'a Session,
    ctx: RequestCtx,
}

impl CheckUnit<'_> {
    fn mine(&self, ctx: &RequestCtx) -> Result<(), KernelError> {
        (*ctx == self.ctx)
            .then_some(())
            .ok_or(KernelError::Forbidden)
    }
}

fn read_only() -> PortError {
    PortError::Internal("a command check writes nothing".into())
}

impl Records for CheckUnit<'_> {
    async fn list(&self, ctx: &RequestCtx, entity: &str, q: ListQuery) -> PortResult<Vec<Record>> {
        self.mine(ctx)?;
        Ok(self.kernel.s_list(self.session, ctx, entity, q).await?)
    }
    async fn get(&self, ctx: &RequestCtx, entity: &str, id: RecordId) -> PortResult<Record> {
        self.mine(ctx)?;
        Ok(self.kernel.s_get(self.session, ctx, entity, id).await?)
    }
    async fn create(&self, _: &RequestCtx, _: &str, _: Record) -> PortResult<Record> {
        Err(read_only())
    }
    async fn update(&self, _: &RequestCtx, _: &str, _: RecordId, _: Record) -> PortResult<Record> {
        Err(read_only())
    }
    async fn command(
        &self,
        _: &RequestCtx,
        _: &str,
        _: RecordId,
        _: &str,
        _: Record,
        _: Record,
    ) -> PortResult<Record> {
        Err(read_only())
    }
    async fn batch(&self, _: &RequestCtx, _: Vec<Write>) -> PortResult<Vec<Record>> {
        Err(read_only())
    }
    async fn dry_run(&self, _: &RequestCtx, _: Vec<Write>) -> PortResult<Vec<Record>> {
        Err(read_only())
    }
}

/// Settings resolve as for any reader of them (configuration, not records), for the check's principal only, and in the
/// command's transaction: the command holds its record locked, so a second connection here could wait for ever
/// ([`crate::targets::ReadIn`]).
impl Settings for CheckUnit<'_> {
    async fn setting_for(
        &self,
        ctx: &RequestCtx,
        key: ConfigKey,
        t: &Targets,
    ) -> PortResult<serde_json::Value> {
        self.mine(ctx)?;
        let tx = &self.session.tx;
        Ok(self.kernel.setting_for_in(tx, ctx, key, t).await?)
    }
    async fn setting_at(
        &self,
        ctx: &RequestCtx,
        key: ConfigKey,
        unit: Uuid,
    ) -> PortResult<serde_json::Value> {
        self.mine(ctx)?;
        let tx = &self.session.tx;
        Ok(self.kernel.setting_at_in(tx, ctx, key, unit).await?)
    }
}

impl Kernel {
    /// Runs the checks `cmd` declares on the change from `before` to `after`, in the command's session. A check no
    /// module runs, or one that fails, refuses the command (fail closed).
    pub(crate) async fn run_checks(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        (entity, command, cmd): (&str, &str, &manifest::CommandDecl),
        before: &Record,
        after: &Record,
    ) -> Result<(), KernelError> {
        for name in &cmd.checks {
            let principal = self
                .config
                .as_ref()
                .and_then(|c| c.modules.check_principals.get(name))
                .ok_or_else(|| KernelError::Config(format!("check {name} is not declared")))?;
            let handler = self
                .checks
                .get()
                .filter(|c| c.handles(name))
                .ok_or_else(|| KernelError::Config(format!("check {name}: no module runs it")))?;
            let me = crate::automations::principal_ctx(ctx.tenant, principal);
            let unit = CheckUnit {
                kernel: self,
                session: s,
                ctx: me,
            };
            let call = CheckCall {
                name,
                entity,
                command,
                before,
                after,
            };
            handler.run(&unit, &me, call).await.map_err(|e| match e {
                PortError::Refused(r) => KernelError::Refused(r),
                PortError::Unavailable(r) => KernelError::Unavailable(r),
                // what the check could not read is no answer about the caller's record: fail closed, telling nothing
                other => KernelError::Db(format!("check {name}: {other}")),
            })?;
        }
        Ok(())
    }
}
