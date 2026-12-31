//! Re-planning after a change of the tenant's zone (lesson C50), or of a setting that gives an offset (`before`,
//! `after`). A relative-time job with a `days` offset was
//! planned in the old zone; when `tenant.time_zone` changes, every pending one is recomputed in the new zone, in
//! the transaction of the change: a job whose instant moves is skipped (`automation.stale`) and its replacement
//! planned, pinned to the same version. Schedules need nothing here: their firings are keyed by local date and
//! time, so a firing already done today is not planned again in the new zone.
use kernel_api::{Dir, ListQuery, Op, Reason, RequestCtx, Value};
use manifest::{AutomationDecl, DurationUnit, Offset, Trigger};
use uuid::Uuid;

use super::{
    JOBS, JobEvent, JobKind, NewJob, QUEUE, Settled, TIME_ZONE, relative_job, time, time_of,
};

/// Reason of a timer job deferred because its module is off for the tenant.
pub(crate) const MODULE_OFF: &str = "automation.module_off";
use crate::access::Residual;
use crate::db::{self, Param};
use crate::query::{self, Binder};
use crate::{Kernel, KernelError, Session};

/// `$2` job, `$3` new state, `$4` reason, `$5` the queue's ready state: only a job no worker holds is changed.
pub(crate) const SKIP_PENDING: &str = "UPDATE jobs SET state = $3, reason = $4 WHERE tenant_id = $1 AND id = $2 AND state = $5 RETURNING id";

/// `$2` key, `$3` ready state, `$4` skipped state, `$5` instant, `$6` the reason of an off flow: a skipped job of the
/// key is pending again, unless it was skipped because its flow was off (that firing never runs later).
pub(crate) const REVIVE: &str = "UPDATE jobs SET state = $3, reason = NULL, attempts = 0, next_at = $5, \
     planned_at = $5 WHERE tenant_id = $1 AND job_key = $2 AND state = $4 \
     AND coalesce(reason->>'code', '') <> $6 RETURNING id";

/// `$2` ready state, `$3` timer kind, `$4` reason code of a deferral: timer jobs deferred because their module was
/// off are due again at once (their planned instant), when the tenant's module set changes.
pub(crate) const UNDEFER: &str = "UPDATE jobs SET next_at = planned_at WHERE tenant_id = $1 AND state = $2 \
     AND kind = $3 AND reason->>'code' = $4 RETURNING id";

/// `$2` key, `$3` dead state, `$4` skipped state: a job of the key that is pending, running or done.
pub(crate) const LIVE: &str = "SELECT id FROM jobs WHERE tenant_id = $1 AND job_key = $2 \
     AND state <> $3 AND state <> $4";

/// A pending job as a re-plan reads it: its pinned version, event and record.
pub(crate) struct PendingJob {
    pub id: Uuid,
    pub spec: AutomationDecl,
    pub event: JobEvent,
    pub record: Option<Uuid>,
    pub table: String,
    pub depth: i64,
    pub planned_at: chrono::DateTime<chrono::Utc>,
}

