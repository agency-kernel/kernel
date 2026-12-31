//! Onboarding module (ADR 032): a person's journey, declared per audience in the pack (`onboarding.yaml`), each
//! step's state and the dossier status, derived on read from the dates on the person's record. It names nothing of
//! the pack: subjects, fields, steps and statuses are all there.
//!
//! Every read is the caller's own: the person record is read through the caller's view, so a person the caller may
//! not see answers `record.not_found`, like an unknown id. Nothing is stored: a step is done when its date is set, so
//! no flag can disagree with a date, and the status follows the journey's ordered rules (the order is the
//! precedence, the statuses are disjoint by construction).
use std::collections::HashMap;
use std::sync::Arc;

use cel_interpreter::{Context, Program, Value as Cel};
use kernel_api::{
    ConfigKey, ListFilter, ListQuery, NaiveDate, PortError, PortResult, Reason, Record, RecordId,
    Records, RequestCtx, Settings, Uuid, Value,
};
use manifest::{JourneyDecl, Manifest, StepBy, StepKind, TrainingPeople};

pub mod hand_in;
pub mod sign;

/// This module's id in the pack's module manifests: its routes are gated with it.
pub const MODULE: &str = "onboarding";

/// The agency's steps that wait for the training (ADR 044), as `journey/step`.
pub const STEPS: ConfigKey = ConfigKey("training.steps");

/// Most people one request may do a step for ([`Onboarding::step_many`]; declared, bounded, a tenant only lowers it).
pub const MAX_PEOPLE: ConfigKey = ConfigKey("onboarding.step_max_people");
/// No certificate on the record, or none the caller may see.
pub const NO_CERTIFICATE: &str = "training.no_certificate";
/// The training is recorded already: its day stays.
pub const TRAINED: &str = "training.done_already";
/// The pack does not train this person.
pub const NOT_TRAINED_HERE: &str = "training.not_for_them";

/// A person no journey is declared for (their record matches no journey's `when`).
pub const NO_JOURNEY: &str = "onboarding.no_journey";
/// A step id the person's journey does not declare (422).
pub const UNKNOWN_STEP: &str = "onboarding.unknown_step";
/// A step whose kind is not done through this route yet (a meeting books a session, a form or wishes write fields).
pub const STEP_KIND: &str = "onboarding.step_kind_not_here";
/// A step already done: its date stays as recorded.
pub const STEP_DONE: &str = "onboarding.step_done";
/// A step a step it comes after is not done for.
pub const STEP_LOCKED: &str = "onboarding.step_locked";
/// A step only the person does (an acceptance), asked by anyone else, an actor on their behalf included.
pub const SUBJECT_ONLY: &str = "onboarding.subject_only";
/// A step only the staff do (a review), asked by the person.
pub const STAFF_ONLY: &str = "onboarding.staff_only";

/// Where one step stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Its date is set.
    Completed,
    /// Not done, and a step it comes after is not done either.
    Locked,
    /// Not done, and every step it comes after is.
    Available,
}

impl Phase {
    pub fn as_str(self) -> &'static str {
        match self {
            Phase::Completed => "completed",
            Phase::Locked => "locked",
            Phase::Available => "available",
        }
    }
}

/// One step of a person's journey as it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepState {
    pub id: String,
    pub phase: Phase,
    /// The day it was done.
    pub done_on: Option<NaiveDate>,
    pub by: Vec<StepBy>,
    pub kind: StepKind,
    /// It waits for the person to complete the training (ADR 044): locked until then.
    pub needs_training: bool,
}

/// A person's dossier: their journey, its status and its steps in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dossier {
    pub journey: String,
    pub status: String,
    pub steps: Vec<StepState>,
}

pub struct Onboarding<R: Records, S: Settings> {
    records: R,
    settings: S,
    man: &'static Manifest,
    /// The steps that wait for the training, as `journey/step` ([`STEPS`]).
    waits: Vec<String>,
}

impl<R: Records, S: Settings> Onboarding<R, S> {
    /// `waits`: the agency's value of [`STEPS`].
    pub fn new(records: R, settings: S, man: &'static Manifest, waits: Vec<String>) -> Self {
        Self {
            records,
            settings,
            man,
            waits,
        }
    }

