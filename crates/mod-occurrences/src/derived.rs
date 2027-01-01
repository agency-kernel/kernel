//! Derived status (domain model §8, ADR 008 and 015): an occurrence's state computed by CEL rules over its fields,
//! its participations and the clock, materialised by timers at the instants the blueprint declares, so lists stay
//! indexable. Also the blueprint's alert timers and presence from provider webhooks. Timers run as the system
//! timer principal and webhooks as the system webhook principal; the kernel checks each transition's cause.
//!
//! The timer jobs are durable (docs/automations.md): the kernel plans one per declared instant in the transaction
//! of the write that sets it, and its job runner calls [`OccurrenceTimers`] inside the job's own transaction, so a
//! restart loses none and a completed one never runs twice.
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use cel_interpreter::{Context, Program, Value as Cel};
use chrono::{DateTime, TimeDelta, Utc};
use kernel_api::messaging::{DeliveryIntent, Targets};
use kernel_api::{
    Cause, Clock, ConfigKey, ListQuery, Op, PortError, PortResult, Reason, Record, RecordId,
    Records, RequestCtx, Settings, TimerHandler, TimerJob, Uuid, Value, Write, read, settings,
};
use manifest::{Blueprint, Derived, Listed, Manifest, OnEnter, TimerDecl};

use crate::ENTITY;

pub const PARTICIPATIONS: &str = "participations";
/// H11: the read cap is a declared key.
const PARTICIPATIONS_READ_MAX: ConfigKey = ConfigKey("occurrence.participations_read_max");
/// H11: the read cap of each relation a derived rule reads.
const RELATED_READ_MAX: ConfigKey = ConfigKey("occurrence.related_read_max");
/// When someone answered for the session (its absence commands): its state is then theirs, not the clock's.
const ANSWERED: &str = "justified_at";
/// Effect id (blueprint `on_enter`): create the draft report.
pub const REPORT_DRAFT: &str = "report.draft";
/// The report of the occurrence is out of sight while it is in this state, unless the state opens one.
pub const REPORT_WITHHOLD: &str = "report.withhold";
/// Effect id (blueprint `on_enter`): open the event's empty summary (G46).
pub const SUMMARY_OPEN: &str = "summary.open";
/// The kernel's answer for an entity of a module that is off for the agency.
const MODULE_OFF: &str = "route.not_found";

/// A field value as a template parameter (times RFC 3339, uuids and dates as strings).
fn json_of(v: &Value) -> serde_json::Value {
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

fn time_field(r: &Record, f: &str) -> PortResult<DateTime<Utc>> {
    read::time(r, f)
}

/// Instant of a blueprint timer for one occurrence. The offset key must be a declared int key, read through
/// settings like every other one.
async fn timer_at<S: Settings>(
    m: &'static Manifest,
    s: &S,
    ctx: &RequestCtx,
    t: &TimerDecl,
    r: &Record,
) -> PortResult<DateTime<Utc>> {
    let base = time_field(r, &t.field)?;
    let minutes = match &t.offset_key {
        Some(k) => settings::int(s, ctx, declared(m, k)?).await?,
        None => 0,
    };
    Ok(base + TimeDelta::minutes(minutes))
}

/// An instant a derived status is computed at, or a rule reads: a timestamp field, or a declared instant (its
/// field plus or minus its configured offset, read through settings like every other key).
pub(crate) async fn instant_at<S: Settings>(
    m: &'static Manifest,
    s: &S,
    ctx: &RequestCtx,
    bp: &Blueprint,
    name: &str,
    r: &Record,
) -> PortResult<DateTime<Utc>> {
    match bp.instants.iter().find(|i| i.name == name) {
        Some(i) => {
            let v = settings::int(s, ctx, declared(m, &i.offset_key)?).await?;
            Ok(time_field(r, &i.field)? + TimeDelta::minutes(i.minutes(v)))
        }
        None => time_field(r, name),
    }
}

/// The derived status the record's lifecycle variant runs (chosen by its fields fixed at creation, ADR 018).
fn derived_for<'a>(bp: &'a Blueprint, r: &Record) -> PortResult<Option<&'a Derived>> {
    let t = bp.variant_targets(|f| match r.get(f) {
        Some(Value::Text(s)) => Some(s.as_str()),
        _ => None,
    });
    let chosen = bp.variant_for(&t).map_err(PortError::Internal)?;
    Ok(bp.derived_of(chosen.as_ref()))
}

/// Timers may only read declared keys; the registry is static, so its key names are `'static` too.
fn declared(m: &'static Manifest, key: &str) -> PortResult<ConfigKey> {
    m.key(key)
        .map(|k| ConfigKey(k.key.as_str()))
        .ok_or_else(|| PortError::Invalid(Reason::new("config.undeclared_key").with("key", key)))
}

