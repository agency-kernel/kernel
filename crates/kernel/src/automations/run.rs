//! The job runner. One bounded round per tenant: plan the next firing of each schedule, claim up to
//! `automations.batch` due jobs with the lease core, run each one in a single transaction (guarded lease touch,
//! condition, actions through the command door as the declared principal, guarded completion), and settle
//! failures: a refusal (access, state, validation) is a dead letter with its reason; an outage is retried with
//! backoff and dead after `automations.max_attempts`.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use chrono::{DateTime, Utc};
use kernel_api::messaging::{DeliveryIntent, Targets};
use kernel_api::{
    Cause, ConfigKey, Dir, ListQuery, NoTimers, Op, PortError, PortResult, Reason, Record,
    RecordId, RequestCtx, TenantId, TimerHandler, TimerJob, Value, settings,
};
use manifest::{Action, AutomationDecl, ERASE_DUE, Repeated, RunMode, Trigger};
use uuid::Uuid;

use super::{
    EventKind, JobEvent, JobKind, JobUnit, NewJob, QUEUE, Settled, asap, cel, principal_ctx, time,
};
use crate::access::Residual;
use crate::catalog::Table;
use crate::db::{self, Param};
use crate::lease::{ClaimSpec, Release, Stop, backoff};
use crate::query::{self, Binder, Built};
use crate::{Kernel, KernelError, Session};

const BATCH: ConfigKey = ConfigKey("automations.batch");
const LEASE: ConfigKey = ConfigKey("automations.lease_seconds");
const MAX_ATTEMPTS: ConfigKey = ConfigKey("automations.max_attempts");
const RETRY_BASE: ConfigKey = ConfigKey("automations.retry_base_seconds");
const RETRY_MAX: ConfigKey = ConfigKey("automations.retry_max_seconds");
const FANOUT_PAGE: ConfigKey = ConfigKey("automations.fanout_page");
const FANOUT_MAX: ConfigKey = ConfigKey("automations.fanout_max");
/// Flows whose due runs wait (`held`) until taken off the list (ADR 008, GC3).
pub(crate) const PAUSED: ConfigKey = ConfigKey("automations.paused");
/// Flows whose runs evaluate and record what they would do, and write and send nothing.
pub(crate) const SHADOW: ConfigKey = ConfigKey("automations.shadow");

/// `$2` ready state, `$3` held state, `$4` paused flows: held jobs of flows no longer paused are pending again
/// (their `next_at` kept, so a job due during the pause runs at once, late, once).
pub(crate) const RESUME: &str = "UPDATE jobs SET state = $2 WHERE tenant_id = $1 AND state = $3 \
     AND NOT (flow = ANY($4)) RETURNING id";

/// A job this runner holds the lease of.
#[derive(Debug, Clone, PartialEq)]
pub struct ClaimedJob {
    pub id: Uuid,
    pub kind: JobKind,
    pub flow: String,
    pub version: i64,
    pub key: String,
    pub record: Option<Uuid>,
    pub attempts: i64,
    table: String,
    /// The pinned version; `None` when the stored copy no longer reads (dead letter `automation.spec_invalid`),
    /// and for timer jobs (they have none).
    spec: Option<AutomationDecl>,
    event: JobEvent,
    depth: i64,
    /// Who a bulk job runs as: the caller who sent it (`crate::bulk`); `None` for other kinds, or when the stored
    /// spec does not read (dead letter `automation.spec_invalid`).
    requester: Option<RequestCtx>,
    /// When it was due (kept when it is held while its flow is paused).
    next_at: DateTime<Utc>,
}

impl ClaimedJob {
    fn from_row(r: &Record) -> Result<Self, KernelError> {
        let text = |f: &str| match r.get(f) {
            Some(Value::Text(s)) => s.clone(),
            _ => String::new(),
        };
        let int = |f: &str| match r.get(f) {
            Some(Value::Int(i)) => *i,
            _ => 0,
        };
        let json = |f: &str| match r.get(f) {
            Some(Value::Json(j)) => j.clone(),
            _ => serde_json::Value::Null,
        };
        let id = match r.get("id") {
            Some(Value::Uuid(u)) => *u,
            _ => return Err(KernelError::Db("claimed job without id".into())),
        };
        Ok(Self {
            id,
            kind: JobKind::parse(&text("kind"))
                .ok_or_else(|| KernelError::Db("job of an unknown kind".into()))?,
            flow: text("flow"),
            version: int("version"),
            key: text("job_key"),
            record: match r.get("record_id") {
                Some(Value::Uuid(u)) => Some(*u),
                _ => None,
            },
            attempts: int("attempts"),
            table: text("entity"),
            spec: serde_json::from_value(json("spec")).ok(),
            event: serde_json::from_value(json("event")).unwrap_or_default(),
            depth: int("depth"),
            requester: crate::bulk::requester(&json("spec")),
            next_at: match r.get("next_at") {
                Some(Value::Time(t)) => *t,
                _ => return Err(KernelError::Db("claimed job without next_at".into())),
            },
        })
    }
}

/// What happened to one claimed job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobOutcome {
    /// Its actions ran and committed with its completion.
    Done,
    /// Nothing to do (condition false, record gone or not visible, stale instant).
    Skipped(String),
    /// Failed for now; claimed again after the backoff.
    Retry,
    /// Failed for good, with the reason code.
    Dead(String),
    /// The lease is gone (expired, or another worker took the job): nothing was done.
    LostLease,
    /// Its flow is paused: it waits (`held`) and runs when the flow is resumed.
    Held,
    /// Ran in shadow mode: evaluated, recorded what it would do, wrote and sent nothing.
    Shadowed,
    /// Part of it ran and committed (a chunk of a bulk job); the rest runs at its next claim.
    Continued,
    /// Not run now, attempt given back (a timer job whose module is off, or that no handler of this runner takes).
    Deferred,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunReport {
    pub done: usize,
    pub skipped: usize,
    pub retried: usize,
    pub dead: usize,
    pub lost: usize,
    pub held: usize,
    pub shadowed: usize,
    pub deferred: usize,
    pub continued: usize,
    /// Schedule firings planned this round.
    pub planned: usize,
    /// Held jobs made pending again because their flow is no longer paused.
    pub resumed: usize,
    /// Claimed jobs given back unrun because the runner was asked to stop (`Stop`).
    pub released: usize,
}

