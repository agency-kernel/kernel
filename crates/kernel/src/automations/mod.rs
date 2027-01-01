//! Automations and durable jobs on Postgres (ADR 008 amendment, docs/automations.md).
//!
//! - **Declared, never coded.** Automations come from the pack's `automations.yaml`: a closed trigger vocabulary
//!   (record created, changed, state entered, a time relative to a record field, a schedule in the tenant's
//!   zone), a CEL condition, and actions that are blueprint commands or declared message steps.
//! - **Planned in the write's transaction.** A write through the kernel's one door that matches a record trigger
//!   inserts a `jobs` row in the same transaction (the outbox pattern): nothing runs before the write commits,
//!   and a rolled-back write plans nothing (C2). Schedules are planned by the runner, one firing ahead.
//! - **Pinned.** A job copies the live automation version (`spec`) when it is planned; publishing a new version
//!   changes new jobs only.
//! - **Exactly once.** The runner ([`Automations`]) claims due jobs with the generic lease core
//!   (`FOR UPDATE SKIP LOCKED`, attempts, dead letter) and runs each one in **one** transaction: guarded lease
//!   touch first (which also locks the row), then the condition and the actions through the kernel's command
//!   door as the automation's declared system principal, then the guarded completion. A crash anywhere before
//!   the commit leaves nothing; a worker whose lease expired changes nothing.
//! - **Due times on the database clock**, shifted by the tenant's test clock only (`Kernel::due_now`), so
//!   instances with skewed clocks agree on what is due, and test tenants can still travel in time (ADR 023).
mod counted;
pub mod doc;
mod replan;
pub(crate) mod run;
mod schedule;
pub(crate) mod time;
pub(crate) mod tuning;
mod unit;

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use kernel_api::{ActorId, ConfigKey, Reason, Record, RequestCtx, TenantId, Value};
use manifest::{AutomationDecl, Manifest, Trigger};
use uuid::Uuid;

pub(crate) use run::from_port;
#[cfg(test)]
pub(crate) use run::told;
pub use run::{Automations, ClaimedJob, JobOutcome, RunReport};
pub use unit::JobUnit;

use crate::catalog::Table;
use crate::lease::LeasedTable;
use crate::query::{self, Binder};
use crate::{Kernel, KernelError, Session};

/// Job table (kernel catalog).
pub(crate) const JOBS: &str = "jobs";
/// The job queue: `pending` jobs are claimed into `running`, in the order they were planned for (lesson C48).
pub(crate) static QUEUE: LeasedTable =
    LeasedTable::new(JOBS, "pending", "running").ordered_by("planned_at");

/// The database clock (`$1` binds the transaction's tenant, as every kernel statement does).
pub(crate) const DB_NOW: &str = "SELECT now(), $1::uuid";

pub(crate) const TIME_ZONE: ConfigKey = ConfigKey("tenant.time_zone");
/// Postgres timestamps have microseconds (a unit, not a limit).
const NANOS_PER_MICRO: i64 = 1_000;
const MAX_DEPTH: ConfigKey = ConfigKey("automations.max_chain_depth");

/// "As soon as a worker claims it": event jobs carry the earliest instant so no clock decides when they are due;
/// claims take jobs by `planned_at`, so they still wait their turn behind jobs planned earlier.
pub(crate) fn asap() -> DateTime<Utc> {
    DateTime::UNIX_EPOCH
}

/// Fixed statements of the automations code (lint test).
pub(crate) fn static_sql() -> Vec<&'static str> {
    let mut v = vec![
        DB_NOW,
        replan::SKIP_PENDING,
        replan::REVIVE,
        replan::LIVE,
        replan::UNDEFER,
        run::RESUME,
        schedule::DAY_TAKEN,
        run::REPEATED_LOCK,
        counted::TOLD,
        counted::RAN,
        counted::TELL,
    ];
    v.extend(QUEUE.static_sql());
    v
}

/// The actor id of a declared principal: stable across processes, derived from its id, never a user's.
pub fn principal_actor(id: &str) -> ActorId {
    let (hi, lo) = manifest::stable_hash(&format!("automation-principal:{id}"));
    let raw = Uuid::from_u64_pair(hi, lo);
    ActorId(uuid::Builder::from_custom_bytes(*raw.as_bytes()).into_uuid())
}

/// An id no person holds: the system principal (nil) or a declared principal's (`principal_actor`: a custom, version 8
/// uuid; people's ids are random or time-ordered). A person reference (a `User` attribute such as a membership's or
/// an individual's `actor_id`) never names one (G6): a link to a principal would grant nothing, so it is refused.
pub fn reserved_actor(id: Uuid) -> bool {
    id.is_nil() || id.get_version() == Some(uuid::Version::Custom)
}

/// The request context of a declared principal: a flow cause, acting for itself.
pub fn principal_ctx(tenant: TenantId, principal: &str) -> RequestCtx {
    let a = principal_actor(principal);
    RequestCtx {
        tenant,
        actor: a,
        subject: a,
        cause: kernel_api::Cause::Flow,
    }
}