    /// The dossier of `person` (the subject record's id): the first journey whose `when` holds for the record read
    /// in the caller's view. A record the caller cannot see is `record.not_found`; a visible one no journey is for
    /// is `onboarding.no_journey`.
    pub async fn dossier(&self, ctx: &RequestCtx, person: Uuid) -> PortResult<Dossier> {
        self.of(&self.read(ctx, person).await?).map(|(_, _, d)| d)
    }

    /// The caller's own dossier (k-landing-by-state): the journey's subject record whose actor field names the caller,
    /// read in their own view like [`Self::dossier`]. `None` when they have no such record they may see, or one no
    /// journey is for: a person with nothing to onboard. Two records naming the caller name nobody: `None` too.
    pub async fn own(&self, ctx: &RequestCtx) -> PortResult<Option<Dossier>> {
        let mut read: HashMap<&str, Option<Record>> = HashMap::new();
        for j in &self.man.onboarding.journeys {
            if read.contains_key(j.subject.as_str()) {
                continue;
            }
            let q = ListQuery::default()
                .typed(ListFilter::Eq(j.actor.clone(), Value::Uuid(ctx.actor.0)))
                .limit(2);
            let mut rows = self.records.list(ctx, &self.blueprint(j)?.table, q).await?;
            read.insert(
                j.subject.as_str(),
                (rows.len() == 1).then(|| rows.remove(0)),
            );
        }
        match self.of(&read) {
            Ok((_, _, d)) => Ok(Some(d)),
            Err(PortError::NotFound) => Ok(None),
            Err(PortError::Refused(r)) if r.code == NO_JOURNEY => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Records step `step` of `person`'s journey done on `on`, as the caller (ADR 032 part 2), and returns the new
    /// dossier. Only the steps that write nothing but their date (an acceptance, a review) are done here. The step
    /// must be open (every step it comes after done, itself not done), and the caller must be whom it is for: an
    /// acceptance is the person's own (not an actor on their behalf), a review the staff's (never of oneself, nor of
    /// whom the caller acts for). The date is written by the subject's module-only step command, run as the caller,
    /// so the kernel's access (the staff's edit, the person's self-edit grant for their own acceptance) and the
    /// record rules decide the rest; no generic edge runs that command or takes a step date.
    pub async fn step(
        &self,
        ctx: &RequestCtx,
        person: Uuid,
        step: &str,
        on: NaiveDate,
    ) -> PortResult<Dossier> {
        let read = self.read(ctx, person).await?;
        let (j, raw, d) = self.of(&read)?;
        let unknown = || PortError::Invalid(Reason::new(UNKNOWN_STEP).with("step", step));
        let decl = j.steps.iter().find(|s| s.id == step).ok_or_else(unknown)?;
        let state = d.steps.iter().find(|s| s.id == step).ok_or_else(unknown)?;
        if !matches!(decl.kind, StepKind::Accept | StepKind::Review) {
            return Err(PortError::refused(STEP_KIND));
        }
        match state.phase {
            Phase::Completed => return Err(PortError::refused(STEP_DONE)),
            Phase::Locked => return Err(PortError::refused(STEP_LOCKED)),
            Phase::Available => {}
        }
        let own = is_own(ctx, j, raw);
        if is_theirs(ctx, j, raw) && !decl.by.contains(&StepBy::Subject) {
            return Err(PortError::refused(STAFF_ONLY));
        }
        if !own && !decl.by.contains(&StepBy::Staff) {
            return Err(PortError::refused(SUBJECT_ONLY));
        }
        // The hand-in (the person's acceptance) and the approval (a review) check the rows across records the pack
        // declares (#120), read as the flow principal once the caller may take the step: rows may have changed
        // between the two.
        hand_in::check(&self.records, &self.settings, self.man, ctx, j, raw, on).await?;
        let mut fields = Record::new();
        fields.insert(decl.done.clone(), Value::Date(on));
        if let Some(v) = raw.get("version") {
            fields.insert("version".into(), v.clone());
        }
        // The subject's module-only command that writes the date (one, checked at load), as the caller: the kernel
        // judges it (`edit`, or the person's own self-edit grant for their acceptance, ADR 032).
        let b = self.blueprint(j)?;
        let cmd = manifest::onboarding::step_command(b, &decl.done).map_err(|e| internal(&e))?;
        self.records
            .command(ctx, &b.table, RecordId(person), cmd, Record::new(), fields)
            .await?;
        self.dossier(ctx, person).await
    }

    /// Step `step` done on `on` for each of `people`, each on its own and judged as the single step ([`Self::step`]:
    /// the same refusals, an already done step and one's own review, or that of whom the caller acts for, among
    /// them), in the order sent; one refused keeps none of the others back. Refused as a whole with none or more than
    /// `max` (`bulk.item_count`); an outage ends the request, and sending it again does only what is still open.
    pub async fn step_many(
        &self,
        ctx: &RequestCtx,
        people: &[Uuid],
        step: &str,
        on: NaiveDate,
        max: i64,
    ) -> PortResult<Vec<(Uuid, PortResult<Dossier>)>> {
        if people.is_empty() || i64::try_from(people.len()).unwrap_or(i64::MAX) > max {
            return Err(PortError::Invalid(
                Reason::new("bulk.item_count").with("max", max),
            ));
        }
        let mut out = Vec::with_capacity(people.len());
        for p in people {
            match self.step(ctx, *p, step, on).await {
                Err(e @ (PortError::Internal(_) | PortError::Unavailable(_))) => return Err(e),
                done => out.push((*p, done)),
            }
        }
        Ok(out)
    }

    /// Records on `on` that `person` completed the training elsewhere, as the caller (ADR 044): staff who may edit the
    /// record and see the certificate on it, never the person, not even acting for a colleague. Done once, by hand or by the platform's message.
    pub async fn trained(
        &self,
        ctx: &RequestCtx,
        person: Uuid,
        on: NaiveDate,
    ) -> PortResult<Dossier> {
        let people = &self.man.training;
        let read = self.read(ctx, person).await?;
        let (j, raw, _) = self.of(&read)?;
        if is_theirs(ctx, j, raw) {
            return Err(PortError::refused(STAFF_ONLY));
        }
        if !is_trained_here(people, j, raw) {
            return Err(PortError::refused(NOT_TRAINED_HERE));
        }
        let has = |f: &str| !matches!(raw.get(f), None | Some(Value::Null));
        if has(&people.done) {
            return Err(PortError::refused(TRAINED));
        }
        if !has(&people.certificate) {
            return Err(PortError::refused(NO_CERTIFICATE));
        }
        let mut fields = Record::from([(people.done.clone(), Value::Date(on))]);
        if let Some(v) = raw.get("version") {
            fields.insert("version".into(), v.clone());
        }
        let (table, id) = (&people.table, RecordId(person));
        self.records
            .command(ctx, table, id, &people.done_command, Record::new(), fields)
            .await?;
        self.dossier(ctx, person).await
    }

    /// The person's journey, their record as read, and the dossier with the steps that wait for the training locked.
    fn of<'r>(
        &self,
        read: &'r HashMap<&str, Option<Record>>,
    ) -> PortResult<(&'static JourneyDecl, &'r Record, Dossier)> {
        let (j, raw) = pick(self.man, read)?;
        let rec = unset_unseen(self.blueprint(j)?, raw.clone());
        let mut d = derive(j, &rec)?;
        wait_for_training(&self.man.training, &self.waits, j, &rec, &mut d);
        Ok((j, raw, d))
    }

    fn blueprint(&self, j: &JourneyDecl) -> PortResult<&'static manifest::Blueprint> {
        self.man
            .blueprint(&j.subject)
            .ok_or_else(|| internal(&format!("{} is not an entity", j.subject)))
    }