fn cel_of(v: &Value) -> Cel {
    match v {
        Value::Null => Cel::Null,
        Value::Uuid(u) => Cel::String(Arc::new(u.to_string())),
        Value::Text(s) => Cel::String(Arc::new(s.clone())),
        Value::Int(i) => Cel::Int(*i),
        // Rules compare a decimal as a double (x-decimal-field); its text is canonical, so it parses.
        Value::Decimal(d) => Cel::Float(d.parse().unwrap_or_default()),
        Value::Bool(b) => Cel::Bool(*b),
        Value::Time(t) => Cel::Timestamp(t.fixed_offset()),
        Value::Date(d) => Cel::String(Arc::new(d.to_string())),
        Value::Json(j) => json_cel(j),
    }
}

fn json_cel(j: &serde_json::Value) -> Cel {
    match j {
        serde_json::Value::Null => Cel::Null,
        serde_json::Value::Bool(b) => Cel::Bool(*b),
        serde_json::Value::Number(n) => n
            .as_i64()
            .map(Cel::Int)
            .unwrap_or_else(|| Cel::Float(n.as_f64().unwrap_or(0.0))),
        serde_json::Value::String(s) => Cel::String(Arc::new(s.clone())),
        serde_json::Value::Array(a) => Cel::List(Arc::new(a.iter().map(json_cel).collect())),
        serde_json::Value::Object(o) => {
            let m: HashMap<String, Cel> = o.iter().map(|(k, v)| (k.clone(), json_cel(v))).collect();
            m.into()
        }
    }
}

/// Evaluates one rule. A rule that does not give a boolean is an error, never a silent false.
pub fn eval(src: &str, vars: &[(String, Cel)]) -> PortResult<bool> {
    let p = Program::compile(src).map_err(|e| PortError::Internal(format!("cel {src}: {e}")))?;
    let mut c = Context::default();
    for (k, v) in vars {
        c.add_variable_from_value(k.clone(), v.clone());
    }
    match p.execute(&c) {
        Ok(Cel::Bool(b)) => Ok(b),
        Ok(other) => Err(PortError::Internal(format!(
            "cel {src}: not a boolean: {other:?}"
        ))),
        Err(e) => Err(PortError::Internal(format!("cel {src}: {e}"))),
    }
}

/// Reads and recomputations of one derivation when concurrent writes keep overtaking it.
pub const RECOMPUTE_ATTEMPTS: u32 = 3;

pub struct Derivation<R, S> {
    pub(crate) records: R,
    pub(crate) settings: S,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) manifest: &'static Manifest,
    pub(crate) blueprint: Arc<Blueprint>,
    /// The room link of a session held by video that has none stored (planned in a series, or by a pair), which its
    /// join opens: given by the host whose video provider opens rooms ([`Derivation::with_rooms`]).
    pub(crate) room_of: Option<fn(&RequestCtx, RecordId) -> String>,
}

impl<R: Records, S: Settings> Derivation<R, S> {
    /// The same derivation, with the room link a video provider gives a session planned without one.
    pub fn with_rooms(self, room_of: fn(&RequestCtx, RecordId) -> String) -> Self {
        Self {
            room_of: Some(room_of),
            ..self
        }
    }

    pub fn new(
        records: R,
        settings: S,
        clock: Arc<dyn Clock>,
        manifest: &'static Manifest,
    ) -> PortResult<Self> {
        let blueprint = manifest
            .blueprint(crate::BLUEPRINT)
            .ok_or_else(|| PortError::Internal("pack has no occurrence blueprint".into()))?;
        Ok(Self {
            records,
            settings,
            clock,
            manifest,
            blueprint: Arc::new(blueprint.clone()),
            room_of: None,
        })
    }

    async fn participations(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
    ) -> PortResult<Vec<Record>> {
        let max = settings::int(&self.settings, ctx, PARTICIPATIONS_READ_MAX).await?;
        let q = ListQuery::default()
            .filter("occurrence_id", Op::Eq, Value::Uuid(occurrence.0))
            .limit(u32::try_from(max).unwrap_or(u32::MAX));
        self.records.list(ctx, PARTICIPATIONS, q).await
    }