/// A blueprint instant a module runs a timer job at (`derived.at`, `timers`): the field, and the declared int key
/// of minutes after it (before it, for a declared instant with `before`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TimerPlan {
    /// The job kind (`Blueprint::derive_job`, `Blueprint::timer_job`).
    pub kind: String,
    pub field: String,
    pub offset_key: Option<String>,
    pub before: bool,
}

/// The timer instants of one record: the derived status of the record's lifecycle variant (chosen by its fields
/// fixed at creation, ADR 018), each `at` a timestamp field or a declared instant (field plus or minus its
/// configured offset), and the blueprint's timers. Resolved with the manifest's own variant and instant rules, so
/// the kernel plans what the module computes.
pub(crate) fn timer_plans(
    b: &manifest::Blueprint,
    rec: &Record,
) -> Result<Vec<TimerPlan>, KernelError> {
    let t = b.variant_targets(|f| match rec.get(f) {
        Some(Value::Text(s)) => Some(s.as_str()),
        _ => None,
    });
    let chosen = b.variant_for(&t).map_err(KernelError::Config)?;
    let mut plans = vec![];
    if let Some(d) = b.derived_of(chosen.as_ref()) {
        for at in &d.at {
            plans.push(match b.instants.iter().find(|i| &i.name == at) {
                Some(i) => TimerPlan {
                    kind: b.derive_job(),
                    field: i.field.clone(),
                    offset_key: Some(i.offset_key.clone()),
                    before: i.before,
                },
                None => TimerPlan {
                    kind: b.derive_job(),
                    field: at.clone(),
                    offset_key: None,
                    before: false,
                },
            });
        }
    }
    plans.extend(b.timers.iter().map(|tm| TimerPlan {
        kind: b.timer_job(&tm.id),
        field: tm.field.clone(),
        offset_key: tm.offset_key.clone(),
        before: false,
    }));
    Ok(plans)
}

/// The pack's automations, compiled once per manifest.
#[derive(Debug, Clone, Default)]
pub(crate) struct Declarations {
    /// Live versions with a record trigger, by table.
    pub by_table: BTreeMap<String, Vec<AutomationDecl>>,
    /// Live versions with a `counted` trigger and what they count, by the table of those counted.
    pub counted: BTreeMap<String, Vec<(manifest::Counting, AutomationDecl)>>,
    /// Live versions with a schedule trigger.
    pub schedules: Vec<AutomationDecl>,
    /// Declared principals: actor id to Cedar role.
    pub principals: BTreeMap<Uuid, String>,
    /// Blueprint entity to table.
    pub tables: BTreeMap<String, String>,
    /// Blueprints with module timer instants (`derived`, its variants, `timers`), by table.
    pub timers: BTreeMap<String, manifest::Blueprint>,
    /// The settings that give an offset, of any version: a pending job is pinned to the one it was planned with.
    pub offset_keys: std::collections::BTreeSet<String>,
    /// Every declared automation id (any version): what `flow_set` keys may name.
    pub ids: std::collections::BTreeSet<String>,
    /// Every declared version, as a trail entry names it (`automation.<id>@v<version>`).
    pub listed: std::collections::BTreeSet<String>,
    /// The live version's `tenant:` block of each flow: what `automations.off` and `automations.timing` may set.
    pub tuning: tuning::Tuning,
    /// The live version of every flow, in declaration order (what `GET /v1/settings/automations` lists).
    pub live: Vec<AutomationDecl>,
    /// Those whose live version `always_runs`: no `flow_set` key may name one, and a run reads none for it.
    pub always: std::collections::BTreeSet<String>,
    /// The flow of each automation that follows a command (any version), its table and the commands: the history hides
    /// its runs from who may not see that such a command ran.
    pub after: Vec<(String, String, Vec<String>)>,
    /// The flows of `internal` automations (any version): their trail entries tell an internal field.
    pub internal: std::collections::BTreeSet<String>,
    /// Reason codes declared `rerun_cures` (`reasons.yaml`): a job refused with one is retried, never
    /// dead-lettered.
    pub rerun_cures: std::collections::BTreeSet<String>,
}