impl RunReport {
    fn add(&mut self, o: &JobOutcome) {
        match o {
            JobOutcome::Done => self.done += 1,
            JobOutcome::Skipped(_) => self.skipped += 1,
            JobOutcome::Retry => self.retried += 1,
            JobOutcome::Dead(_) => self.dead += 1,
            JobOutcome::LostLease => self.lost += 1,
            JobOutcome::Held => self.held += 1,
            JobOutcome::Shadowed => self.shadowed += 1,
            JobOutcome::Deferred => self.deferred += 1,
            JobOutcome::Continued => self.continued += 1,
        }
    }
    fn merge(&mut self, r: &RunReport) {
        self.done += r.done;
        self.skipped += r.skipped;
        self.retried += r.retried;
        self.dead += r.dead;
        self.lost += r.lost;
        self.held += r.held;
        self.shadowed += r.shadowed;
        self.deferred += r.deferred;
        self.continued += r.continued;
        self.planned += r.planned;
        self.resumed += r.resumed;
        self.released += r.released;
    }
    pub fn handled(&self) -> usize {
        self.done
            + self.skipped
            + self.retried
            + self.dead
            + self.lost
            + self.held
            + self.shadowed
            + self.deferred
            + self.continued
    }
    /// Jobs that left the queue this round (a held job is out of it until resumed), or made progress in it.
    fn settled(&self) -> usize {
        self.done + self.skipped + self.dead + self.held + self.shadowed + self.continued
    }
}

/// Settings of one tenant for one round.
struct Round {
    now: DateTime<Utc>,
    batch: i64,
    lease_secs: i64,
    max_attempts: i64,
    retry_base: i64,
    retry_max: i64,
    page: i64,
    fanout_max: i64,
}

/// Where a failed run goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Settle {
    Retry,
    Dead,
}

/// How a job run ends inside its transaction.
enum Finish {
    Done,
    Skipped(Reason),
    Dead(Reason),
    /// Shadow run: what it would have done (the reason's `would`).
    Shadowed(Reason),
    /// Paused flow: back to `held`.
    Held,
    /// Not run now (attempt given back), retried after `next_at`.
    Deferred(Reason, DateTime<Utc>),
    /// A chunk ran and commits; the job is due again at once (attempt given back) for the rest.
    Continue,
}

/// The checked fan-out filter of a schedule at `now`, with the agency's `settings` (`None` without one). The error is why it does not check.
pub(crate) fn fanout_plan(
    k: &Kernel,
    t: &crate::catalog::Table,
    spec: &AutomationDecl,
    now: DateTime<Utc>,
    settings: &BTreeMap<String, i64>,
) -> Result<Option<crate::filter::Plan>, String> {
    let Trigger::Schedule {
        filter: Some(src), ..
    } = &spec.trigger
    else {
        return Ok(None);
    };
    filter_plan(k, t, src, now, settings).map(Some)
}

/// The checked list filter of `src` at `now`, with the agency's `settings`. The error is why it does not check.
pub(crate) fn filter_plan(
    k: &Kernel,
    t: &crate::catalog::Table,
    src: &str,
    now: DateTime<Utc>,
    settings: &BTreeMap<String, i64>,
) -> Result<crate::filter::Plan, String> {
    let wire = manifest::fanout::to_filter(src, now, settings)?;
    let f = crate::filter::parse(&wire).map_err(|e| format!("{e:?}"))?;
    crate::filter::check(t, &f, &k.limits.filter).map_err(|e| format!("{e:?}"))
}

/// Runs the durable jobs: automations, and the timer jobs of modules through `H`. Several runners (instances) may
/// run at once: each job runs once.
pub struct Automations<H = NoTimers> {
    kernel: Arc<Kernel>,
    owner: Uuid,
    timers: H,
    stop: Stop,
    /// Test support: requests the stop once this many jobs of a batch have run (a SIGTERM mid-batch, exactly).
    #[cfg(test)]
    stop_after: Option<usize>,
}

fn skipped(code: &str) -> Finish {
    Finish::Skipped(Reason::new(code))
}

/// A module's port error as the kernel's (so a refusal is a dead letter and an outage a retry, as for automations).
pub(crate) fn from_port(e: PortError) -> KernelError {
    match e {
        PortError::NotFound => KernelError::NotFound,
        PortError::Forbidden => KernelError::Forbidden,
        PortError::Invalid(r) => KernelError::Invalid(r),
        PortError::Refused(r) => KernelError::Refused(r),
        PortError::Unavailable(r) => KernelError::Unavailable(r),
        PortError::Internal(m) => KernelError::Db(m),
    }
}

/// Is `flow` one no setting may stop (`always_runs`)?
fn always(k: &Kernel, flow: &str) -> bool {
    k.automation_decls()
        .is_some_and(|d| d.always.contains(flow))
}

/// Is `flow` listed by the `flow_set` key `key` for the tenant (read in the job's transaction)? Never one that always
/// runs, whatever a value stored before it was declared so says.
async fn listed(
    k: &Kernel,
    s: &Session,
    tenant: TenantId,
    key: ConfigKey,
    flow: &str,
) -> Result<bool, KernelError> {
    if always(k, flow) {
        return Ok(false);
    }
    let v = k.setting_in(&s.tx, tenant, key).await?;
    Ok(v.as_array()
        .is_some_and(|a| a.iter().any(|x| x.as_str() == Some(flow))))
}

/// What one action does (or, in shadow mode, would do), for the trail and the job's reason.
/// A step with `recipients` lists the people it reaches; one with `to` names its one Party, or null.
fn would(a: &Action, reached: &[Uuid]) -> serde_json::Value {
    match a {
        Action::Command(c) => serde_json::json!({ "command": c.name, "inputs": c.inputs }),
        Action::Notify(n) => serde_json::json!({
            "notify": n.id,
            "to": match n.to {
                Some(_) => serde_json::json!(reached.first()),
                None => serde_json::json!(reached),
            },
            "channel": match n.also.as_slice() {
                [] => serde_json::json!(n.channel),
                also => serde_json::json!([std::slice::from_ref(&n.channel), also].concat()),
            },
        }),
    }
}