    /// `related`: the relations `names` of `r` (the blueprint's `relations`), each read under `ctx` and capped by
    /// a declared key; more rows than the cap is an error, never a rule judged on part of them.
    async fn related(
        &self,
        ctx: &RequestCtx,
        r: &Record,
        names: &BTreeSet<String>,
    ) -> PortResult<Cel> {
        let max = settings::int(&self.settings, ctx, RELATED_READ_MAX).await?;
        let max = u32::try_from(max).unwrap_or(u32::MAX);
        let mut out = HashMap::new();
        for name in names {
            let rel = self.blueprint.relations.get(name).ok_or_else(|| {
                PortError::Internal(format!("{}: no relation {name}", self.blueprint.entity))
            })?;
            let target = self.manifest.blueprint(&rel.entity).ok_or_else(|| {
                PortError::Internal(format!("relation {name}: no blueprint {}", rel.entity))
            })?;
            let key = r.get(&rel.on).cloned().unwrap_or(Value::Null);
            let rows = if key == Value::Null {
                vec![]
            } else {
                let q = ListQuery::default()
                    .filter(&rel.to, Op::Eq, key)
                    .limit(max.saturating_add(1));
                match self.records.list(ctx, &target.table, q).await {
                    // The module that provides them is off for the agency: there are none.
                    Err(PortError::Refused(r)) if r.code == MODULE_OFF => vec![],
                    rows => rows?,
                }
            };
            if rows.len() > max as usize {
                return Err(PortError::Internal(format!(
                    "relation {name}: more than {max} records (the declared read cap)"
                )));
            }
            let mut cels: Vec<Cel> = rows
                .iter()
                .map(|x| {
                    let m: HashMap<String, Cel> =
                        x.iter().map(|(k, v)| (k.clone(), cel_of(v))).collect();
                    m.into()
                })
                .collect();
            let v = if rel.many {
                Cel::List(Arc::new(cels))
            } else {
                cels.pop().unwrap_or(Cel::Null)
            };
            out.insert(name.clone(), v);
        }
        Ok(out.into())
    }

    /// Variables the rules `srcs` see: the record's fields, its declared instants, `now`, `participations`
    /// [{role, party, joined, joined_at, attendance}], and `related` (only the relations the rules name are read).
    async fn vars(
        &self,
        ctx: &RequestCtx,
        r: &Record,
        now: DateTime<Utc>,
        srcs: &[&str],
    ) -> PortResult<Vec<(String, Cel)>> {
        let mut v: Vec<(String, Cel)> = r.iter().map(|(k, x)| (k.clone(), cel_of(x))).collect();
        for i in &self.blueprint.instants {
            let at = instant_at(
                self.manifest,
                &self.settings,
                ctx,
                &self.blueprint,
                &i.name,
                r,
            )
            .await?;
            v.push((i.name.clone(), Cel::Timestamp(at.fixed_offset())));
        }
        let names = srcs
            .iter()
            .flat_map(|s| manifest::cel::selected(s, "related"))
            .collect();
        v.push(("related".into(), self.related(ctx, r, &names).await?));
        v.push(("now".into(), Cel::Timestamp(now.fixed_offset())));
        let id = RecordId(read::uuid(r, "id")?);
        let mut parts = vec![];
        for p in self.participations(ctx, id).await? {
            let joined = read::opt_time(&p, "joined_at")?;
            let m: HashMap<String, Cel> = HashMap::from([
                (
                    "role".to_string(),
                    cel_of(p.get("role").unwrap_or(&Value::Null)),
                ),
                (
                    "party".to_string(),
                    cel_of(p.get("party_id").unwrap_or(&Value::Null)),
                ),
                ("joined".to_string(), Cel::Bool(joined.is_some())),
                (
                    "joined_at".to_string(),
                    joined.map_or(Cel::Null, |t| Cel::Timestamp(t.fixed_offset())),
                ),
                (
                    manifest::cel::ATTENDANCE.to_string(),
                    cel_of(p.get(manifest::cel::ATTENDANCE).unwrap_or(&Value::Null)),
                ),
            ]);
            parts.push(m.into());
        }
        v.push((PARTICIPATIONS.into(), Cel::List(Arc::new(parts))));
        Ok(v)
    }

    /// Recomputes one occurrence's status. Returns the new state when it changed. A write that came in between the
    /// read and the status write (`record.stale`, `write.contended`) makes the runner read and recompute, up to
    /// `RECOMPUTE_ATTEMPTS` times (review F2): a timer is never dropped for a concurrent edit, whichever runner
    /// (in-process or the durable job table) calls this.
    pub async fn derive(&self, ctx: &RequestCtx, id: RecordId) -> PortResult<Option<String>> {
        let mut attempt = 1;
        let mut changed = None;
        loop {
            let done = match self.derive_once(ctx, id).await {
                Ok(to) => {
                    changed = to.or(changed);
                    self.marks(ctx, id).await
                }
                Err(e) => Err(e),
            };
            match done {
                Err(e) if e.is_recomputable() && attempt < RECOMPUTE_ATTEMPTS => attempt += 1,
                Err(e) => return Err(e),
                Ok(()) => return Ok(changed),
            }
        }
    }

    /// Writes the marks alone, as often as [`Self::derive`] tries: what they read changed, the outcome is not asked again.
    async fn remark(&self, ctx: &RequestCtx, id: RecordId) -> PortResult<()> {
        let mut attempt = 1;
        loop {
            match self.marks(ctx, id).await {
                Err(e) if e.is_recomputable() && attempt < RECOMPUTE_ATTEMPTS => attempt += 1,
                done => return done,
            }
        }
    }