impl Declarations {
    pub(crate) fn from_manifest(m: &Manifest) -> Self {
        let tables: BTreeMap<String, String> = m
            .blueprints
            .iter()
            .map(|b| (b.entity.clone(), b.table.clone()))
            .collect();
        let mut d = Self {
            principals: m
                .automations
                .principals
                .iter()
                .map(|p| (principal_actor(&p.id).0, p.role()))
                .collect(),
            tables,
            ..Default::default()
        };
        for b in &m.blueprints {
            let variants = b
                .variants
                .as_ref()
                .is_some_and(|v| v.list.iter().any(|x| x.derived.is_some()));
            if b.derived.is_some() || variants || !b.timers.is_empty() {
                d.timers.insert(b.table.clone(), b.clone());
            }
        }
        d.ids = m
            .automations
            .automations
            .iter()
            .map(|a| a.id.clone())
            .collect();
        d.tuning = tuning::tuning_of(m);
        d.live = m.live_automations().into_iter().cloned().collect();
        d.listed = (m.automations.automations.iter())
            .map(|a| format!("{}@v{}", a.flow(), a.version))
            .collect();
        d.internal = (m.automations.automations.iter())
            .filter(|a| a.internal)
            .map(|a| a.flow())
            .collect();
        d.always = m.always_running().map(String::from).collect();
        d.rerun_cures = m
            .reasons
            .iter()
            .filter(|r| r.rerun_cures)
            .map(|r| r.code.clone())
            .collect();
        let offsets = m.automations.automations.iter().map(|a| &a.trigger);
        d.offset_keys = offsets
            .filter_map(|t| match t {
                Trigger::RelativeTime { offset, .. } => offset.key().map(String::from),
                _ => None,
            })
            .collect();
        d.after = (m.automations.automations.iter())
            .filter_map(|a| match &a.trigger {
                Trigger::CommandRun { entity, commands } => {
                    let table = d.tables.get(entity)?;
                    Some((a.flow(), table.clone(), commands.clone()))
                }
                _ => None,
            })
            .collect();
        for a in m.live_automations() {
            if let Trigger::Counted { by, .. } = &a.trigger {
                let c = m.automations.counting.iter().find(|c| c.id == *by);
                if let Some((c, t)) = c.and_then(|c| Some((c, d.tables.get(&c.entity)?))) {
                    let of = d.counted.entry(t.clone()).or_default();
                    of.push((c.clone(), a.clone()));
                }
            } else if matches!(a.trigger, Trigger::Schedule { .. }) {
                d.schedules.push(a.clone());
            } else if let Some(t) = d.tables.get(a.trigger.entity()) {
                d.by_table.entry(t.clone()).or_default().push(a.clone());
            }
        }
        d
    }
}

/// What a job does (`jobs.kind`, closed list in 0004_automations.sql).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    /// Runs one automation version on one record.
    Run,
    /// A schedule firing: plans one `Run` per record, a page at a time.
    Fanout,
    /// A module timer at a blueprint instant, run by the module's `TimerHandler` in the job's transaction.
    Timer,
    /// A bulk command (planning step 6): its items, a chunk per run, as the caller who sent it (`crate::bulk`).
    Bulk,
}

impl JobKind {
    pub fn as_str(self) -> &'static str {
        match self {
            JobKind::Run => "run",
            JobKind::Fanout => "fanout",
            JobKind::Timer => "timer",
            JobKind::Bulk => "bulk",
        }
    }
    pub(crate) fn parse(s: &str) -> Option<Self> {
        [JobKind::Run, JobKind::Fanout, JobKind::Timer, JobKind::Bulk]
            .into_iter()
            .find(|k| k.as_str() == s)
    }
}

/// Where a job ends (`jobs.state` besides the queue's own `pending` and `running`; 0004_automations.sql).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Settled {
    Done,
    Skipped,
    Dead,
    /// Waiting while its flow is paused (`automations.paused`): never claimed; made `pending` again on resume.
    Held,
}

impl Settled {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Settled::Done => "done",
            Settled::Skipped => "skipped",
            Settled::Dead => "dead",
            Settled::Held => "held",
        }
    }
}

/// What caused a job (`jobs.event`), and what its condition sees as `event`.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct JobEvent {
    pub kind: EventKind,
    /// Fields a change set.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// The blueprint command of a `command_run` job.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Who made the write a record event comes from (F18): conditions read it as `event.actor`, so a pack tells a
    /// provider's cancel (`event.actor == record.provider_id`) from a staff one without code. Absent for time
    /// events, which no one made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<Uuid>,
    /// The command whose cascade made the write (`<entity>.<command>`), absent when nothing cascaded: conditions
    /// read it as `has(event.cascade)`, so a pack tells people once of the command, not once per record it reached.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cascade: Option<String>,
    /// The planned instant (RFC 3339) of a relative-time job or a schedule firing; of an asked erase, its due time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// Key of the schedule firing a fan-out page belongs to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// Last record id of the previous fan-out page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Uuid>,
    /// Records the schedule firing has planned jobs for so far (bounded by `automations.fanout_max`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub count: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum EventKind {
    #[default]
    Created,
    Changed,
    StateEntered,
    CommandRun,
    /// `at` is the day the erase begins.
    EraseAsked,
    RelativeTime,
    Schedule,
    Counted,
    Timer,
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

impl JobEvent {
    pub(crate) fn of(kind: EventKind) -> Self {
        Self {
            kind,
            ..Default::default()
        }
    }
    pub(crate) fn json(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or(serde_json::Value::Null)
    }
}

/// What a write did, for record triggers.
pub(crate) struct WriteEvent {
    pub created: bool,
    /// Fields the write set.
    pub fields: Vec<String>,
    pub from: Option<String>,
    /// The state entered (`None` when the state did not change).
    pub to: Option<String>,
    /// The blueprint command that wrote (`None` for a create or a plain update).
    pub command: Option<String>,
}

/// A job to insert.
pub(crate) struct NewJob<'a> {
    pub kind: JobKind,
    pub spec: &'a AutomationDecl,
    pub key: String,
    pub table: &'a str,
    pub record: Option<Uuid>,
    pub event: JobEvent,
    pub depth: i64,
    pub next_at: DateTime<Utc>,
    /// When the job was meant to run (business time); claims take jobs in this order.
    pub planned_at: DateTime<Utc>,
    /// Planned dead (with this reason) instead of pending.
    pub dead: Option<Reason>,
}