impl Kernel {
    /// The tenant's pending jobs of `kind`, every page, whose stored version and event still read (one that does not
    /// is the runner's dead letter, not a re-plan's).
    pub(crate) async fn pending_jobs(
        &self,
        tx: &crate::db::tx::TenantTx,
        tenant: kernel_api::TenantId,
        kind: JobKind,
    ) -> Result<Vec<PendingJob>, KernelError> {
        let jobs = self.internal(JOBS)?;
        let mut out = vec![];
        let mut after: Option<Uuid> = None;
        loop {
            let mut q = ListQuery::default()
                .filter("state", Op::Eq, Value::Text(QUEUE.ready.into()))
                .filter("kind", Op::Eq, Value::Text(kind.as_str().into()))
                .order("id", Dir::Asc)
                .limit(self.limits.list.max);
            if let Some(a) = after {
                q = q.filter("id", Op::Gt, Value::Uuid(a));
            }
            let rows = tx
                .query(&query::select_list(
                    jobs,
                    tenant,
                    &q,
                    &Residual::Always,
                    self.limits.list,
                )?)
                .await?;
            for row in &rows {
                let r = db::decode(jobs, row)?;
                let Some(Value::Uuid(id)) = r.get("id") else {
                    continue;
                };
                after = Some(*id);
                let (
                    Some(Value::Json(spec)),
                    Some(Value::Json(ev)),
                    Some(Value::Text(table)),
                    Some(Value::Time(planned_at)),
                ) = (
                    r.get("spec"),
                    r.get("event"),
                    r.get("entity"),
                    r.get("planned_at"),
                )
                else {
                    continue;
                };
                let (Ok(spec), Ok(event)) = (
                    serde_json::from_value::<AutomationDecl>(spec.clone()),
                    serde_json::from_value::<JobEvent>(ev.clone()),
                ) else {
                    continue;
                };
                out.push(PendingJob {
                    id: *id,
                    spec,
                    event,
                    record: match r.get("record_id") {
                        Some(Value::Uuid(u)) => Some(*u),
                        _ => None,
                    },
                    table: table.clone(),
                    depth: match r.get("depth") {
                        Some(Value::Int(d)) => *d,
                        _ => 0,
                    },
                    planned_at: *planned_at,
                });
            }
            if (rows.len() as u32) < self.limits.list.max {
                return Ok(out);
            }
        }
    }

    /// The record of a pending run job, read whatever the reader may see (the job's own principal decides at run).
    pub(crate) async fn pending_record(
        &self,
        tx: &crate::db::tx::TenantTx,
        tenant: kernel_api::TenantId,
        j: &PendingJob,
    ) -> Result<Option<kernel_api::Record>, KernelError> {
        let Some(rec) = j.record else {
            return Ok(None);
        };
        let t = self.exposed(&j.table)?;
        let found = tx
            .query(&query::select_by_id(t, tenant, rec, &Residual::Always)?)
            .await?;
        found.first().map(|row| db::decode(t, row)).transpose()
    }

    /// Skips a pending job as stale (only one no worker holds).
    async fn skip_stale(
        &self,
        tx: &crate::db::tx::TenantTx,
        tenant: kernel_api::TenantId,
        id: Uuid,
    ) -> Result<(), KernelError> {
        let mut b = Binder::new(tenant);
        b.bind(Param::Uuid(id));
        b.bind(Param::Text(Settled::Skipped.as_str().into()));
        b.bind(Param::Json(crate::lease::reason_json(&Reason::new(
            "automation.stale",
        ))));
        b.bind(Param::Text(QUEUE.ready.into()));
        tx.query(&b.finish(SKIP_PENDING.to_string())).await?;
        Ok(())
    }

    /// `offset` as a setting of the agency gives it, in the key's unit (f-files): minutes, or days as calendar days in
    /// the agency's zone (a `days` offset); else as it is.
    pub(crate) async fn offset_in(
        &self,
        tx: &crate::db::tx::TenantTx,
        tenant: kernel_api::TenantId,
        offset: &Offset,
    ) -> Result<Offset, KernelError> {
        let Some(key) = offset.key() else {
            return Ok(offset.clone());
        };
        let v = self.setting_in_str(tx, tenant, key).await?;
        let n = v
            .as_i64()
            .ok_or_else(|| KernelError::Config(format!("{key} is not an int")))?;
        let n = if offset.before.is_some() { -n } else { n };
        // The load refuses any other unit than these two.
        Ok(match self.decl(key)?.1.unit {
            Some(DurationUnit::Days) => Offset {
                days: Some(n),
                ..Default::default()
            },
            _ => Offset {
                minutes: Some(n),
                ..Default::default()
            },
        })
    }