    /// Each journey's subject record of `person` as the caller sees it (`None`: not seen).
    async fn read(
        &self,
        ctx: &RequestCtx,
        person: Uuid,
    ) -> PortResult<HashMap<&'static str, Option<Record>>> {
        let mut read: HashMap<&str, Option<Record>> = HashMap::new();
        for j in &self.man.onboarding.journeys {
            if read.contains_key(j.subject.as_str()) {
                continue;
            }
            let b = self
                .man
                .blueprint(&j.subject)
                .ok_or_else(|| internal(&format!("{} is not an entity", j.subject)))?;
            let r = match self.records.get(ctx, &b.table, RecordId(person)).await {
                Ok(r) => Some(r),
                Err(PortError::NotFound) => None,
                Err(e) => return Err(e),
            };
            read.insert(j.subject.as_str(), r);
        }
        Ok(read)
    }
}

/// The dossier from the subject records as the caller's view gave them (`None`: not seen): the first journey whose
/// `when` holds, each record read with its unseen fields unset (`unset_unseen`). Nothing seen is `record.not_found`;
/// a record seen that no journey is for is `onboarding.no_journey`.
pub fn choose(m: &Manifest, read: &HashMap<&str, Option<Record>>) -> PortResult<Dossier> {
    let (j, raw) = pick(m, read)?;
    let b = m
        .blueprint(&j.subject)
        .ok_or_else(|| internal(&format!("{} is not an entity", j.subject)))?;
    derive(j, &unset_unseen(b, raw.clone()))
}