/// Key and event of a relative-time job: keyed by instant, not by version, so a record saved again plans nothing
/// new, and a later version does not add a second run for the same instant.
pub(crate) fn relative_job(
    a: &AutomationDecl,
    record: Uuid,
    at: DateTime<Utc>,
) -> (String, JobEvent) {
    (
        format!("rt/{}/{record}/{}", a.id, at.timestamp()),
        JobEvent {
            at: Some(at.to_rfc3339()),
            ..JobEvent::of(EventKind::RelativeTime)
        },
    )
}

/// The inputs a command action gives, typed by the command's input declarations (checked at load by
/// `manifest::action_inputs`; the command door checks them again, conditional rules included).
pub(crate) fn command_inputs(
    t: &Table,
    c: &manifest::CommandAction,
) -> Result<Record, KernelError> {
    let bad = |_: &str| KernelError::Invalid(Reason::new("automation.spec_invalid"));
    let cmd = t.commands.get(&c.name).ok_or_else(|| bad(&c.name))?;
    typed_inputs(cmd, &c.inputs)
}

/// Inputs a pack gives a command as scalars (an automation's action, a cascade), as the types it declares.
pub(crate) fn typed_inputs(
    cmd: &manifest::CommandDecl,
    given: &BTreeMap<String, String>,
) -> Result<Record, KernelError> {
    let bad = |_: &str| KernelError::Invalid(Reason::new("automation.spec_invalid"));
    let mut out = Record::new();
    for (name, v) in given {
        let i = cmd
            .inputs
            .iter()
            .find(|i| &i.name == name)
            .ok_or_else(|| bad(name))?;
        let value = match i.ty {
            manifest::FieldType::Text => Value::Text(v.clone()),
            manifest::FieldType::Int => Value::Int(v.parse().map_err(|_| bad(name))?),
            // Refused as a command input at load (x-decimal-field, part A).
            manifest::FieldType::Decimal => return Err(bad(name)),
            manifest::FieldType::Bool => Value::Bool(v.parse().map_err(|_| bad(name))?),
            manifest::FieldType::Uuid => Value::Uuid(Uuid::parse_str(v).map_err(|_| bad(name))?),
            manifest::FieldType::Timestamp => Value::Time(
                DateTime::parse_from_rfc3339(v)
                    .map_err(|_| bad(name))?
                    .with_timezone(&Utc),
            ),
            manifest::FieldType::Date => Value::Date(v.parse().map_err(|_| bad(name))?),
            manifest::FieldType::Json => {
                Value::Json(serde_json::from_str(v).map_err(|_| bad(name))?)
            }
            // Refused as a command input at load: a file comes only through the files port (ADR 031).
            manifest::FieldType::File => return Err(bad(name)),
        };
        out.insert(name.clone(), value);
    }
    Ok(out)
}

fn time_of(r: &Record, f: &str) -> Option<DateTime<Utc>> {
    match r.get(f) {
        Some(Value::Time(t)) => Some(*t),
        _ => None,
    }
}

impl Kernel {
    /// Every schedule's fan-out filter checks against its table's list contract (closed lists, references, value
    /// types, the declared filter limits). The manifest has already type-checked it; this is the kernel's half of
    /// the load-time check, run once when the host starts (a filter that fails here would dead-letter firings).
    pub fn check_fanout_filters(&self) -> Result<(), KernelError> {
        let Some(d) = self.automation_decls() else {
            return Ok(());
        };
        for a in &d.schedules {
            let table = d
                .tables
                .get(a.trigger.entity())
                .ok_or_else(|| KernelError::Config(format!("{}: no table", a.id)))?;
            // Any int stands for a setting here: what is checked is the filter's shape.
            let some = |n: &String| (n.clone(), 0);
            let settings = a.trigger.settings().keys().map(some).collect();
            run::fanout_plan(
                self,
                self.exposed(table)?,
                a,
                DateTime::UNIX_EPOCH,
                &settings,
            )
            .map_err(|e| {
                KernelError::Config(format!("automation {} v{}: filter: {e}", a.id, a.version))
            })?;
        }
        Ok(())
    }

    /// The role of a declared automation principal.
    pub(crate) fn automation_role(&self, actor: ActorId) -> Option<String> {
        self.config
            .as_ref()?
            .automations
            .principals
            .get(&actor.0)
            .cloned()
    }

    pub(crate) fn automation_decls(&self) -> Option<&Declarations> {
        self.config.as_ref().map(|c| &c.automations)
    }

    /// Business "now" for due times: the database clock plus the tenant's test-clock shift (`clock - wall`, zero
    /// in production). Instances whose own clocks are skewed agree, since the shift of a real clock is zero.
    pub(crate) async fn due_now(&self, tenant: TenantId) -> Result<DateTime<Utc>, KernelError> {
        // The shift is read before the database time, so the result is never behind a controlled clock: a job due
        // exactly at the instant the test clock was set to is due (read after, it lagged by the round trip).
        let shift = self.clock.now(tenant) - self.wall.now(tenant);
        let tx = self.begin(tenant, false).await?;
        let rows = tx
            .query(&Binder::new(tenant).finish(DB_NOW.to_string()))
            .await;
        Self::due_at(shift, Self::end(tx, rows).await?)
    }

