//! Load checks of `onboarding.yaml` (ADR 032): every journey names a subject blueprint and its actor field, every
//! step a nullable date field of the subject recorded once, locks only on earlier steps (so no cycle), an
//! acceptance is the person's own, a form writes subject fields but never a step's date (so a form cannot complete a
//! review or an acceptance for someone else), and the dossier status is total and type-checked.
use std::collections::{BTreeMap, BTreeSet};

use crate::cel::{Env, Ty, check_bool, record_ty};
use crate::model::{FieldType, JourneyDecl, Manifest, StepBy, StepKind};

/// The variables of a journey's `when`: the subject record.
pub fn when_env(subject: &crate::model::Blueprint) -> Env {
    Env::from([("record".to_string(), record_ty("record", subject))])
}

/// The variables of a dossier rule: the subject record and `steps` (each step id to whether it is done).
pub fn status_env(j: &JourneyDecl, subject: &crate::model::Blueprint) -> Env {
    let steps: BTreeMap<String, Ty> = j.steps.iter().map(|s| (s.id.clone(), Ty::Bool)).collect();
    let mut e = when_env(subject);
    e.insert("steps".into(), Ty::Object("steps".into(), steps));
    e
}

/// The subject's one module-only command that writes the step date `date` (ADR 032): the step route runs it, so the
/// kernel judges the write as the caller's (`edit`, or the person's own self-edit grant for their acceptance).
pub fn step_command<'a>(b: &'a crate::model::Blueprint, date: &str) -> Result<&'a str, String> {
    let mut by = b
        .commands
        .iter()
        .filter(|(_, c)| c.module_only && c.fields.iter().any(|f| f == date))
        .map(|(n, _)| n.as_str());
    match (by.next(), by.next()) {
        (Some(n), None) => Ok(n),
        _ => Err(format!(
            "{date} is written by no module-only command of {}, or by more than one",
            b.entity
        )),
    }
}

pub fn validate(m: &Manifest) -> Result<(), String> {
    let mut ids = BTreeSet::new();
    // The step dates of each subject, over every journey: one record carries them all, so a form of one journey
    // must not set a date another journey reads as a step.
    let mut dates: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for j in &m.onboarding.journeys {
        let d = dates.entry(j.subject.as_str()).or_default();
        d.extend(j.steps.iter().map(|s| s.done.as_str()));
    }
    for j in &m.onboarding.journeys {
        if !ids.insert(j.id.as_str()) {
            return Err(format!("journey {} declared twice", j.id));
        }
        journey(m, j, &dates[j.subject.as_str()]).map_err(|e| format!("journey {}: {e}", j.id))?;
    }
    Ok(())
}

fn journey(m: &Manifest, j: &JourneyDecl, step_dates: &BTreeSet<&str>) -> Result<(), String> {
    let b = m
        .blueprint(&j.subject)
        .ok_or_else(|| format!("subject {} is not an entity", j.subject))?;
    match b.field(&j.actor) {
        Some(f) if f.ty == FieldType::Uuid => {}
        _ => {
            return Err(format!(
                "actor {} is not a uuid field of {}",
                j.actor, j.subject
            ));
        }
    }
    check_bool(&j.when, &when_env(b)).map_err(|e| format!("when: {e}"))?;
    if j.steps.is_empty() {
        return Err("no steps".into());
    }
    let mut seen: Vec<&str> = vec![];
    let mut dates = BTreeSet::new();
    for s in &j.steps {
        if seen.contains(&s.id.as_str()) {
            return Err(format!("step {} declared twice", s.id));
        }
        match b.field(&s.done) {
            Some(f) if f.ty == FieldType::Date && f.nullable => {}
            _ => {
                return Err(format!(
                    "step {}: {} is not a nullable date field of {}",
                    s.id, s.done, j.subject
                ));
            }
        }
        step_command(b, &s.done).map_err(|e| format!("step {}: {e}", s.id))?;
        if !dates.insert(s.done.as_str()) {
            return Err(format!(
                "step {}: {} records another step too",
                s.id, s.done
            ));
        }
        if let Some(a) = s.after.iter().find(|a| !seen.contains(&a.as_str())) {
            return Err(format!("step {}: after {a} is not an earlier step", s.id));
        }
        if s.by.is_empty() {
            return Err(format!("step {}: by names no one", s.id));
        }
        if s.kind == StepKind::Accept && s.by != [StepBy::Subject] {
            return Err(format!(
                "step {}: an acceptance is by the subject only",
                s.id
            ));
        }
        if s.kind == StepKind::Review && s.by != [StepBy::Staff] {
            return Err(format!("step {}: a review is by staff only", s.id));
        }
        match (s.kind, s.fields.is_empty()) {
            (StepKind::Form, true) => return Err(format!("step {}: a form writes no field", s.id)),
            (StepKind::Form, false) => {}
            (_, false) => return Err(format!("step {}: only a form writes fields", s.id)),
            (_, true) => {}
        }
        if let Some(f) = s.fields.iter().find(|f| step_dates.contains(f.as_str())) {
            return Err(format!(
                "step {}: field {f} records a step, so a form cannot set it",
                s.id
            ));
        }
        if let Some(f) = s
            .fields
            .iter()
            .find(|f| b.field(f).is_none() || **f == j.actor)
        {
            return Err(format!(
                "step {}: field {f} is not a writable field of {}",
                s.id, j.subject
            ));
        }
        seen.push(&s.id);
    }
    let env = status_env(j, b);
    let mut rules = BTreeSet::new();
    for r in &j.status {
        if !rules.insert(r.id.as_str()) {
            return Err(format!("status {} declared twice", r.id));
        }
        check_bool(&r.when, &env).map_err(|e| format!("status {}: {e}", r.id))?;
    }
    match j.status.last() {
        Some(r) if r.when.trim() == "true" => Ok(()),
        _ => Err("the last status rule must be `true`, so every dossier has one".into()),
    }
}