/// The person's journey and its subject record as read (unseen fields not yet unset): the first journey whose
/// `when` holds on the record with its unseen fields unset.
fn pick<'m, 'r>(
    m: &'m Manifest,
    read: &'r HashMap<&str, Option<Record>>,
) -> PortResult<(&'m JourneyDecl, &'r Record)> {
    for j in &m.onboarding.journeys {
        let Some(Some(raw)) = read.get(j.subject.as_str()) else {
            continue;
        };
        let b = m
            .blueprint(&j.subject)
            .ok_or_else(|| internal(&format!("{} is not an entity", j.subject)))?;
        let rec = unset_unseen(b, raw.clone());
        if holds(&j.when, &[("record", of_record(&rec))])? {
            return Ok((j, raw));
        }
    }
    if read.values().any(Option::is_some) {
        Err(PortError::refused(NO_JOURNEY))
    } else {
        Err(PortError::NotFound)
    }
}

/// The dossier of `rec` on journey `j`: each step done (its date set), else locked (a step in `after` not done),
/// else open; the status is the first rule that holds.
pub fn derive(j: &JourneyDecl, rec: &Record) -> PortResult<Dossier> {
    let done_on = |field: &str| match rec.get(field) {
        Some(Value::Date(d)) => Some(*d),
        _ => None,
    };
    let done: HashMap<&str, bool> = j
        .steps
        .iter()
        .map(|s| (s.id.as_str(), done_on(&s.done).is_some()))
        .collect();
    let steps = j
        .steps
        .iter()
        .map(|s| {
            let phase = if done[s.id.as_str()] {
                Phase::Completed
            } else if s
                .after
                .iter()
                .any(|a| !done.get(a.as_str()).copied().unwrap_or(false))
            {
                Phase::Locked
            } else {
                Phase::Available
            };
            StepState {
                id: s.id.clone(),
                phase,
                done_on: done_on(&s.done),
                by: s.by.clone(),
                kind: s.kind,
                needs_training: false,
            }
        })
        .collect();
    let flags: HashMap<String, Cel> = done
        .iter()
        .map(|(k, v)| (k.to_string(), Cel::Bool(*v)))
        .collect();
    let vars = [("record", of_record(rec)), ("steps", flags.into())];
    for r in &j.status {
        if holds(&r.when, &vars)? {
            return Ok(Dossier {
                journey: j.id.clone(),
                status: r.id.clone(),
                steps,
            });
        }
    }
    // The loader requires a last rule `true`.
    Err(internal(&format!("journey {}: no status rule holds", j.id)))
}

/// Is the caller the person themself, acting as nobody else?
fn is_own(ctx: &RequestCtx, j: &JourneyDecl, raw: &Record) -> bool {
    ctx.actor == ctx.subject
        && matches!(raw.get(&j.actor), Some(Value::Uuid(a)) if *a == ctx.actor.0)
}