    /// [`Kernel::due_now`] read on the transaction the caller holds: code holding one opens no other (check-own-1).
    pub(crate) async fn due_now_in(
        &self,
        tx: &crate::db::tx::TenantTx,
        tenant: TenantId,
    ) -> Result<DateTime<Utc>, KernelError> {
        let shift = self.clock.now(tenant) - self.wall.now(tenant);
        let rows = tx
            .query(&Binder::new(tenant).finish(DB_NOW.to_string()))
            .await?;
        Self::due_at(shift, rows)
    }

    /// The database time of `rows` moved by the controlled clock's `shift`.
    fn due_at(
        shift: chrono::TimeDelta,
        rows: Vec<tokio_postgres::Row>,
    ) -> Result<DateTime<Utc>, KernelError> {
        let db: DateTime<Utc> = rows
            .first()
            .ok_or_else(|| KernelError::Db("now() returned no row".into()))?
            .try_get(0)
            .map_err(|e| KernelError::Db(e.to_string()))?;
        // The database time has microseconds and the clocks nanoseconds: rounded up, the lag of the truncation
        // (under a microsecond) does not move an instant set on the controlled clock out of reach.
        let t = db + shift;
        let sub = i64::from(t.timestamp_subsec_nanos()) % NANOS_PER_MICRO;
        Ok(if sub == 0 {
            t
        } else {
            t + chrono::TimeDelta::nanoseconds(NANOS_PER_MICRO - sub)
        })
    }

    /// The tenant's zone (typed config, checked at write). One that still does not parse is an error, never UTC.
    pub(crate) async fn zone_in(
        &self,
        tx: &crate::db::tx::TenantTx,
        tenant: TenantId,
    ) -> Result<Tz, KernelError> {
        let v = self.setting_in(tx, tenant, TIME_ZONE).await?;
        v.as_str().and_then(|s| s.parse().ok()).ok_or_else(|| {
            KernelError::Invalid(Reason::new("config.unknown_time_zone").with("key", TIME_ZONE.0))
        })
    }

    /// Inserts a job unless one with its key exists. `true` when inserted.
    pub(crate) async fn insert_job(
        &self,
        tx: &crate::db::tx::TenantTx,
        tenant: TenantId,
        j: NewJob<'_>,
    ) -> Result<bool, KernelError> {
        let t = self.internal(JOBS)?;
        let spec = serde_json::to_value(j.spec)
            .map_err(|e| KernelError::Config(format!("automation spec: {e}")))?;
        let text = |v: &str| Value::Text(v.to_string());
        let mut rec = Record::from([
            ("kind".to_string(), text(j.kind.as_str())),
            ("flow".to_string(), text(&j.spec.id)),
            ("version".to_string(), Value::Int(j.spec.version)),
            ("job_key".to_string(), text(&j.key)),
            ("entity".to_string(), text(j.table)),
            (
                "record_id".to_string(),
                j.record.map_or(Value::Null, Value::Uuid),
            ),
            ("spec".to_string(), Value::Json(spec)),
            ("event".to_string(), Value::Json(j.event.json())),
            ("depth".to_string(), Value::Int(j.depth)),
            ("next_at".to_string(), Value::Time(j.next_at)),
            ("planned_at".to_string(), Value::Time(j.planned_at)),
        ]);
        if let Some(r) = j.dead {
            rec.insert("state".into(), text(Settled::Dead.as_str()));
            rec.insert("reason".into(), Value::Json(crate::lease::reason_json(&r)));
        }
        let (built, _) = query::insert(t, tenant, &rec)?;
        Ok(!tx
            .query(&query::ignoring_duplicates(built))
            .await?
            .is_empty())
    }