/// Permanent failures (the job would fail the same way again): access, state and validation refusals. Whether a
/// refusal is permanent is decided by its reason code, not by the error variant that carries it: a code the
/// registry declares `rerun_cures` (`write.contended` when Postgres aborted the transaction for a concurrent one,
/// `record.stale` when a concurrent write overtook the job's read) is retried, however it reached the runner
/// (straight from the kernel, or back through a module's port; lessons auto-jobs-10, auto-jobs-11).
fn permanent(e: &KernelError, rerun_cures: &BTreeSet<String>) -> Option<Reason> {
    match e {
        KernelError::Forbidden | KernelError::AccessShape(_) | KernelError::UnknownTenant => {
            Some(Reason::new("access.forbidden"))
        }
        KernelError::NotFound => Some(Reason::new("automation.record_gone")),
        KernelError::Invalid(r) | KernelError::Refused(r) if !rerun_cures.contains(&r.code) => {
            Some(r.clone())
        }
        _ => None,
    }
}

impl Automations<NoTimers> {
    /// A runner of automation jobs only: timer jobs it claims are deferred for a runner with a handler.
    pub fn new(kernel: Arc<Kernel>) -> Self {
        Self {
            kernel,
            owner: Uuid::new_v4(),
            timers: NoTimers,
            stop: Stop::default(),
            #[cfg(test)]
            stop_after: None,
        }
    }
}

impl Kernel {
    /// A field of a parent of `rec`, a payload's `<relation>.<field>`: read as the kernel through the record's fixed
    /// `read: kernel` link, never an internal field (both checked at load).
    async fn parent_field(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        rec: &Record,
        relation: &str,
        field: &str,
    ) -> Result<Option<Value>, KernelError> {
        let rel = t
            .relations
            .get(relation)
            .ok_or_else(|| KernelError::Config(format!("{}: no relation {relation}", t.name)))?;
        let Some(Value::Uuid(id)) = rec.get(rel.on) else {
            return Ok(None);
        };
        let of = self.internal(rel.table)?;
        let q = query::select_by_id(of, ctx.tenant, *id, &Residual::Always)?;
        let rows = s.tx.query(&q).await?;
        let parent = rows.first().map(|r| db::decode(of, r)).transpose()?;
        Ok(parent.and_then(|p| p.get(field).cloned()))
    }
}

/// One at a time per tenant, automation and what its records share, so two runs never both find nothing told yet.
pub(crate) const REPEATED_LOCK: &str = "SELECT pg_advisory_xact_lock(hashtextextended($1::uuid::text || '/repeated/' \
     || $2 || '/' || $3::uuid::text, 0))";

impl Kernel {
    /// Is it "too often", and not told yet (`repeated`)? Counted as the kernel, whoever may read the records: one put
    /// away since still happened. A run of this automation that acted for the same `by` in the period has told it.
    async fn reaches(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        rec: &Record,
        job: &ClaimedJob,
        r: &Repeated,
    ) -> Result<bool, KernelError> {
        let mut limits = vec![];
        for key in [&r.count, &r.days] {
            let v = self.setting_in_str(&s.tx, ctx.tenant, key).await?;
            let bad = || KernelError::Config(format!("{key} is not an int"));
            limits.push(v.as_i64().ok_or_else(bad)?);
        }
        let [count, days] = limits[..] else {
            return Ok(false);
        };
        let (Some(Value::Time(at)), Some(by @ Value::Uuid(shared))) =
            (rec.get(&r.at), rec.get(&r.by))
        else {
            return Ok(false);
        };
        if count == 0 {
            return Ok(false);
        }
        s.tx.query(&Built {
            sql: REPEATED_LOCK.to_string(),
            params: vec![
                Param::Uuid(ctx.tenant.0),
                Param::Text(job.flow.clone()),
                Param::Uuid(*shared),
            ],
        })
        .await?;
        let period = chrono::TimeDelta::days(days);
        let now = self.clock.now(ctx.tenant);
        if !s
            .tx
            .query(&told(
                t,
                ctx.tenant,
                &job.flow,
                &r.by,
                *shared,
                now - period,
            ))
            .await?
            .is_empty()
        {
            return Ok(false);
        }
        let mut left_out = vec![];
        if let Some(x) = &r.except {
            let v = self.setting_in_str(&s.tx, ctx.tenant, &x.key).await?;
            let listed = v.as_array().into_iter().flatten();
            left_out.extend(listed.filter_map(|v| v.as_str().map(str::to_string)));
        }
        let counts = |row: &Record| match r.except.as_ref().and_then(|x| row.get(&x.field)) {
            Some(Value::Text(v)) => !left_out.contains(v),
            _ => true,
        };
        let q = ListQuery::default()
            .filter(&r.by, Op::Eq, by.clone())
            .filter(&r.at, Op::Gt, Value::Time(*at - period))
            .order(&r.at, Dir::Desc)
            .limit(self.limits.list.max);
        let q = query::select_list_with(
            t,
            ctx.tenant,
            &q,
            None,
            &Residual::Always,
            self.limits.list,
            &[],
            &self.unmasked_labels(t)?,
            &[],
        )?;
        let (mut n, mut mine) = (0, false);
        for row in &s.tx.query(&q).await? {
            let row = db::decode(t, row)?;
            if counts(&row) {
                n += 1;
                mine |= row.get(t.id_column) == rec.get(t.id_column);
            }
        }
        Ok(mine && n >= count)
    }
}

/// The runs of `flow` that acted since `since` on a record holding `shared` in `by`. Not the shadow ones (they carry a
/// reason): they told nobody.
pub(crate) fn told(
    t: &Table,
    tenant: TenantId,
    flow: &str,
    by: &str,
    shared: Uuid,
    since: DateTime<Utc>,
) -> Built {
    let mut b = Binder::new(tenant);
    let state = b.bind(Param::Text(Settled::Done.as_str().into()));
    let since = b.bind(Param::Time(since));
    let flow = b.bind(Param::Text(flow.into()));
    let shared = b.bind(Param::Uuid(shared));
    let sql = format!(
        "SELECT j.id FROM jobs AS j JOIN {r} AS r ON r.{rt} = j.tenant_id AND r.{ri} = j.record_id \
         WHERE j.tenant_id = {one} AND r.{rt} = {one} AND j.state = {state} AND j.next_at > {since} \
         AND j.flow = {flow} AND j.reason IS NULL AND r.{by} = {shared} LIMIT 1",
        r = t.name,
        rt = t.tenant_column,
        ri = t.id_column,
        one = Binder::TENANT,
    );
    b.finish(sql)
}

