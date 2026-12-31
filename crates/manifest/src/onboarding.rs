//! Load checks of `onboarding.yaml` (ADR 032): every journey names a subject blueprint and its actor field, every
//! step a nullable date field of the subject recorded once, locks only on earlier steps (so no cycle), an
//! acceptance is the person's own, a form writes subject fields but never a step's date (so a form cannot complete a
//! review or an acceptance for someone else), and the dossier status is total and type-checked. The hand-in checks
//! name journeys of one subject, its fields with their types, a slot entity of the window shape and two int settings.
use std::collections::{BTreeMap, BTreeSet};

use crate::cel::{Env, Ty, check_bool, record_ty};
use crate::model::{
    FieldType, HandInDecl, JourneyDecl, KeyType, Manifest, SignDecl, StepBy, StepKind,
};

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
    if let Some(h) = &m.onboarding.hand_in {
        hand_in(m, h).map_err(|e| format!("the profile checks: {e}"))?;
    }
    Ok(())
}

/// The window shape of the hand-in's slot entity: each field and its type (`time_zone` and `weekday`, null meaning
/// the tenant's zone and every day).
const WINDOW_SHAPE: [(&str, FieldType); 7] = [
    ("kind", FieldType::Text),
    ("status", FieldType::Text),
    ("weekday", FieldType::Text),
    ("start_minute", FieldType::Int),
    ("end_minute", FieldType::Int),
    ("valid_until", FieldType::Date),
    ("time_zone", FieldType::Text),
];

/// The hand-in checks name journeys of one subject that have a step it runs at (an acceptance or a review), the
/// subject's fields with their types, a slot entity of the window shape, and two declared int settings.
pub(crate) fn hand_in(m: &Manifest, h: &HandInDecl) -> Result<(), String> {
    let mut subject = None;
    for id in &h.journeys {
        let j = m
            .onboarding
            .journey(id)
            .ok_or_else(|| format!("journey {id} is not declared"))?;
        if !j
            .steps
            .iter()
            .any(|s| matches!(s.kind, StepKind::Accept | StepKind::Review))
        {
            return Err(format!(
                "journey {id} has no acceptance or review to check at"
            ));
        }
        if subject.is_some_and(|s: &str| s != j.subject) {
            return Err("its journeys have more than one subject".into());
        }
        subject = Some(j.subject.as_str());
    }
    let subject = subject.ok_or("it names no journey")?;
    let b = m
        .blueprint(subject)
        .ok_or_else(|| format!("{subject} is not an entity"))?;
    let field = |b: &crate::model::Blueprint, name: &str, ty: FieldType| match b.field(name) {
        Some(f) if f.ty == ty => Ok(()),
        _ => Err(format!("{} has no {ty:?} field {name}", b.entity)),
    };
    field(b, &h.wanted, FieldType::Int)?;
    field(b, &h.programmes, FieldType::Json)?;
    field(b, &h.modes.field, FieldType::Json)?;
    let modes = &b
        .field(&h.modes.field)
        .expect("checked above")
        .rules
        .options;
    for v in [&h.modes.remote, &h.modes.in_person] {
        if !modes.is_empty() && !modes.contains(v) {
            return Err(format!(
                "{v} is no option of {}.{}",
                b.entity, h.modes.field
            ));
        }
    }
    if h.modes.remote == h.modes.in_person {
        return Err(format!("both modes are {}", h.modes.remote));
    }
    let w = m
        .blueprint(&h.slots.entity)
        .ok_or_else(|| format!("{} is not an entity", h.slots.entity))?;
    field(w, &h.slots.owner, FieldType::Uuid)?;
    field(w, &h.slots.programme, FieldType::Uuid)?;
    for (name, ty) in WINDOW_SHAPE {
        field(w, name, ty)?;
    }
    if w.field("kind")
        .is_some_and(|f| !f.rules.options.is_empty() && !f.rules.options.contains(&h.slots.offered))
    {
        return Err(format!(
            "{} is no option of {}.kind",
            h.slots.offered, w.entity
        ));
    }
    match &w.lifecycle {
        Some(l) if l.states.iter().any(|s| s.id == h.slots.current) => {}
        _ => return Err(format!("{} is no state of {}", h.slots.current, w.entity)),
    }
    for key in h.in_person_hours.iter().flat_map(|x| [&x.start, &x.end]) {
        match m.key(key) {
            Some(k) if k.ty == KeyType::Int => {}
            _ => return Err(format!("{key} is no declared int setting")),
        }
    }
    Ok(())
}