    /// Plans the jobs a write triggers, in the write's transaction. A write by a job (depth > 0) plans jobs one
    /// level deeper; past `automations.max_chain_depth` they are planned dead (`automation.chain_too_deep`), so a
    /// loop of automations stops and stays visible.
    pub(crate) async fn plan_on_write(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        ev: &WriteEvent,
        rec: &Record,
    ) -> Result<(), KernelError> {
        let Some(d) = self.automation_decls() else {
            return Ok(());
        };
        let list = d.by_table.get(t.name).map(Vec::as_slice).unwrap_or(&[]);
        let timers = d.timers.get(t.name);
        let counted = d.counted.get(t.name).map(Vec::as_slice).unwrap_or(&[]);
        if list.is_empty() && timers.is_none() && counted.is_empty() {
            return Ok(());
        }
        let Some(Value::Uuid(id)) = rec.get(t.id_column) else {
            return Err(KernelError::Db("written record without id".into()));
        };
        let id = *id;
        if let Some(b) = timers {
            self.plan_timers(s, ctx, t, ev, rec, id, &timer_plans(b, rec)?)
                .await?;
        }
        self.plan_counts(s, ctx, d, counted, ev, rec, id).await?;
        let mut zone = None;
        let mut timing: Option<serde_json::Value> = None;
        let mut max_depth = None;
        for a in list {
            let event_key = |kind: &str| format!("ev/{}/{kind}/{id}/{}", a.id, Uuid::now_v7());
            let planned = match &a.trigger {
                Trigger::RecordCreated { .. } if ev.created => Some((
                    event_key("created"),
                    asap(),
                    JobEvent::of(EventKind::Created),
                )),
                Trigger::RecordChanged { fields, .. }
                    if !ev.created
                        && (fields.is_empty() || fields.iter().any(|f| ev.fields.contains(f))) =>
                {
                    Some((
                        event_key("changed"),
                        asap(),
                        JobEvent {
                            fields: ev.fields.clone(),
                            ..JobEvent::of(EventKind::Changed)
                        },
                    ))
                }
                Trigger::StateEntered { states, .. } => match &ev.to {
                    Some(to) if states.contains(to) => Some((
                        event_key("entered"),
                        asap(),
                        JobEvent {
                            from: ev.from.clone(),
                            to: Some(to.clone()),
                            ..JobEvent::of(EventKind::StateEntered)
                        },
                    )),
                    _ => None,
                },
                Trigger::CommandRun { commands, .. } => match &ev.command {
                    Some(c) if commands.contains(c) => Some((
                        event_key("command"),
                        asap(),
                        JobEvent {
                            fields: ev.fields.clone(),
                            from: ev.from.clone(),
                            to: ev.to.clone(),
                            command: Some(c.clone()),
                            ..JobEvent::of(EventKind::CommandRun)
                        },
                    )),
                    _ => None,
                },
                Trigger::RelativeTime {
                    field,
                    offset,
                    where_in,
                    ..
                } if (ev.created || ev.fields.contains(field))
                    && where_in.iter().all(|(f, values)| {
                        matches!(rec.get(f), Some(Value::Text(v)) if values.contains(v))
                    }) =>
                {
                    let Some(base) = time_of(rec, field) else {
                        continue;
                    };
                    let tz = match zone {
                        Some(z) => z,
                        None => {
                            let z = self.zone_in(&s.tx, ctx.tenant).await?;
                            zone = Some(z);
                            z
                        }
                    };
                    if timing.is_none() {
                        timing = Some(self.setting_in(&s.tx, ctx.tenant, tuning::TIMING).await?);
                    }
                    // The tenant's offset when this version allows it (ADR 008 amendment of 22 Dec).
                    let none = serde_json::Value::Null;
                    let (offset, _) =
                        tuning::offset_for(a, offset, timing.as_ref().unwrap_or(&none));
                    // An offset that names a setting of the agency reads it (unless the timing above replaced it).
                    let offset = self.offset_in(&s.tx, ctx.tenant, &offset).await?;
                    let Some(at) = time::relative_instant(base, &offset, tz) else {
                        continue;
                    };
                    let (key, event) = relative_job(a, id, at);
                    Some((key, at, event))
                }
                _ => None,
            };
            let Some((key, next_at, mut event)) = planned else {
                continue;
            };
            // A record event carries the write's actor (F18); a time event has none.
            if matches!(
                event.kind,
                EventKind::Created
                    | EventKind::Changed
                    | EventKind::StateEntered
                    | EventKind::CommandRun
            ) {
                event.actor = Some(ctx.actor.0);
                event.cascade = s.cascade_of.lock().ok().and_then(|c| c.clone());
            }
            let max = match max_depth {
                Some(m) => m,
                None => {
                    let m = self
                        .setting_in(&s.tx, ctx.tenant, MAX_DEPTH)
                        .await?
                        .as_i64()
                        .ok_or_else(|| {
                            KernelError::Config(format!("{} is not an int", MAX_DEPTH.0))
                        })?;
                    max_depth = Some(m);
                    m
                }
            };
            let dead = (s.job_depth() >= max)
                .then(|| Reason::new("automation.chain_too_deep").with("depth", max));
            let planned_at = if next_at == asap() {
                self.clock.now(ctx.tenant)
            } else {
                next_at
            };
            // A relative time is keyed by its instant: a job skipped there earlier (the agency changed its timing, then
            // the record moved back onto it) is pending again. Any other key is new.
            let again = (matches!(a.trigger, Trigger::RelativeTime { .. }) && dead.is_none())
                .then(|| key.clone());
            let new = self.insert_job(
                &s.tx,
                ctx.tenant,
                NewJob {
                    kind: JobKind::Run,
                    spec: a,
                    key,
                    table: t.name,
                    record: Some(id),
                    event,
                    depth: s.job_depth(),
                    next_at,
                    planned_at,
                    dead,
                },
            );
            if !new.await?
                && let Some(key) = again
            {
                self.revive_or_live(&s.tx, ctx.tenant, key, next_at).await?;
            }
        }
        Ok(())
    }
}

