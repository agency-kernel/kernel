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
    NaiveDate, PortError, PortResult, Record, RecordId, Records, RequestCtx, Uuid, Value,
};
use manifest::{JourneyDecl, Manifest, StepBy, StepKind};

/// This module's id in the pack's module manifests: its routes are gated with it.
pub const MODULE: &str = "onboarding";

/// A person no journey is declared for (their record matches no journey's `when`).
pub const NO_JOURNEY: &str = "onboarding.no_journey";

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
}

/// A person's dossier: their journey, its status and its steps in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dossier {
    pub journey: String,
    pub status: String,
    pub steps: Vec<StepState>,
}

pub struct Onboarding<R: Records> {
    records: R,
    man: &'static Manifest,
}

impl<R: Records> Onboarding<R> {
    pub fn new(records: R, man: &'static Manifest) -> Self {
        Self { records, man }
    }

    /// The dossier of `person` (the subject record's id): the first journey whose `when` holds for the record read
    /// in the caller's view. A record the caller cannot see is `record.not_found`; a visible one no journey is for
    /// is `onboarding.no_journey`.
    pub async fn dossier(&self, ctx: &RequestCtx, person: Uuid) -> PortResult<Dossier> {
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
        choose(self.man, &read)
    }
}

/// The dossier from the subject records as the caller's view gave them (`None`: not seen): the first journey whose
/// `when` holds, each record read with its unseen fields unset (`unset_unseen`). Nothing seen is `record.not_found`;
/// a record seen that no journey is for is `onboarding.no_journey`.
pub fn choose(m: &Manifest, read: &HashMap<&str, Option<Record>>) -> PortResult<Dossier> {
    for j in &m.onboarding.journeys {
        let Some(Some(raw)) = read.get(j.subject.as_str()) else {
            continue;
        };
        let b = m
            .blueprint(&j.subject)
            .ok_or_else(|| internal(&format!("{} is not an entity", j.subject)))?;
        let rec = unset_unseen(b, raw.clone());
        if holds(&j.when, &[("record", of_record(&rec))])? {
            return derive(j, &rec);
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