/// The signature shape (ADR 050): the fields the module writes on each row, with their types and whether they may be
/// null (the place and the image rights, in person only). The row holds who signed it (`person_id`, their user).
pub const SIGNATURE_SHAPE: [(&str, FieldType, bool); 6] = [
    ("person_id", FieldType::Uuid, false),
    ("commitments_version", FieldType::Int, false),
    ("initials", FieldType::Text, false),
    ("place", FieldType::Text, true),
    ("image_rights", FieldType::Bool, true),
    ("signed_on", FieldType::Date, false),
];

/// A sign step's entity has the signature shape and a `ref` to the subject, only a module creates a row, and nothing
/// changes one: no update field, no command. Its version is a declared int setting.
fn sign(m: &Manifest, j: &JourneyDecl, d: &SignDecl) -> Result<(), String> {
    let b = m
        .blueprint(&d.entity)
        .ok_or_else(|| format!("{} is not an entity", d.entity))?;
    match b.field(&d.record) {
        Some(f) if f.ty == FieldType::Uuid && f.ref_to.as_deref() == Some(j.subject.as_str()) => {}
        _ => {
            return Err(format!(
                "{}.{} is no ref to {}",
                b.entity, d.record, j.subject
            ));
        }
    }
    for (name, ty, nullable) in SIGNATURE_SHAPE {
        match b.field(name) {
            Some(f) if f.ty == ty && f.nullable == nullable => {}
            _ => {
                let null = if nullable { "nullable" } else { "required" };
                return Err(format!("{} has no {null} {ty:?} field {name}", b.entity));
            }
        }
    }
    if !b.create.as_ref().is_some_and(|c| c.module_only) {
        return Err(format!("{} is created by others than a module", b.entity));
    }
    let closed = |u: &crate::model::UpdateDecl| {
        u.module_only
            && u.fields.as_ref().is_some_and(Vec::is_empty)
            && u.edge_fields.as_ref().is_none_or(Vec::is_empty)
    };
    if !b.update.as_ref().is_some_and(closed) || !b.commands.is_empty() || b.lifecycle.is_some() {
        return Err(format!("{} can be changed: a signature never is", b.entity));
    }
    match m.key(&d.version) {
        Some(k) if k.ty == KeyType::Int => Ok(()),
        _ => Err(format!("{} is no declared int setting", d.version)),
    }
}

/// The state of a member with no onboarding dossier (k-landing-by-state, `GET /v1/me/landing`): no journey status may
/// take this name, so a dossier status never reads like having none.
pub const NO_DOSSIER: &str = "member";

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
        match (&s.sign, s.kind == StepKind::Sign) {
            (Some(d), true) if s.by == [StepBy::Subject] => {
                sign(m, j, d).map_err(|e| format!("step {}: {e}", s.id))?;
            }
            (Some(_), true) => {
                return Err(format!("step {}: a signature is by the subject only", s.id));
            }
            (None, true) => {
                return Err(format!(
                    "step {}: a signing step names its signatures",
                    s.id
                ));
            }
            (Some(_), false) => {
                return Err(format!("step {}: only a signing step has signatures", s.id));
            }
            (None, false) => {}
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
        if r.id == NO_DOSSIER {
            return Err(format!(
                "status {NO_DOSSIER} is the state of a member with no dossier"
            ));
        }
        check_bool(&r.when, &env).map_err(|e| format!("status {}: {e}", r.id))?;
    }
    match j.status.last() {
        Some(r) if r.when.trim() == "true" => Ok(()),
        _ => Err("the last status rule must be `true`, so every dossier has one".into()),
    }
}