impl Kernel {
    /// Plans the module timer jobs of a write, in its transaction: one per declared instant whose field the write
    /// set (or every one on create), keyed by (kind, record, instant), so saving the record again plans nothing new
    /// and a rolled-back write plans nothing. A job whose instant no longer matches the record when it runs is the
    /// module's to judge (the occurrence module skips a moved alert); the write that moved it planned the new one.
    #[allow(clippy::too_many_arguments)]
    async fn plan_timers(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        ev: &WriteEvent,
        rec: &Record,
        id: Uuid,
        plans: &[TimerPlan],
    ) -> Result<(), KernelError> {
        for p in plans {
            if !(ev.created || ev.fields.contains(&p.field)) {
                continue;
            }
            let Some(base) = time_of(rec, &p.field) else {
                continue;
            };
            let at = match &p.offset_key {
                None => base,
                Some(k) => {
                    let minutes = self
                        .setting_in_str(&s.tx, ctx.tenant, k)
                        .await?
                        .as_i64()
                        .ok_or_else(|| KernelError::Config(format!("{k} is not an int")))?;
                    base + chrono::TimeDelta::minutes(if p.before { -minutes } else { minutes })
                }
            };
            self.insert_timer_job(&s.tx, ctx.tenant, &p.kind, t.name, id, at, s.job_depth())
                .await?;
        }
        Ok(())
    }

    /// `Write::Timer`: a timer job a module plans in its unit of work. The kind must be one the record's table
    /// declares (`Blueprint::has_job`, any variant), the tenant must be the caller's and the record visible
    /// to the caller; the job is planned one chain level deeper, like any job a write plans.
    pub(crate) async fn s_plan_timer(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        job: &kernel_api::TimerJob,
    ) -> Result<Record, KernelError> {
        let refused =
            |code: &str| KernelError::Invalid(Reason::new(code).with("kind", job.kind.as_str()));
        if job.tenant != ctx.tenant {
            return Err(KernelError::Forbidden);
        }
        let table = self
            .automation_decls()
            .and_then(|d| d.timers.iter().find(|(_, b)| b.has_job(&job.kind)))
            .map(|(table, _)| table)
            .ok_or_else(|| refused("automation.spec_invalid"))?;
        let t = self.exposed(table)?;
        self.s_get(s, ctx, t.name, job.record).await?;
        let inserted = self
            .insert_timer_job(
                &s.tx,
                ctx.tenant,
                &job.kind,
                t.name,
                job.record.0,
                job.at,
                s.depth,
            )
            .await?;
        Ok(Record::from([(
            "duplicate".to_string(),
            Value::Bool(!inserted),
        )]))
    }

    /// Inserts a timer job unless one with its key exists. `true` when inserted.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn insert_timer_job(
        &self,
        tx: &crate::db::tx::TenantTx,
        tenant: TenantId,
        kind: &str,
        table: &str,
        record: Uuid,
        at: DateTime<Utc>,
        depth: i64,
    ) -> Result<bool, KernelError> {
        let key = timer_key(kind, record, at);
        self.insert_timer_job_keyed(tx, tenant, kind, table, record, at, depth, &key)
            .await
    }

    /// [`Self::insert_timer_job`] under a key of the caller's (a job that must run even when one for the same
    /// instant already ran, such as a derivation a related record's change asks for).
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn insert_timer_job_keyed(
        &self,
        tx: &crate::db::tx::TenantTx,
        tenant: TenantId,
        kind: &str,
        table: &str,
        record: Uuid,
        at: DateTime<Utc>,
        depth: i64,
        key: &str,
    ) -> Result<bool, KernelError> {
        let jobs = self.internal(JOBS)?;
        let text = |v: &str| Value::Text(v.to_string());
        let event = JobEvent {
            at: Some(at.to_rfc3339()),
            ..JobEvent::of(EventKind::Timer)
        };
        let rec = Record::from([
            ("kind".to_string(), text(JobKind::Timer.as_str())),
            ("flow".to_string(), text(kind)),
            ("version".to_string(), Value::Int(0)),
            ("job_key".to_string(), text(key)),
            ("entity".to_string(), text(table)),
            ("record_id".to_string(), Value::Uuid(record)),
            ("spec".to_string(), Value::Json(serde_json::json!({}))),
            ("event".to_string(), Value::Json(event.json())),
            ("depth".to_string(), Value::Int(depth)),
            ("next_at".to_string(), Value::Time(at)),
            ("planned_at".to_string(), Value::Time(at)),
        ]);
        let (built, _) = query::insert(jobs, tenant, &rec)?;
        Ok(!tx
            .query(&query::ignoring_duplicates(built))
            .await?
            .is_empty())
    }
}

/// Idempotency key of a timer job: one per (kind, record, instant).
pub(crate) fn timer_key(kind: &str, record: Uuid, at: DateTime<Utc>) -> String {
    format!("tm/{kind}/{record}/{}", at.timestamp())
}

/// Values a condition sees and actions read.
pub(crate) mod cel {
    use std::collections::HashMap;
    use std::sync::Arc;

    use cel_interpreter::{Context, Program, Value as Cel};
    use chrono::{DateTime, Utc};
    use kernel_api::{Record, Value};

    pub(crate) fn of(v: &Value) -> Cel {
        match v {
            Value::Null => Cel::Null,
            Value::Uuid(u) => Cel::String(Arc::new(u.to_string())),
            Value::Text(s) => Cel::String(Arc::new(s.clone())),
            Value::Int(i) => Cel::Int(*i),
            // Rules compare a decimal as a double (x-decimal-field); its canonical text parses.
            Value::Decimal(d) => Cel::Float(d.parse().unwrap_or_default()),
            Value::Bool(b) => Cel::Bool(*b),
            Value::Time(t) => Cel::Timestamp(t.fixed_offset()),
            Value::Date(d) => Cel::String(Arc::new(d.to_string())),
            Value::Json(j) => json(j),
        }
    }