    /// The agency's values a schedule's filter compares with, as `settings.<name>`: a value just saved counts at the
    /// next page read.
    pub(crate) async fn schedule_settings(
        &self,
        tx: &crate::db::tx::TenantTx,
        tenant: kernel_api::TenantId,
        spec: &AutomationDecl,
    ) -> Result<std::collections::BTreeMap<String, i64>, KernelError> {
        self.int_settings(tx, tenant, spec.trigger.settings()).await
    }

    /// The agency's values of the `int` settings a filter reads (`keys`: name to key).
    pub(crate) async fn int_settings(
        &self,
        tx: &crate::db::tx::TenantTx,
        tenant: kernel_api::TenantId,
        keys: &std::collections::BTreeMap<String, String>,
    ) -> Result<std::collections::BTreeMap<String, i64>, KernelError> {
        let mut out = std::collections::BTreeMap::new();
        for (name, key) in keys {
            let v = self.setting_in_str(tx, tenant, key).await?;
            let v = v
                .as_i64()
                .ok_or_else(|| KernelError::Config(format!("{key} is not an int")))?;
            out.insert(name.clone(), v);
        }
        Ok(out)
    }

    /// Plans the relative-time job of `record` at `at` (pinned to `spec`), in the caller's transaction: inserted,
    /// or an earlier skipped job with the same key made pending again. `true` when a live job (pending, running
    /// or done) of that key exists afterwards; only then may the job it replaces be skipped.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn plan_replacement(
        &self,
        tx: &crate::db::tx::TenantTx,
        tenant: kernel_api::TenantId,
        spec: &AutomationDecl,
        record: Uuid,
        table: &'static str,
        at: chrono::DateTime<chrono::Utc>,
        depth: i64,
    ) -> Result<bool, KernelError> {
        let (key, event) = relative_job(spec, record, at);
        let job = NewJob {
            kind: JobKind::Run,
            spec,
            key: key.clone(),
            table,
            record: Some(record),
            event,
            depth,
            next_at: at,
            planned_at: at,
            dead: None,
        };
        if self.insert_job(tx, tenant, job).await? {
            return Ok(true);
        }
        self.revive_or_live(tx, tenant, key, at).await
    }

    /// The job of `key` exists already: a skipped one is pending again at `at` (not one skipped because its flow
    /// was off), and the answer is whether a job of the key is now pending, running or done. A firing replaced as
    /// stale and then planned again (a timing changed and changed back) runs once, not never.
    pub(crate) async fn revive_or_live(
        &self,
        tx: &crate::db::tx::TenantTx,
        tenant: kernel_api::TenantId,
        key: String,
        at: chrono::DateTime<chrono::Utc>,
    ) -> Result<bool, KernelError> {
        let mut b = Binder::new(tenant);
        b.bind(Param::Text(key.clone()));
        b.bind(Param::Text(QUEUE.ready.into()));
        b.bind(Param::Text(Settled::Skipped.as_str().into()));
        b.bind(Param::Time(at));
        b.bind(Param::Text(super::tuning::OFF_REASON.into()));
        if !tx.query(&b.finish(REVIVE.to_string())).await?.is_empty() {
            return Ok(true);
        }
        let mut b = Binder::new(tenant);
        b.bind(Param::Text(key));
        b.bind(Param::Text(Settled::Dead.as_str().into()));
        b.bind(Param::Text(Settled::Skipped.as_str().into()));
        Ok(!tx.query(&b.finish(LIVE.to_string())).await?.is_empty())
    }

    /// Called in the transaction of every tenant setting change.
    pub(crate) async fn on_tenant_setting(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        key: &str,
    ) -> Result<(), KernelError> {
        // A zone, timing or offset-key change re-plans the pending jobs whose instant it moves, in its own transaction.
        let offsets = self.config.as_ref().map(|c| &c.automations.offset_keys);
        if key == TIME_ZONE.0
            || key == super::tuning::TIMING.0
            || offsets.is_some_and(|o| o.contains(key))
        {
            self.replan_relative(s, ctx).await?;
        }
        if key == super::tuning::TIMING.0 {
            self.replan_schedules(s, ctx).await?;
        }
        // A module switched on runs the timer jobs it missed now, not after their deferral (gap 4).
        if key == crate::modules::MODULES_ENABLED.0 {
            let mut b = Binder::new(ctx.tenant);
            b.bind(Param::Text(QUEUE.ready.into()));
            b.bind(Param::Text(JobKind::Timer.as_str().into()));
            b.bind(Param::Text(MODULE_OFF.into()));
            s.tx.query(&b.finish(UNDEFER.to_string())).await?;
        }
        Ok(())
    }

    async fn replan_relative(&self, s: &Session, ctx: &RequestCtx) -> Result<(), KernelError> {
        let tz = self.zone_in(&s.tx, ctx.tenant).await?;
        let timing = self
            .setting_in(&s.tx, ctx.tenant, super::tuning::TIMING)
            .await?;
        for j in self.pending_jobs(&s.tx, ctx.tenant, JobKind::Run).await? {
            let Trigger::RelativeTime { field, offset, .. } = &j.spec.trigger else {
                continue;
            };
            let (Some(rec), Some(record)) =
                (j.record, self.pending_record(&s.tx, ctx.tenant, &j).await?)
            else {
                continue;
            };
            let (offset, _) = super::tuning::offset_for(&j.spec, offset, &timing);
            let offset = self.offset_in(&s.tx, ctx.tenant, &offset).await?;
            let Some(at) =
                time_of(&record, field).and_then(|b| time::relative_instant(b, &offset, tz))
            else {
                continue;
            };
            if j.event.at.as_deref() == Some(at.to_rfc3339().as_str()) {
                continue;
            }
            let t = self.exposed(&j.table)?;
            // The old job is skipped only when its replacement is really there (inserted, revived, or already
            // live): a zone changed and changed back finds the first job's key taken (lesson C56).
            if !self
                .plan_replacement(&s.tx, ctx.tenant, &j.spec, rec, t.name, at, j.depth)
                .await?
            {
                continue;
            }
            self.skip_stale(&s.tx, ctx.tenant, j.id).await?;
        }
        Ok(())
    }

    /// The tenant's pending schedule firings (first pages) no longer at its timing, after a timing change in the
    /// transaction of the change: each is skipped as stale and its replacement planned with the same rule as the
    /// first page's own check ([`Kernel::plan_schedule_replacement`]). Held, running and settled jobs stay.
    async fn replan_schedules(&self, s: &Session, ctx: &RequestCtx) -> Result<(), KernelError> {
        let tz = self.zone_in(&s.tx, ctx.tenant).await?;
        let timing = self
            .setting_in(&s.tx, ctx.tenant, super::tuning::TIMING)
            .await?;
        let now = self.due_now_in(&s.tx, ctx.tenant).await?;
        for j in self
            .pending_jobs(&s.tx, ctx.tenant, JobKind::Fanout)
            .await?
        {
            // Only a firing's first page; later pages belong to a firing that already took its day.
            if j.event.after.is_some() {
                continue;
            }
            let Some(wall) = j
                .event
                .base
                .as_deref()
                .and_then(super::schedule::firing_wall)
            else {
                continue;
            };
            let Some((at, days)) = super::schedule::timing_of(&j.spec, &timing) else {
                continue;
            };
            // The next firing under the timing now in force, whether or not this one still is: days changed and
            // changed back leave a later firing in force, and today's, skipped as stale in between, is due again.
            // One that exists already is left as it is; a day already taken still refuses a second firing.
            self.plan_schedule_replacement(
                &s.tx, ctx.tenant, &j.spec, &j.table, wall, &timing, tz, now,
            )
            .await?;
            if !super::schedule::in_force(wall, at, &days) {
                self.skip_stale(&s.tx, ctx.tenant, j.id).await?;
            }
        }
        Ok(())
    }
}
