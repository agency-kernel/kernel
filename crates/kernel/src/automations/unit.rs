//! A job's unit of work as a `Records` and `Settings` port: module code that runs a timer job (`TimerHandler`) reads and writes
//! through it, inside the job's own transaction, so its writes commit with the job's completion or not at all.
//! Every call goes through the same session functions as the kernel's one door (access, lifecycle, guards, locks,
//! planning of further jobs one level deeper), as the job's principal only.
use kernel_api::{
    ConfigKey, ListQuery, PortError, PortResult, Record, RecordId, Records, RequestCtx, Settings,
    Uuid, Write, targets::Targets,
};

use crate::{Kernel, KernelError, Session};

/// Records bound to one job's transaction, for its principal.
pub struct JobUnit<'a> {
    pub(crate) kernel: &'a Kernel,
    pub(crate) session: &'a Session,
    pub(crate) ctx: RequestCtx,
}

impl JobUnit<'_> {
    /// The session was opened for the job's principal: no call may act as anyone else in it.
    fn check(&self, ctx: &RequestCtx) -> Result<(), KernelError> {
        if *ctx == self.ctx {
            Ok(())
        } else {
            Err(KernelError::Forbidden)
        }
    }
}

impl Records for JobUnit<'_> {
    async fn list(&self, ctx: &RequestCtx, entity: &str, q: ListQuery) -> PortResult<Vec<Record>> {
        self.check(ctx)?;
        Ok(self.kernel.s_list(self.session, ctx, entity, q).await?)
    }
    async fn get(&self, ctx: &RequestCtx, entity: &str, id: RecordId) -> PortResult<Record> {
        self.check(ctx)?;
        Ok(self.kernel.s_get(self.session, ctx, entity, id).await?)
    }
    async fn create(&self, ctx: &RequestCtx, entity: &str, fields: Record) -> PortResult<Record> {
        self.check(ctx)?;
        Ok(self
            .kernel
            .s_create(self.session, ctx, entity, fields)
            .await?)
    }
    async fn update(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
        fields: Record,
    ) -> PortResult<Record> {
        self.check(ctx)?;
        Ok(self
            .kernel
            .s_update(self.session, ctx, entity, id, fields)
            .await?)
    }
    async fn command(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
        command: &str,
        inputs: Record,
        fields: Record,
    ) -> PortResult<Record> {
        self.check(ctx)?;
        Ok(self
            .kernel
            .s_command(self.session, ctx, entity, id, command, inputs, fields)
            .await?)
    }
    async fn batch(&self, ctx: &RequestCtx, writes: Vec<Write>) -> PortResult<Vec<Record>> {
        self.check(ctx)?;
        Ok(self.kernel.s_batch(self.session, ctx, writes).await?)
    }
    /// Refused: the job's transaction is the unit of work; a dry run inside it would need a savepoint the module
    /// does not own.
    async fn dry_run(&self, _: &RequestCtx, _: Vec<Write>) -> PortResult<Vec<Record>> {
        Err(PortError::Internal("no dry run inside a job".into()))
    }
}

/// Settings read in the job's transaction, for its principal: the job holds the records it wrote locked, so a second
/// connection here could wait for ever ([`crate::targets::ReadIn`]).
impl Settings for JobUnit<'_> {
    async fn setting_for(
        &self,
        ctx: &RequestCtx,
        key: ConfigKey,
        t: &Targets,
    ) -> PortResult<serde_json::Value> {
        self.check(ctx)?;
        let tx = &self.session.tx;
        Ok(self.kernel.setting_for_in(tx, ctx, key, t).await?)
    }
    async fn setting_at(
        &self,
        ctx: &RequestCtx,
        key: ConfigKey,
        unit: Uuid,
    ) -> PortResult<serde_json::Value> {
        self.check(ctx)?;
        let tx = &self.session.tx;
        Ok(self.kernel.setting_at_in(tx, ctx, key, unit).await?)
    }
}