    pub(crate) fn json(j: &serde_json::Value) -> Cel {
        match j {
            serde_json::Value::Null => Cel::Null,
            serde_json::Value::Bool(b) => Cel::Bool(*b),
            serde_json::Value::Number(n) => n
                .as_i64()
                .map(Cel::Int)
                .unwrap_or_else(|| Cel::Float(n.as_f64().unwrap_or_default())),
            serde_json::Value::String(s) => Cel::String(Arc::new(s.clone())),
            serde_json::Value::Array(a) => Cel::List(Arc::new(a.iter().map(json).collect())),
            serde_json::Value::Object(o) => {
                let m: HashMap<String, Cel> = o.iter().map(|(k, v)| (k.clone(), json(v))).collect();
                m.into()
            }
        }
    }

    /// Evaluates a condition over `record`, `event` and `now`. Anything but a boolean is an error, never a silent
    /// false; a panic of the interpreter is an error too.
    #[cfg(test)]
    pub(crate) fn holds(
        src: &str,
        record: &Record,
        event: &serde_json::Value,
        now: DateTime<Utc>,
    ) -> Result<bool, String> {
        holds_with(src, record, Cel::Null, Cel::Null, event, now)
    }

    /// The same, with the parent records and the tenant's settings the condition reads (`related`, `settings`).
    pub(crate) fn holds_with(
        src: &str,
        record: &Record,
        related: Cel,
        settings: Cel,
        event: &serde_json::Value,
        now: DateTime<Utc>,
    ) -> Result<bool, String> {
        let rec: HashMap<String, Cel> = record.iter().map(|(k, v)| (k.clone(), of(v))).collect();
        let (src, event) = (src.to_string(), json(event));
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let p = Program::compile(&src).map_err(|e| e.to_string())?;
            let mut c = Context::default();
            c.add_variable_from_value("record", rec);
            c.add_variable_from_value("related", related);
            c.add_variable_from_value("settings", settings);
            c.add_variable_from_value("event", event);
            c.add_variable_from_value("now", Cel::Timestamp(now.fixed_offset()));
            match p.execute(&c) {
                Ok(Cel::Bool(b)) => Ok(b),
                Ok(other) => Err(format!("not a boolean: {other:?}")),
                Err(e) => Err(e.to_string()),
            }
        }))
        .unwrap_or_else(|_| Err("the condition crashed the interpreter".into()))
    }

    /// A field as a template parameter (times RFC 3339, uuids and dates as strings).
    pub(crate) fn param(v: &Value) -> serde_json::Value {
        match v {
            Value::Null => serde_json::Value::Null,
            Value::Uuid(u) => serde_json::Value::String(u.to_string()),
            Value::Text(s) => serde_json::Value::String(s.clone()),
            Value::Int(i) => serde_json::json!(i),
            Value::Decimal(d) => serde_json::Value::String(d.clone()),
            Value::Bool(b) => serde_json::Value::Bool(*b),
            Value::Time(t) => serde_json::Value::String(t.to_rfc3339()),
            Value::Date(d) => serde_json::Value::String(d.to_string()),
            Value::Json(j) => j.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn principal_actors_are_stable_and_distinct() {
        assert_eq!(principal_actor("reminders"), principal_actor("reminders"));
        assert_ne!(principal_actor("reminders"), principal_actor("planning"));
        assert_ne!(principal_actor("reminders"), kernel_api::SYSTEM_ACTOR);
    }

    #[test]
    fn principal_ids_are_reserved_and_people_ids_are_not() {
        assert!(
            reserved_actor(principal_actor("reminders").0),
            "a principal's id is not reserved"
        );
        assert!(reserved_actor(kernel_api::SYSTEM_ACTOR.0));
        assert!(!reserved_actor(Uuid::new_v4()));
        assert!(!reserved_actor(Uuid::now_v7()));
    }

    #[test]
    fn conditions_are_two_valued_and_fail_closed() {
        let r = Record::from([
            ("status".to_string(), Value::Text("planned".into())),
            (
                "data".to_string(),
                Value::Json(serde_json::json!({ "cancel_requested": true })),
            ),
        ]);
        let ev = serde_json::json!({ "kind": "changed" });
        let now = Utc::now();
        assert_eq!(
            cel::holds("record.status == 'planned'", &r, &ev, now),
            Ok(true)
        );
        assert_eq!(
            cel::holds(
                "has(record.data.cancel_requested) && record.data.cancel_requested == true",
                &r,
                &ev,
                now
            ),
            Ok(true)
        );
        assert!(
            cel::holds("record.status", &r, &ev, now).is_err(),
            "not a boolean"
        );
        assert!(
            cel::holds("record.nope == 1", &r, &ev, now).is_err(),
            "unknown field"
        );
        assert!(
            cel::holds("record.status ==", &r, &ev, now).is_err(),
            "a parser panic is an error"
        );
    }
}