    /// Writes the fields the blueprint's `marks` give, those that changed.
    async fn marks(&self, ctx: &RequestCtx, id: RecordId) -> PortResult<()> {
        let marks = &self.blueprint.marks;
        if marks.is_empty() {
            return Ok(());
        }
        let r = self.records.get(ctx, ENTITY, id).await?;
        let srcs: Vec<&str> = marks
            .iter()
            .flat_map(|k| k.rules.iter().flat_map(|x| x.expressions()))
            .collect();
        let vars = self
            .vars(ctx, &r, self.clock.now(ctx.tenant), &srcs)
            .await?;
        let mut set = Record::new();
        for k in marks {
            let mut value = Value::Null;
            let wanted = self.wants(ctx, k.listed.as_ref()).await?;
            for rule in k.rules.iter().filter(|_| wanted) {
                let this = Value::Text(rule.value.clone());
                let kept = rule
                    .stays
                    .as_ref()
                    .filter(|_| r.get(&k.field) == Some(&this));
                let holds = eval(&rule.when, &vars)?;
                if holds || kept.map_or(Ok(false), |x| eval(x, &vars))? {
                    value = this;
                    break;
                }
            }
            if r.get(&k.field).unwrap_or(&Value::Null) != &value {
                set.insert(k.field.clone(), value);
            }
        }
        if set.is_empty() {
            return Ok(());
        }
        let version = Value::Int(read::int(&r, manifest::VERSION)?);
        set.insert(manifest::VERSION.to_string(), version);
        self.records.update(ctx, ENTITY, id, set).await?;
        Ok(())
    }

    async fn derive_once(&self, ctx: &RequestCtx, id: RecordId) -> PortResult<Option<String>> {
        let Some(lc) = &self.blueprint.lifecycle else {
            return Ok(None);
        };
        let r = self.records.get(ctx, ENTITY, id).await?;
        let Some(d) = derived_for(&self.blueprint, &r)? else {
            return Ok(None);
        };
        let status = read::text(&r, &lc.field)?;
        if !d.applies_in.contains(&status) {
            // Settled by an answer (a command), not by the clock: entering the state has its effects all the same.
            // Each opens its record once, so a second answer adds nothing.
            if r.get(ANSWERED).is_some_and(|v| *v != Value::Null) {
                self.entered(ctx, &r, d, &status).await?;
            }
            return Ok(None);
        }
        let now = self.clock.now(ctx.tenant);
        let srcs: Vec<&str> = d.rules.iter().map(|x| x.when.as_str()).collect();
        let vars = self.vars(ctx, &r, now, &srcs).await?;
        let mut target = None;
        for rule in &d.rules {
            if eval(&rule.when, &vars)? {
                target = Some(rule.state.clone());
                break;
            }
        }
        let Some(target) = target.filter(|t| *t != status) else {
            // Still open: make sure a later recomputation exists at the instants as configured now (an offset
            // raised since scheduling would otherwise leave the record with no job, review F1).
            self.follow_up(ctx, &r, d, now).await?;
            return Ok(None);
        };
        // Computed from `r`: a write that came in since makes this one stale, and `derive` reads and recomputes.
        let set = Record::from([
            (lc.field.clone(), Value::Text(target.clone())),
            (
                manifest::VERSION.to_string(),
                Value::Int(read::int(&r, manifest::VERSION)?),
            ),
        ]);
        let r = self.records.update(ctx, ENTITY, id, set).await?;
        self.entered(ctx, &r, d, &target).await?;
        if d.applies_in.contains(&target) {
            self.follow_up(ctx, &r, d, now).await?;
        }
        Ok(Some(target))
    }

    /// The declared effects of being in `state` (blueprint `on_enter`).
    async fn entered(
        &self,
        ctx: &RequestCtx,
        r: &Record,
        d: &Derived,
        state: &String,
    ) -> PortResult<()> {
        let (mut opens, mut withholds) = (false, false);
        for e in d.on_enter.iter().filter(|e| e.states.contains(state)) {
            if !self.asked(ctx, e, state).await? {
                continue;
            }
            match e.effect.as_str() {
                REPORT_DRAFT => {
                    opens = true;
                    crate::reports::draft(&self.records, ctx, r).await?;
                    // What its people write in it opens after it, by the module of those records.
                    if e.opens.is_some() {
                        self.plan_open(ctx, r, e).await?;
                    }
                }
                REPORT_WITHHOLD => withholds = true,
                SUMMARY_OPEN => {
                    crate::summaries::open(&self.records, ctx, r).await?;
                }
                OnEnter::OPEN => self.plan_open(ctx, r, e).await?,
                other => return Err(PortError::Internal(format!("unknown effect {other}"))),
            }
        }
        let withheld = withholds && !opens;
        crate::reports::mark(&self.records, ctx, r, self.clock.now(ctx.tenant), withheld).await?;
        Ok(())
    }