impl<H: TimerHandler> Automations<H> {
    /// The same runner, running the timer jobs `timers` handles.
    pub fn with_timers<T: TimerHandler>(self, timers: T) -> Automations<T> {
        Automations {
            kernel: self.kernel,
            owner: self.owner,
            timers,
            stop: self.stop,
            #[cfg(test)]
            stop_after: self.stop_after,
        }
    }

    /// Test support: see `stop_after`.
    #[cfg(test)]
    pub(crate) fn stop_after(mut self, jobs: usize) -> Self {
        self.stop_after = Some(jobs);
        self
    }

    /// Before the `i`-th job of a batch: the test hook (`stop_after`); nothing in a build.
    #[cfg(test)]
    fn before_job(&self, i: usize) {
        if self.stop_after == Some(i) {
            self.stop.request();
        }
    }
    #[cfg(not(test))]
    fn before_job(&self, _: usize) {}

    /// The same runner, stopping when `stop` is requested: it then claims nothing more, starts no claimed job (the
    /// one running finishes) and gives the claimed jobs it did not start back, due as before, attempt not counted.
    pub fn with_stop(mut self, stop: Stop) -> Self {
        self.stop = stop;
        self
    }

    /// Gives back every job this runner still holds, in every tenant: after a stop whose grace ran out, the job
    /// that was cut off (its transaction rolled back) is due again at once instead of after its lease. Returns the
    /// count per tenant.
    pub async fn release_held(&self) -> Vec<(TenantId, PortResult<usize>)> {
        let tenants = match self.kernel.tenant_ids().await {
            Ok(t) => t,
            Err(e) => return vec![(TenantId(Uuid::nil()), Err(e.into()))],
        };
        let mut out = vec![];
        for t in tenants {
            let r = self
                .kernel
                .lease_release_owned(&QUEUE, t, self.owner, None)
                .await;
            out.push((t, r.map_err(Into::into)));
        }
        out
    }

    async fn round(&self, tenant: TenantId) -> PortResult<Round> {
        let k = &*self.kernel;
        let ctx = RequestCtx::system(tenant, Cause::Flow);
        Ok(Round {
            now: k.due_now(tenant).await?,
            batch: settings::int(k, &ctx, BATCH).await?,
            lease_secs: settings::int(k, &ctx, LEASE).await?,
            max_attempts: settings::int(k, &ctx, MAX_ATTEMPTS).await?,
            retry_base: settings::int(k, &ctx, RETRY_BASE).await?,
            retry_max: settings::int(k, &ctx, RETRY_MAX).await?,
            page: settings::int(k, &ctx, FANOUT_PAGE)
                .await?
                // One row more than a page is read (to see whether another follows): it must fit the list cap.
                .clamp(1, i64::from(k.limits.list.max) - 1),
            fanout_max: settings::int(k, &ctx, FANOUT_MAX).await?,
        })
    }