/// Is the record the caller's, or that of whom they act for? For what nobody may confirm about themself.
fn is_theirs(ctx: &RequestCtx, j: &JourneyDecl, raw: &Record) -> bool {
    matches!(raw.get(&j.actor), Some(Value::Uuid(a)) if *a == ctx.actor.0 || *a == ctx.subject.0)
}

/// Is the person among the ones the pack trains?
fn is_trained_here(people: &TrainingPeople, j: &JourneyDecl, rec: &Record) -> bool {
    let kind = rec.get(&people.people.field);
    j.subject == people.entity
        && matches!(kind, Some(Value::Text(v)) if people.people.values.contains(v))
}

/// Locks the steps of `waits` for a person the pack trains who has not completed the training. A step done already stays
/// done, and nobody else waits: a guardian's journey may have a step of the same name.
fn wait_for_training(
    people: &TrainingPeople,
    waits: &[String],
    j: &JourneyDecl,
    rec: &Record,
    d: &mut Dossier,
) {
    let trained = matches!(rec.get(&people.done), Some(Value::Date(_)));
    if !is_trained_here(people, j, rec) || trained {
        return;
    }
    for s in &mut d.steps {
        if s.phase != Phase::Completed && waits.contains(&format!("{}/{}", j.id, s.id)) {
            s.phase = Phase::Locked;
            s.needs_training = true;
        }
    }
}

fn internal(msg: &str) -> PortError {
    PortError::Internal(format!("onboarding: {msg}"))
}

fn of_value(v: &Value) -> Cel {
    match v {
        Value::Null => Cel::Null,
        Value::Uuid(u) => Cel::String(Arc::new(u.to_string())),
        Value::Text(s) => Cel::String(Arc::new(s.clone())),
        Value::Int(i) => Cel::Int(*i),
        Value::Decimal(d) => Cel::Float(d.parse().unwrap_or_default()),
        Value::Bool(b) => Cel::Bool(*b),
        Value::Time(t) => Cel::Timestamp(t.fixed_offset()),
        Value::Date(d) => Cel::String(Arc::new(d.to_string())),
        Value::Json(j) => of_json(j),
    }
}

fn of_json(j: &serde_json::Value) -> Cel {
    use serde_json::Value as J;
    match j {
        J::Null => Cel::Null,
        J::Bool(b) => Cel::Bool(*b),
        J::Number(n) => n
            .as_i64()
            .map(Cel::Int)
            .unwrap_or_else(|| Cel::Float(n.as_f64().unwrap_or(0.0))),
        J::String(s) => Cel::String(Arc::new(s.clone())),
        J::Array(a) => Cel::List(Arc::new(a.iter().map(of_json).collect())),
        J::Object(o) => {
            let m: HashMap<String, Cel> = o.iter().map(|(k, v)| (k.clone(), of_json(v))).collect();
            m.into()
        }
    }
}

/// The person as the journeys read it: every field of the subject the caller's view leaves out (masked or not
/// granted) reads as unset, like a field the person never filled in. A `when` or a status rule over such a field
/// then does not hold (the caller gets `onboarding.no_journey`, as for a person no journey is for) instead of failing
/// on a missing key, and the dossier tells the caller nothing the view hides.
pub fn unset_unseen(b: &manifest::Blueprint, mut r: Record) -> Record {
    for f in &b.fields {
        r.entry(f.name.clone()).or_insert(Value::Null);
    }
    r
}

fn of_record(r: &Record) -> Cel {
    let m: HashMap<String, Cel> = r.iter().map(|(k, v)| (k.clone(), of_value(v))).collect();
    m.into()
}

/// Evaluates a boolean expression the loader type-checked; an error is a defect, never a silent default.
fn holds(src: &str, vars: &[(&str, Cel)]) -> PortResult<bool> {
    let p = Program::compile(src).map_err(|e| internal(&format!("cel {src}: {e}")))?;
    let mut c = Context::default();
    for (k, v) in vars {
        c.add_variable_from_value(k.to_string(), v.clone());
    }
    match p
        .execute(&c)
        .map_err(|e| internal(&format!("cel {src}: {e}")))?
    {
        Cel::Bool(b) => Ok(b),
        other => Err(internal(&format!("cel {src}: not a boolean: {other:?}"))),
    }
}

#[cfg(test)]
mod tests;