    /// Plans the job that opens what `e` names for the session `r`. In a unit of work of its own: whatever refuses the
    /// record, the new state stands. A right an agency's own policies do not give shows on the job, with its reason.
    async fn plan_open(&self, ctx: &RequestCtx, r: &Record, e: &OnEnter) -> PortResult<()> {
        let job = TimerJob {
            tenant: ctx.tenant,
            at: self.clock.now(ctx.tenant),
            kind: self
                .blueprint
                .open_job(e.opens.as_deref().unwrap_or_default()),
            record: RecordId(read::uuid(r, "id")?),
        };
        self.records.batch(ctx, vec![Write::Timer(job)]).await?;
        Ok(())
    }

    /// The job of [`OnEnter::OPEN`]: the session as it is now still asks for a record of `entity`, or nothing is opened.
    async fn open_due(&self, ctx: &RequestCtx, id: RecordId, entity: &str) -> PortResult<()> {
        let r = match self.records.get(ctx, ENTITY, id).await {
            Ok(r) => r,
            Err(PortError::NotFound) => return Ok(()),
            Err(e) => return Err(e),
        };
        let (Some(lc), Some(d)) = (&self.blueprint.lifecycle, derived_for(&self.blueprint, &r)?)
        else {
            return Ok(());
        };
        let state = read::text(&r, &lc.field)?;
        for e in d.on_enter.iter().filter(|e| e.states.contains(&state)) {
            if e.opens.as_deref() == Some(entity) && self.asked(ctx, e, &state).await? {
                self.open_record(ctx, &r, e).await?;
            }
        }
        Ok(())
    }

    /// Opens the record `e.opens` names for the session `r`, once: it is looked for first. An agency whose module of
    /// that entity is off has none.
    async fn open_record(&self, ctx: &RequestCtx, r: &Record, e: &OnEnter) -> PortResult<()> {
        let (to, by) = e
            .opens
            .as_deref()
            .and_then(|o| manifest::opened_by(self.manifest, &self.blueprint, o))
            .ok_or_else(|| PortError::Internal(format!("{}: no such entity", e.effect)))?;
        let session = Value::Uuid(read::uuid(r, "id")?);
        let q = ListQuery::default()
            .filter(by, Op::Eq, session.clone())
            .limit(1);
        match self.records.list(ctx, &to.table, q).await {
            Ok(rows) if rows.is_empty() => {}
            Ok(_) => return Ok(()),
            Err(PortError::Refused(x)) if x.code == MODULE_OFF => return Ok(()),
            Err(x) => return Err(x),
        }
        let new = Record::from([(by.to_string(), session)]);
        self.records.create(ctx, &to.table, new).await.map(|_| ())
    }

    /// Do the agency's settings ask for this effect in `state` (`states_key`, `listed`, `setting`)?
    async fn asked(&self, ctx: &RequestCtx, e: &OnEnter, state: &str) -> PortResult<bool> {
        let by_state = e.states_key.iter().map(|k| (k.as_str(), state));
        let by_kind = e.listed.iter().map(|l| (l.key.as_str(), l.value.as_str()));
        for (key, value) in by_state.chain(by_kind) {
            if !self.lists(ctx, key, value).await? {
                return Ok(false);
            }
        }
        if let Some(s) = &e.setting {
            let key = declared(self.manifest, &s.key)?;
            return Ok(settings::text(&self.settings, ctx, key).await? == s.value);
        }
        Ok(true)
    }

    /// Does the agency's `text_list` key list `value`?
    async fn lists(&self, ctx: &RequestCtx, key: &str, value: &str) -> PortResult<bool> {
        let v = self
            .settings
            .setting(ctx, declared(self.manifest, key)?)
            .await?;
        Ok(v.as_array().is_some_and(|a| a.iter().any(|x| x == value)))
    }

    /// Does the agency want what `listed` stands for? Always, where nothing is named.
    async fn wants(&self, ctx: &RequestCtx, listed: Option<&Listed>) -> PortResult<bool> {
        match listed {
            Some(l) => self.lists(ctx, &l.key, &l.value).await,
            None => Ok(true),
        }
    }

    /// Schedules the next derivation of an open record: the earliest of its derivation instants after `now`,
    /// each computed with the offsets as configured now. Instants are recomputed at every run, so a changed
    /// offset is followed at the next run (a lowered one makes that run late, never missing). A duplicate of an
    /// already planned job is harmless: a derivation with nothing to change writes nothing.
    async fn follow_up(
        &self,
        ctx: &RequestCtx,
        r: &Record,
        d: &Derived,
        now: DateTime<Utc>,
    ) -> PortResult<()> {
        let mut next: Option<DateTime<Utc>> = None;
        for f in &d.at {
            let at = instant_at(self.manifest, &self.settings, ctx, &self.blueprint, f, r).await?;
            if at > now && next.is_none_or(|n| at < n) {
                next = Some(at);
            }
        }
        // Planned as a write of this unit of work: inside a durable timer job it commits with the job.
        if let Some(at) = next {
            let job = TimerJob {
                tenant: ctx.tenant,
                at,
                kind: self.blueprint.derive_job(),
                record: RecordId(read::uuid(r, "id")?),
            };
            self.records.batch(ctx, vec![Write::Timer(job)]).await?;
        }
        Ok(())
    }