    /// Makes the held jobs of flows that are no longer paused pending again (platform or tenant resume). Returns
    /// how many.
    async fn resume(&self, tenant: TenantId) -> Result<usize, KernelError> {
        let k = &*self.kernel;
        let tx = k.begin(tenant, true).await?;
        let res = async {
            let paused: Vec<String> = k
                .setting_in(&tx, tenant, PAUSED)
                .await?
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .filter(|flow| !always(k, flow))
                        .collect()
                })
                .unwrap_or_default();
            let mut b = Binder::new(tenant);
            b.bind(Param::Text(QUEUE.ready.into()));
            b.bind(Param::Text(Settled::Held.as_str().into()));
            b.bind(Param::TextArray(paused));
            Ok(tx.query(&b.finish(RESUME.to_string())).await?.len())
        }
        .await;
        Kernel::end(tx, res).await
    }

    /// Plans the next firing of every live schedule (idempotent: one job per firing instant).
    async fn plan(&self, tenant: TenantId, r: &Round) -> Result<usize, KernelError> {
        let k = &*self.kernel;
        let Some(d) = k.automation_decls() else {
            return Ok(0);
        };
        if d.schedules.is_empty() {
            return Ok(0);
        }
        let tx = k.begin(tenant, true).await?;
        let res = async {
            let tz = k.zone_in(&tx, tenant).await?;
            // The tenant's timing where the version allows it (ADR 008 amendment of 22 Dec).
            let timing = k.setting_in(&tx, tenant, super::tuning::TIMING).await?;
            let mut n = 0;
            for a in &d.schedules {
                let Trigger::Schedule { for_each, .. } = &a.trigger else {
                    continue;
                };
                let (Some((at, days)), Some(table)) = (
                    super::schedule::timing_of(a, &timing),
                    d.tables.get(for_each),
                ) else {
                    continue;
                };
                let Some(when) = time::next_firing(r.now, tz, at, &days) else {
                    continue;
                };
                let wall = when.with_timezone(&tz).date_naive().and_time(at);
                let job = super::schedule::firing_job(a, table, when, wall);
                n += k.insert_job(&tx, tenant, job).await? as usize;
            }
            Ok(n)
        }
        .await;
        Kernel::end(tx, res).await
    }

    async fn k_claim(
        &self,
        tenant: TenantId,
        r: &Round,
    ) -> Result<(Vec<ClaimedJob>, usize), KernelError> {
        let gone = Reason::new("automation.attempts_exhausted")
            .with("attempts", r.max_attempts)
            .with("last", "automation.run_failed");
        let spec = ClaimSpec {
            owner: self.owner,
            lease_secs: r.lease_secs,
            batch: r.batch,
            now: r.now,
            max_attempts: r.max_attempts,
            exhausted: &gone,
        };
        let c = self.kernel.lease_claim(&QUEUE, tenant, &spec).await?;
        let jobs = c
            .rows
            .iter()
            .map(ClaimedJob::from_row)
            .collect::<Result<Vec<_>, _>>()?;
        Ok((jobs, c.dead))
    }

    /// Claims due jobs of one tenant under this runner's lease.
    pub async fn claim(&self, tenant: TenantId) -> PortResult<Vec<ClaimedJob>> {
        let r = self.round(tenant).await?;
        Ok(self.k_claim(tenant, &r).await?.0)
    }

    /// The job's own run, inside its transaction, after the lease touch.
    async fn s_run(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        job: &ClaimedJob,
        spec: &AutomationDecl,
    ) -> Result<Finish, KernelError> {
        let k = &*self.kernel;
        let t = k.exposed(&job.table)?;
        let Some(id) = job.record else {
            return Ok(Finish::Dead(Reason::new("automation.spec_invalid")));
        };
        let rec = match k.locked(s, ctx, t, id).await {
            Err(KernelError::NotFound) => return Ok(skipped("automation.record_gone")),
            other => other?,
        };
        // A relative-time job whose instant no longer matches the record (the record moved, or the tenant's zone
        // changed after the job was claimed) is stale. Its replacement is planned here with the same code as a
        // zone change, so the outcome never depends on when the change happened (lesson C57).
        // The same holds for the tenant's timing (ADR 008 amendment of 22 Dec): the instant is the one the timing in
        // force gives this version, read in the job's own transaction, so a record written against the old timing
        // runs at the new one, once.
        let mut timing_ignored = false;
        if let Trigger::RelativeTime { field, offset, .. } = &spec.trigger {
            let planned = job.event.at.as_deref();
            let tz = k.zone_in(&s.tx, ctx.tenant).await?;
            let timing = k
                .setting_in(&s.tx, ctx.tenant, super::tuning::TIMING)
                .await?;
            let (offset, ignored) = super::tuning::offset_for(spec, offset, &timing);
            timing_ignored = ignored;
            let offset = k.offset_in(&s.tx, ctx.tenant, &offset).await?;
            let instant =
                super::time_of(&rec, field).and_then(|b| time::relative_instant(b, &offset, tz));
            let now_at = instant.map(|i| i.to_rfc3339());
            if planned.is_none() || planned != now_at.as_deref() {
                if let Some(at) = instant {
                    k.plan_replacement(&s.tx, ctx.tenant, spec, id, t.name, at, job.depth)
                        .await?;
                }
                return Ok(skipped("automation.stale"));
            }
        }
        if k.unasked(s, ctx, spec).await? {
            return Ok(skipped("automation.not_asked"));
        }
        if matches!(spec.trigger, Trigger::EraseAsked { .. })
            && !k
                .erase_still_asked(s, ctx.tenant, t, &rec, (&job.key, &job.event))
                .await?
        {
            return Ok(skipped("automation.stale"));
        }
        if let Some(w) = &spec.when {
            // The parents it reads (checked at load: `read: kernel` links only), as guards read them.
            let names = crate::command::relations_read(std::iter::once(w.as_str()));
            let related = k.related(s, ctx, t, &rec, &names, false).await?;
            let mut settings = serde_json::Map::new();
            for (name, key) in &spec.settings {
                let v = k.setting_in_str(&s.tx, ctx.tenant, key).await?;
                settings.insert(name.clone(), v);
            }
            let settings = crate::command::json_cel(&settings.into());
            let now = k.clock.now(ctx.tenant);
            match cel::holds_with(w, &rec, related, settings, &job.event.json(), now) {
                Ok(true) => {}
                Ok(false) => return Ok(skipped("automation.condition_false")),
                Err(e) => {
                    return Ok(Finish::Dead(
                        Reason::new("automation.condition_error").with("detail", e),
                    ));
                }
            }
        }
        if let Some(r) = &spec.repeated
            && !k.reaches(s, ctx, t, &rec, job, r).await?
        {
            return Ok(skipped("automation.count_not_reached"));
        }
        let count = match &spec.trigger {
            Trigger::Counted { by, rules, .. } => {
                let c = k.count_of(s, ctx, by, &job.flow, (id, &rec)).await?;
                if !c.rule.as_ref().is_some_and(|r| rules.contains(r)) {
                    k.keep_count(s, ctx, &job.flow, id, &c).await?;
                    return Ok(skipped("automation.count_not_reached"));
                }
                Some(c)
            }
            _ => None,
        };
        // Shadow (declared on the version, or listed for the tenant or the platform): the actions run with every
        // check inside a savepoint that is rolled back, so their refusals are the live ones, and nothing they write
        // or send stays; the trail records what they would have done.
        let shadow =
            spec.mode == RunMode::Shadow || listed(k, s, ctx.tenant, SHADOW, &spec.id).await?;
        if shadow {
            s.tx.savepoint().await?;
        }
        // A shadow run told nobody, so it is forgotten with what it wrote.
        if let Some(c) = &count {
            k.keep_count(s, ctx, &job.flow, id, c).await?;
        }
        let mut done: Vec<serde_json::Value> = vec![];
        for a in &spec.actions {
            let mut reached = vec![];
            match a {
                Action::Command(c) => {
                    let inputs = super::command_inputs(t, c)?;
                    k.s_command(
                        s,
                        ctx,
                        &job.table,
                        RecordId(id),
                        &c.name,
                        inputs,
                        Record::new(),
                    )
                    .await?;
                }
                Action::Notify(n) => {
                    let key = (spec.flow(), spec.step(&n.id));
                    reached = k.step_recipients(&s.tx, ctx.tenant, key, id, &rec).await?;
                    if n.except_actor {
                        reached.retain(|p| Some(*p) != job.event.actor);
                    }
                    if n.once {
                        let told = k.told_once(s, ctx, (&spec.flow(), &n.id), id).await?;
                        reached.retain(|p| !told.contains(p));
                    }
                    let mut params = serde_json::Map::new();
                    for (var, f) in &n.payload {
                        if f == ERASE_DUE && job.event.kind == EventKind::EraseAsked {
                            params.insert(var.clone(), serde_json::json!(job.event.at));
                            continue;
                        }
                        let v = match f.split_once('.') {
                            Some((parent, f)) => k.parent_field(s, ctx, t, &rec, parent, f).await?,
                            None => rec.get(f).cloned(),
                        };
                        params.insert(var.clone(), cel::param(&v.unwrap_or(Value::Null)));
                    }
                    for to in &reached {
                        k.s_deliver(
                            s,
                            ctx,
                            DeliveryIntent {
                                flow: spec.flow(),
                                step: spec.step(&n.id),
                                recipient: *to,
                                record: RecordId(id),
                                occurrence: job.key.clone(),
                                params: serde_json::Value::Object(params.clone()),
                                targets: Targets::default(),
                            },
                        )
                        .await?;
                    }
                }
            }
            done.push(would(a, &reached));
        }
        if shadow {
            s.tx.rollback_to_savepoint().await?;
            let would = done;
            let action = format!("{}@v{}.shadow", spec.flow(), spec.version);
            let log = Record::from([("would".to_string(), Value::Json(would.clone().into()))]);
            k.trail(&s.tx, ctx, t, id, &action, None, None, Some(&log))
                .await?;
            return Ok(Finish::Shadowed(
                Reason::new("automation.shadow").with("would", would),
            ));
        }
        // The run itself is on the record's trail: who (the principal), which automation and version, and why the
        // tenant's timing was not used when this version does not allow it.
        let action = format!("{}@v{}", spec.flow(), spec.version);
        let why = timing_ignored.then(|| {
            Record::from([(
                "reason".to_string(),
                Value::Text(super::tuning::TIMING_IGNORED.into()),
            )])
        });
        k.trail(&s.tx, ctx, t, id, &action, None, None, why.as_ref())
            .await?;
        Ok(Finish::Done)
    }

    /// A module timer job, inside its transaction as the timer principal: the module's handler reads and writes
    /// through a unit bound to this transaction, so its writes commit with the completion, or not at all.
    async fn s_timer(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        job: &ClaimedJob,
        r: &Round,
    ) -> Result<Finish, KernelError> {
        let k = &*self.kernel;
        let defer = |code: &str| {
            Finish::Deferred(
                Reason::new(code),
                r.now + backoff(r.retry_base, r.retry_max, 1),
            )
        };
        if !self.timers.handles(&job.flow) {
            return Ok(defer("automation.no_handler"));
        }
        let (Some(id), Some(at)) = (
            job.record,
            job.event
                .at
                .as_deref()
                .and_then(|a| DateTime::parse_from_rfc3339(a).ok()),
        ) else {
            return Ok(Finish::Dead(Reason::new("automation.spec_invalid")));
        };
        match k.s_get(s, ctx, &job.table, RecordId(id)).await {
            Err(KernelError::NotFound) => return Ok(skipped("automation.record_gone")),
            other => other?,
        };
        let unit = JobUnit {
            kernel: k,
            session: s,
            ctx: *ctx,
        };
        let tj = TimerJob {
            tenant: ctx.tenant,
            at: at.with_timezone(&Utc),
            kind: job.flow.clone(),
            record: RecordId(id),
        };
        self.timers.run(&unit, ctx, &tj).await.map_err(from_port)?;
        Ok(Finish::Done)
    }

    /// A schedule firing: one run job per record of `for_each` the principal can see, a page at a time (the
    /// last job of a full page continues after its last id).
    async fn s_fanout(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        job: &ClaimedJob,
        spec: &AutomationDecl,
        r: &Round,
    ) -> Result<Finish, KernelError> {
        let k = &*self.kernel;
        let t = k.exposed(&job.table)?;
        let base = job.event.base.as_deref().unwrap_or(&job.key);
        // The first page of a firing (ADR 008 amendment of 22 Dec): first the stale check against the timing in
        // force, read in this transaction, then the day. Later pages belong to the firing that took the day.
        if job.event.after.is_none() {
            let Some(wall) = super::schedule::firing_wall(base) else {
                return Ok(Finish::Dead(Reason::new("automation.spec_invalid")));
            };
            let timing = k
                .setting_in(&s.tx, ctx.tenant, super::tuning::TIMING)
                .await?;
            let Some((at, days)) = super::schedule::timing_of(spec, &timing) else {
                return Ok(Finish::Dead(Reason::new("automation.spec_invalid")));
            };
            if !super::schedule::in_force(wall, at, &days) {
                let tz = k.zone_in(&s.tx, ctx.tenant).await?;
                k.plan_schedule_replacement(
                    &s.tx, ctx.tenant, spec, t.name, wall, &timing, tz, r.now,
                )
                .await?;
                return Ok(skipped("automation.stale"));
            }
            if !k.take_day(&s.tx, ctx.tenant, &spec.id, wall.date()).await? {
                return Ok(skipped(super::schedule::ALREADY_FIRED));
            }
        }
        let view = k.residual(s, ctx, t, "view")?;
        if view == crate::Residual::Never {
            return Ok(Finish::Done);
        }
        // Every job of a firing is planned for the firing's instant (claims take them in that order).
        let firing = job
            .event
            .at
            .as_deref()
            .and_then(|a| DateTime::parse_from_rfc3339(a).ok())
            .map_or(r.now, |a| a.with_timezone(&Utc));
        let capped =
            || Finish::Dead(Reason::new("automation.fanout_capped").with("max", r.fanout_max));
        // An `always_runs` flow is never cut short: every row its filter selects has its turn in each firing.
        let left = match spec.always_runs {
            true => r.page,
            false => r.fanout_max - job.event.count,
        };
        let lim = r.page.min(left);
        if lim <= 0 {
            return Ok(capped());
        }
        // The declared filter selects in SQL, with `now` at the firing's instant (the same for every page), so only
        // matching rows are read and counted against the cap. One that no longer checks is a dead letter.
        let settings = k.schedule_settings(&s.tx, ctx.tenant, spec).await?;
        let compiled = match fanout_plan(k, t, spec, firing, &settings) {
            Ok(None) => None,
            Ok(Some(plan)) => Some(k.compile_filter(s, ctx, t, plan).await?),
            Err(detail) => {
                return Ok(Finish::Dead(
                    Reason::new("automation.spec_invalid").with("detail", detail),
                ));
            }
        };
        // One row more than the page tells whether another page follows.
        let mut q = ListQuery::default()
            .order("id", Dir::Asc)
            .limit((lim + 1) as u32);
        if let Some(after) = job.event.after {
            q = q.filter("id", Op::Gt, Value::Uuid(after));
        }
        let rows =
            s.tx.query(&query::select_list_with(
                t,
                ctx.tenant,
                &q,
                compiled.as_ref(),
                &view,
                k.limits.list,
                &[],
                &[],
                &[],
            )?)
            .await?;
        let more = rows.len() as i64 > lim;
        let mut last = None;
        for row in rows.iter().take(lim as usize) {
            let rec = crate::db::decode(t, row)?;
            let Some(Value::Uuid(id)) = rec.get(t.id_column) else {
                continue;
            };
            last = Some(*id);
            let child = NewJob {
                kind: JobKind::Run,
                spec,
                key: format!("{base}/r/{id}"),
                table: t.name,
                record: Some(*id),
                event: JobEvent {
                    at: job.event.at.clone(),
                    ..JobEvent::of(EventKind::Schedule)
                },
                depth: job.depth,
                next_at: asap(),
                planned_at: firing,
                dead: None,
            };
            k.insert_job(&s.tx, ctx.tenant, child).await?;
        }
        if more && let Some(last) = last {
            let count = job.event.count + lim;
            // Past `automations.fanout_max` the next page is planned dead: one firing cannot plan without end.
            let dead = (count >= r.fanout_max && !spec.always_runs)
                .then(|| Reason::new("automation.fanout_capped").with("max", r.fanout_max));
            let ev = JobEvent {
                after: Some(last),
                count,
                ..job.event.clone()
            };
            let next = NewJob {
                kind: JobKind::Fanout,
                spec,
                key: format!("{base}/after/{last}"),
                table: t.name,
                record: None,
                event: ev,
                depth: job.depth,
                next_at: asap(),
                planned_at: firing,
                dead,
            };
            k.insert_job(&s.tx, ctx.tenant, next).await?;
        }
        Ok(Finish::Done)
    }

    /// Runs one job in one transaction. `crash`: stop right before the commit, as if the process died.
    async fn run_tx(
        &self,
        tenant: TenantId,
        job: &ClaimedJob,
        r: &Round,
        crash: bool,
    ) -> Result<JobOutcome, KernelError> {
        let k = &*self.kernel;
        let (ctx, spec) = match (job.kind, job.spec.clone()) {
            (JobKind::Timer, _) => (RequestCtx::system(tenant, Cause::Timer), None),
            // A bulk job acts as the caller who sent it, judged by their access as it is when each item runs.
            (JobKind::Bulk, _) => match job.requester.filter(|c| c.tenant == tenant) {
                Some(c) => (c, None),
                None => {
                    let reason = Reason::new("automation.spec_invalid");
                    return self.settle(tenant, job, r, Settle::Dead, &reason).await;
                }
            },
            (_, Some(spec)) => (principal_ctx(tenant, &spec.run_as), Some(spec)),
            (_, None) => {
                let reason = Reason::new("automation.spec_invalid");
                return self.settle(tenant, job, r, Settle::Dead, &reason).await;
            }
        };
        let mut s = k.open(&ctx, true).await?;
        s.depth = job.depth + 1;
        s.owed = spec.as_ref().is_some_and(|sp| sp.always_runs);
        if job.kind == JobKind::Bulk {
            // A bulk job's writes are its caller's request (depth 0), not a step of an automation chain.
            s.depth = job.depth;
        }
        let res = async {
            // First statement: the lease is still ours and not expired. It also locks the job row until commit,
            // so no other worker can claim it while this run is in flight.
            if !Kernel::lease_touch_in(&s.tx, &QUEUE, tenant, job.id, self.owner, r.lease_secs)
                .await?
            {
                return Ok(None);
            }
            // Gap 4: a job on an entity whose module is off for the tenant does not run (no command, no message,
            // no fan-out). It is skipped, never dead; an unreadable module set is an error, so the job is retried.
            // A module timer whose module is off is kept (deferred, attempt given back) and runs once the module is
            // on again, as the in-process timers did.
            let on = k.module_on(&s.tx, tenant, k.exposed(&job.table)?).await?;
            // A paused flow's job waits (`held`, its due time kept) and is never claimed until the flow resumes.
            // Read in the job's own transaction: a pause committed before this point holds the job.
            let paused = match &spec {
                Some(sp) => listed(k, &s, tenant, PAUSED, &sp.id).await?,
                None => false,
            };
            // A flow the tenant turned off (ADR 008 amendment of 22 Dec): its due job settles skipped and never runs
            // later. Only when the job's own version lets a tenant turn it off; read in the job's transaction.
            let off = match &spec {
                Some(sp) if sp.tenant.can_turn_off => {
                    listed(k, &s, tenant, super::tuning::OFF_KEY, &sp.id).await?
                }
                _ => false,
            };
            let f = match (job.kind, &spec) {
                (JobKind::Timer, _) if !on => Finish::Deferred(
                    Reason::new(super::replan::MODULE_OFF),
                    r.now + backoff(r.retry_base, r.retry_max, 1),
                ),
                (JobKind::Timer, _) => self.s_timer(&s, &ctx, job, r).await?,
                // Each item meets the module gate in its own command; the job itself always runs.
                (JobKind::Bulk, _) => match k.s_bulk(&s, &ctx, job.id).await? {
                    true => Finish::Done,
                    false => Finish::Continue,
                },
                // What the pack owes the people it keeps data about does not end with the module that keeps it.
                _ if !on && !s.owed => skipped("automation.module_off"),
                _ if off => skipped(super::tuning::OFF_REASON),
                _ if paused => Finish::Held,
                (JobKind::Fanout, Some(sp)) => self.s_fanout(&s, &ctx, job, sp, r).await?,
                (JobKind::Run, Some(sp)) => self.s_run(&s, &ctx, job, sp).await?,
                (_, None) => Finish::Dead(Reason::new("automation.spec_invalid")),
            };
            let paused_reason = Reason::new("automation.paused");
            let (state, reason, outcome, next_at, give_back) = match f {
                Finish::Done => (Settled::Done.as_str(), None, JobOutcome::Done, r.now, false),
                Finish::Skipped(x) => {
                    let o = JobOutcome::Skipped(x.code.clone());
                    (Settled::Skipped.as_str(), Some(x), o, r.now, false)
                }
                Finish::Dead(x) => {
                    let o = JobOutcome::Dead(x.code.clone());
                    (Settled::Dead.as_str(), Some(x), o, r.now, false)
                }
                Finish::Shadowed(x) => (
                    Settled::Done.as_str(),
                    Some(x),
                    JobOutcome::Shadowed,
                    r.now,
                    false,
                ),
                Finish::Held => (
                    Settled::Held.as_str(),
                    Some(paused_reason),
                    JobOutcome::Held,
                    job.next_at,
                    true,
                ),
                Finish::Deferred(x, at) => (QUEUE.ready, Some(x), JobOutcome::Deferred, at, true),
                Finish::Continue => (QUEUE.ready, None, JobOutcome::Continued, r.now, true),
            };
            let rel = Release {
                state,
                next_at,
                reason: reason.as_ref(),
                give_back,
            };
            if !Kernel::lease_release_in(&s.tx, &QUEUE, tenant, job.id, self.owner, rel).await? {
                return Ok(None);
            }
            Ok::<_, KernelError>(Some(outcome))
        }
        .await;
        match res {
            Ok(Some(_)) if crash => {
                drop(s);
                Err(KernelError::Db("crashed before commit (test)".into()))
            }
            Ok(Some(o)) => {
                k.finish(s, Ok(())).await?;
                Ok(o)
            }
            Ok(None) => {
                let _ = s.tx.rollback().await;
                Ok(JobOutcome::LostLease)
            }
            Err(e) => {
                let _ = s.tx.rollback().await;
                Err(e)
            }
        }
    }

    /// Releases a job after a failed run (in its own transaction, guarded by the lease).
    async fn settle(
        &self,
        tenant: TenantId,
        job: &ClaimedJob,
        r: &Round,
        to: Settle,
        reason: &Reason,
    ) -> Result<JobOutcome, KernelError> {
        let (state, next_at) = match to {
            Settle::Retry => (
                QUEUE.ready,
                r.now + backoff(r.retry_base, r.retry_max, job.attempts),
            ),
            Settle::Dead => (Settled::Dead.as_str(), r.now),
        };
        let rel = Release {
            state,
            next_at,
            reason: Some(reason),
            give_back: false,
        };
        let ours = self
            .kernel
            .lease_release(&QUEUE, tenant, job.id, self.owner, rel)
            .await?;
        Ok(match (ours, to) {
            (false, _) => JobOutcome::LostLease,
            (true, Settle::Dead) => JobOutcome::Dead(reason.code.clone()),
            (true, Settle::Retry) => JobOutcome::Retry,
        })
    }

    async fn run_in(
        &self,
        tenant: TenantId,
        job: &ClaimedJob,
        r: &Round,
    ) -> Result<JobOutcome, KernelError> {
        match self.run_tx(tenant, job, r, false).await {
            Ok(o) => Ok(o),
            Err(e) => match permanent(&e, &self.rerun_cures()) {
                Some(reason) => self.settle(tenant, job, r, Settle::Dead, &reason).await,
                None if job.attempts >= r.max_attempts => {
                    let reason = Reason::new("automation.attempts_exhausted")
                        .with("attempts", job.attempts)
                        .with("last", "automation.run_failed");
                    self.settle(tenant, job, r, Settle::Dead, &reason).await
                }
                None => {
                    let reason = Reason::new("automation.run_failed");
                    self.settle(tenant, job, r, Settle::Retry, &reason).await
                }
            },
        }
    }

    /// Reason codes the registry declares `rerun_cures`.
    fn rerun_cures(&self) -> BTreeSet<String> {
        self.kernel
            .automation_decls()
            .map(|d| d.rerun_cures.clone())
            .unwrap_or_default()
    }

    /// Runs one claimed job.
    pub async fn run_job(&self, tenant: TenantId, job: &ClaimedJob) -> PortResult<JobOutcome> {
        let r = self.round(tenant).await?;
        Ok(self.run_in(tenant, job, &r).await?)
    }

    /// Test support: runs the job up to its commit, then stops as if the process died there.
    #[cfg(any(test, feature = "testkit"))]
    pub async fn run_then_crash(&self, tenant: TenantId, job: &ClaimedJob) -> PortResult<()> {
        let r = self.round(tenant).await?;
        let _ = self.run_tx(tenant, job, &r, true).await;
        Ok(())
    }

    /// One bounded round for one tenant: plan schedules, claim one batch, run each job (a failing job is
    /// settled and the others go on).
    pub async fn run_once(&self, tenant: TenantId) -> PortResult<RunReport> {
        if self.stop.requested() {
            return Ok(RunReport::default());
        }
        let r = self.round(tenant).await?;
        let mut rep = RunReport {
            resumed: self.resume(tenant).await?,
            planned: self.plan(tenant, &r).await?,
            ..Default::default()
        };
        let (jobs, dead) = self.k_claim(tenant, &r).await?;
        rep.dead += dead;
        for (i, j) in jobs.iter().enumerate() {
            self.before_job(i);
            if self.stop.requested() {
                rep.released += self
                    .kernel
                    .lease_release_owned(&QUEUE, tenant, self.owner, None)
                    .await?;
                break;
            }
            // A job that could not even be settled (the database went away) keeps its lease until it runs
            // out, then it is claimed again: a retry.
            let o = match self.run_in(tenant, j, &r).await {
                Ok(o) => o,
                Err(_) => JobOutcome::Retry,
            };
            rep.add(&o);
        }
        Ok(rep)
    }

    /// Rounds until a tenant has nothing due (jobs planned by a round, such as fan-out children, run too).
    pub async fn drain(&self, tenant: TenantId) -> PortResult<RunReport> {
        let mut total = RunReport::default();
        loop {
            let r = self.run_once(tenant).await?;
            total.merge(&r);
            if r.handled() == 0 || r.settled() == 0 {
                return Ok(total);
            }
        }
    }

    /// One bounded round for every tenant, so a busy tenant cannot starve the others. A failing tenant does not
    /// stop the others.
    pub async fn run_all(&self) -> Vec<(TenantId, PortResult<RunReport>)> {
        let tenants = match self.kernel.tenant_ids().await {
            Ok(t) => t,
            Err(e) => return vec![(TenantId(Uuid::nil()), Err(e.into()))],
        };
        let mut out = vec![];
        for t in tenants {
            if self.stop.requested() {
                break;
            }
            out.push((t, self.run_once(t).await));
        }
        out
    }
}