    /// Runs one due timer job as the tenant's system timer principal.
    pub async fn run(&self, job: &TimerJob) -> PortResult<()> {
        let ctx = RequestCtx::system(job.tenant, Cause::Timer);
        if job.kind == self.blueprint.derive_job() {
            return self.derive(&ctx, job.record).await.map(|_| ());
        }
        if job.kind == self.blueprint.marks_job() {
            return self.remark(&ctx, job.record).await;
        }
        if let Some(entity) = job.kind.strip_prefix(&self.blueprint.open_job("")) {
            return self.open_due(&ctx, job.record, entity).await;
        }
        let Some(t) = self
            .blueprint
            .timers
            .iter()
            .find(|t| self.blueprint.timer_job(&t.id) == job.kind)
        else {
            // A timer the pack no longer declares: nothing to do (its job completes).
            return Ok(());
        };
        let r = match self.records.get(&ctx, ENTITY, job.record).await {
            Ok(r) => r,
            Err(PortError::NotFound) => return Ok(()),
            Err(e) => return Err(e),
        };
        // A job planned for an older start (the occurrence moved) is stale.
        if timer_at(self.manifest, &self.settings, &ctx, t, &r).await? != job.at {
            return Ok(());
        }
        if !self.wants(&ctx, t.listed.as_ref()).await? {
            return Ok(());
        }
        let mut vars = self
            .vars(&ctx, &r, self.clock.now(job.tenant), &[t.when.as_str()])
            .await?;
        vars.push(("deadline".into(), Cel::Timestamp(job.at.fixed_offset())));
        if !eval(&t.when, &vars)? {
            return Ok(());
        }
        // Each recipient is one outbox row keyed by (step, recipient, channel, occurrence, instant): replaying the
        // job (a retry, a second scheduler) writes nothing new and sends nothing new (GM2).
        let mut writes = vec![];
        for n in &t.notify {
            // A timer's step names one Party (the loader refuses `recipients` here).
            let Some(field) = &n.to else { continue };
            let Some(to) = read::opt_uuid(&r, field)? else {
                continue;
            };
            let mut params = serde_json::Map::new();
            for (var, field) in &n.payload {
                params.insert(var.clone(), json_of(r.get(field).unwrap_or(&Value::Null)));
            }
            writes.push(Write::Deliver(Box::new(DeliveryIntent {
                flow: self.blueprint.entity.clone(),
                step: format!("{}.{}", t.id, n.id),
                recipient: to,
                record: job.record,
                occurrence: job.at.timestamp().to_string(),
                params: serde_json::Value::Object(params),
                targets: Targets::default(),
            })));
        }
        if !writes.is_empty() {
            self.records.batch(&ctx, writes).await?;
        }
        Ok(())
    }

    /// A participant joined (provider webhook, normalised). The role comes from the blueprint's `participants`.
    /// The first join counts; later ones keep it. A concurrent write to the participation is read again
    /// (`RECOMPUTE_ATTEMPTS`), like `derive`. `children`: those the person has legal authority for, as the edge reads
    /// them from the kernel, whose place let them in.
    pub async fn joined(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        party: Uuid,
        children: &BTreeSet<Uuid>,
        at: DateTime<Utc>,
    ) -> PortResult<()> {
        let mut attempt = 1;
        loop {
            match self.joined_once(ctx, occurrence, party, children, at).await {
                Err(e) if e.is_recomputable() && attempt < RECOMPUTE_ATTEMPTS => attempt += 1,
                other => return other,
            }
        }
    }

    async fn joined_once(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        party: Uuid,
        children: &BTreeSet<Uuid>,
        at: DateTime<Utc>,
    ) -> PortResult<()> {
        let o = self.records.get(ctx, ENTITY, occurrence).await?;
        let role = self
            .blueprint
            .participants
            .iter()
            .find(|(_, fields)| fields.iter().any(|f| o.get(f) == Some(&Value::Uuid(party))))
            .map(|(role, _)| role.clone());
        let q = ListQuery::default()
            .filter("occurrence_id", Op::Eq, Value::Uuid(occurrence.0))
            .filter("party_id", Op::Eq, Value::Uuid(party))
            .limit(1);
        let mut row = self.records.list(ctx, PARTICIPATIONS, q).await?.pop();
        // Someone the session does not name takes part by a participation: an organiser, or whoever a place lets into
        // the call ([`Self::place`]), theirs or a child's.
        if role.is_none() {
            if let Some(p) = &row
                && crate::participants::removed(p)?
            {
                row = None;
            }
            if row.is_none() && self.by_place(&o) {
                let theirs: Vec<Uuid> = children.iter().copied().collect();
                row = self.place(ctx, occurrence, &theirs).await?;
            }
            if row.is_none() {
                return Err(PortError::refused("presence.not_a_participant"));
            }
        }
        match &row {
            // Someone back after they left is in the call again: no time they left until they leave again (review
            // rev7 #487), so nothing reads them as gone. The video server's times are whole seconds: a join in the same
            // second as the leave (a page reloaded) is a return too (rev7 #495). A join older than the leave changes
            // nothing.
            Some(p) if read::opt_time(p, "joined_at")?.is_some() => {
                match read::opt_time(p, "left_at")? {
                    Some(left) if at >= left => {
                        let set = Record::from([
                            ("left_at".to_string(), Value::Null),
                            (
                                manifest::VERSION.to_string(),
                                Value::Int(read::int(p, manifest::VERSION)?),
                            ),
                        ]);
                        self.records
                            .update(ctx, PARTICIPATIONS, RecordId(read::uuid(p, "id")?), set)
                            .await
                            .map(|_| ())
                    }
                    _ => Ok(()),
                }
            }
            Some(p) => {
                let set = Record::from([
                    ("joined_at".to_string(), Value::Time(at)),
                    (
                        manifest::VERSION.to_string(),
                        Value::Int(read::int(p, manifest::VERSION)?),
                    ),
                ]);
                self.records
                    .update(ctx, PARTICIPATIONS, RecordId(read::uuid(p, "id")?), set)
                    .await
                    .map(|_| ())
            }
            // Someone who is in the call took part, whatever modes their record names: this says what happened, and puts
            // nobody on the session (`crate::open::in_mode` was asked when they, or the child whose place it is, were).
            None => {
                let role = role.unwrap_or_default();
                let r = Record::from([
                    ("occurrence_id".to_string(), Value::Uuid(occurrence.0)),
                    (
                        "site_id".to_string(),
                        Value::Uuid(read::uuid(&o, "site_id")?),
                    ),
                    ("party_id".to_string(), Value::Uuid(party)),
                    ("role".to_string(), Value::Text(role)),
                    ("joined_at".to_string(), Value::Time(at)),
                    // The session's provider (the participation's access attribute, a1-4).
                    (
                        "provider_id".to_string(),
                        Value::Uuid(read::uuid(&o, "provider_id")?),
                    ),
                ]);
                self.records
                    .create(ctx, PARTICIPATIONS, r)
                    .await
                    .map(|_| ())
            }
        }
    }
}

impl<R: Records, S: Settings> Derivation<R, S> {
    /// A participant left the call (provider webhook, normalised): their participation keeps when they last left
    /// (`left_at`), never before they joined. Someone with no participation, or one who never joined, leaves nothing.
    /// A concurrent write is read again (`RECOMPUTE_ATTEMPTS`), like [`Self::joined`].
    pub async fn left(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        party: Uuid,
        at: DateTime<Utc>,
    ) -> PortResult<()> {
        let mut attempt = 1;
        loop {
            match self.left_once(ctx, occurrence, party, at).await {
                Err(e) if e.is_recomputable() && attempt < RECOMPUTE_ATTEMPTS => attempt += 1,
                other => return other,
            }
        }
    }

    async fn left_once(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        party: Uuid,
        at: DateTime<Utc>,
    ) -> PortResult<()> {
        let q = ListQuery::default()
            .filter("occurrence_id", Op::Eq, Value::Uuid(occurrence.0))
            .filter("party_id", Op::Eq, Value::Uuid(party))
            .limit(1);
        let Some(p) = self.records.list(ctx, PARTICIPATIONS, q).await?.pop() else {
            return Ok(());
        };
        let Some(joined) = read::opt_time(&p, "joined_at")? else {
            return Ok(());
        };
        let last = read::opt_time(&p, "left_at")?;
        if at < joined || last.is_some_and(|l| l >= at) {
            return Ok(());
        }
        let set = Record::from([
            ("left_at".to_string(), Value::Time(at)),
            (
                manifest::VERSION.to_string(),
                Value::Int(read::int(&p, manifest::VERSION)?),
            ),
        ]);
        self.records
            .update(ctx, PARTICIPATIONS, RecordId(read::uuid(&p, "id")?), set)
            .await
            .map(|_| ())
    }
}

/// How long after the video server closed a session's call, once it started, the session settles.
const SETTLE_AFTER: ConfigKey = ConfigKey("video.settle_after_minutes");
/// The field a session's early settle is kept in (k-video-webhooks): read by the blueprint's rules.
const SETTLES_AT: &str = "call_settles_at";

impl<R: Records, S: Settings> Derivation<R, S> {
    /// The video server closed the call of `occurrence` at `at` (its signed "room finished"). Once the session started,
    /// it settles `video.settle_after_minutes` later, by who joined until then: the time is kept on the session and a
    /// derivation is planned for it. A close before its start (an empty room put away), or a later close of a call
    /// already settling, changes nothing. Read and written as `ctx`, the video server's webhook principal: its unit of
    /// work admits no other.
    pub async fn call_finished(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        at: DateTime<Utc>,
    ) -> PortResult<()> {
        let o = self.records.get(ctx, ENTITY, occurrence).await?;
        if at < read::time(&o, "starts_at")? {
            return Ok(());
        }
        let after = settings::int(&self.settings, ctx, SETTLE_AFTER).await?;
        let settles = at + TimeDelta::minutes(after);
        if read::opt_time(&o, SETTLES_AT)?.is_some_and(|t| t <= settles) {
            return Ok(());
        }
        self.set_settles(ctx, &o, Value::Time(settles)).await?;
        let job = TimerJob {
            tenant: ctx.tenant,
            at: settles,
            kind: self.blueprint.derive_job(),
            record: occurrence,
        };
        self.records
            .batch(ctx, vec![Write::Timer(job)])
            .await
            .map(|_| ())
    }

    /// The video server started the call of `occurrence` again at `at` (its signed "room started"): a settle planned
    /// from an earlier close is dropped, and the session settles at its end again. A start older than that close (a late
    /// delivery) changes nothing.
    pub async fn call_started(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        at: DateTime<Utc>,
    ) -> PortResult<()> {
        let o = self.records.get(ctx, ENTITY, occurrence).await?;
        let Some(settles) = read::opt_time(&o, SETTLES_AT)? else {
            return Ok(());
        };
        let after = settings::int(&self.settings, ctx, SETTLE_AFTER).await?;
        if at < settles - TimeDelta::minutes(after) {
            return Ok(());
        }
        self.set_settles(ctx, &o, Value::Null).await
    }

    async fn set_settles(&self, ctx: &RequestCtx, o: &Record, to: Value) -> PortResult<()> {
        let set = Record::from([
            (SETTLES_AT.to_string(), to),
            (
                manifest::VERSION.to_string(),
                Value::Int(read::int(o, manifest::VERSION)?),
            ),
        ]);
        let id = RecordId(read::uuid(o, "id")?);
        self.records.update(ctx, ENTITY, id, set).await.map(|_| ())
    }
}

/// The module's runner of its durable timer jobs: a [`Derivation`] over the job's unit of work, so the status
/// change, the draft report and the alert messages of one job commit with its completion. It reads settings through that
/// unit too and keeps no kernel: the job has the only connection it may use.
pub struct OccurrenceTimers {
    clock: Arc<dyn Clock>,
    manifest: &'static Manifest,
    /// The derive job kind, and the prefix of the timer job kinds (a timer the pack dropped is still taken, and
    /// completes doing nothing).
    derive: String,
    /// The kind of the jobs that write the marks alone.
    marks: String,
    timer_prefix: String,
    /// The prefix of the jobs that open a record a state asks for.
    open_prefix: String,
}

impl OccurrenceTimers {
    pub fn new(clock: Arc<dyn Clock>, manifest: &'static Manifest) -> PortResult<Self> {
        let bp = manifest
            .blueprint(crate::BLUEPRINT)
            .ok_or_else(|| PortError::Internal("pack has no occurrence blueprint".into()))?;
        Ok(Self {
            clock,
            manifest,
            derive: bp.derive_job(),
            marks: bp.marks_job(),
            timer_prefix: bp.timer_job(""),
            open_prefix: bp.open_job(""),
        })
    }
}

impl TimerHandler for OccurrenceTimers {
    fn handles(&self, kind: &str) -> bool {
        let prefixes = [&self.timer_prefix, &self.open_prefix];
        let own = kind == self.derive
            || kind == self.marks
            || prefixes.iter().any(|p| kind.starts_with(p.as_str()));
        // Another module may open its own records for a session, and declares that job.
        let theirs = self.manifest.module_of_job(kind);
        own && theirs.is_none_or(|m| m.id == crate::MODULE)
    }

    async fn run<U: Records + Settings>(
        &self,
        unit: &U,
        ctx: &RequestCtx,
        job: &TimerJob,
    ) -> PortResult<()> {
        // The kernel opens the job as the tenant's timer principal; anything else is a wiring error.
        if *ctx != RequestCtx::system(job.tenant, Cause::Timer) {
            return Err(PortError::Internal(
                "timer job outside the timer principal".into(),
            ));
        }
        Derivation::new(unit, unit, self.clock.clone(), self.manifest)?
            .run(job)
            .await
    }
}
