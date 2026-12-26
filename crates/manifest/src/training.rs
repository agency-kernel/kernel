//! Who a pack lets an agency enrol on an outside training platform (ADR 044): `packs/<pack>/training.yaml`. Its
//! `group_by` field fills the choices of `training.groups`, so a mode the pack does not have is refused like any
//! unknown choice. A pack without the file enrols nobody.
use serde::Deserialize;

use crate::{Blueprint, FieldType, JourneyDecl, KeyDecl, ManifestError, OnboardingFile, err};

pub const PATH: &str = "training.yaml";
const FORMAT: &str = "training/1";
/// The setting the modes fill.
pub const GROUPS: &str = "training.groups";
/// The setting the onboarding steps of the trained entity fill, as `journey/step`: the ones that wait for the training.
pub const STEPS: &str = "training.steps";

/// The records whose choice `field` has one of `values`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Among {
    pub field: String,
    pub values: Vec<String>,
}

/// The entity whose records may be enrolled. Empty without the file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TrainingPeople {
    pub entity: String,
    /// Its table.
    pub table: String,
    /// Who is enrolled.
    pub people: Among,
    /// Who has left: removed from the platform.
    pub left: Among,
    /// The list field whose options each have their group on the platform.
    pub group_by: String,
    /// The text fields the platform gets.
    pub first_name: String,
    pub last_name: String,
    pub email: String,
    /// The date that says the team has taken the person on already: they are not enrolled, unless the agency asks.
    pub settled: String,
    /// The date that says they completed the training, and the module-only command that writes it.
    pub done: String,
    pub done_command: String,
    /// The file staff check before they record a training done elsewhere.
    pub certificate: String,
    /// Noted by the queue, through `noted_command`: enrolled since (date), last reminded on (date), and how many times.
    pub since: String,
    pub reminded: String,
    pub reminders: String,
    pub noted_command: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TrainingFile {
    format: String,
    entity: String,
    people: Among,
    left: Among,
    group_by: String,
    first_name: String,
    last_name: String,
    email: String,
    settled: String,
    done: String,
    certificate: String,
    since: String,
    reminded: String,
    reminders: String,
}

/// `f`, checked against the pack's blueprints, and the choices of the groups filled from it.
pub(crate) fn people(
    f: TrainingFile,
    blueprints: &[Blueprint],
    onboarding: &OnboardingFile,
    registry: &mut [KeyDecl],
) -> Result<TrainingPeople, ManifestError> {
    let bad = |m: String| err(PATH, m);
    if f.format != FORMAT {
        return Err(bad(format!("format {}", f.format)));
    }
    let b = blueprints
        .iter()
        .find(|b| b.entity == f.entity)
        .ok_or_else(|| bad(format!("entity {} not found", f.entity)))?;
    let options = |name: &str, ty: FieldType| -> Result<&[String], ManifestError> {
        let field = b.fields.iter().find(|d| d.name == name && d.ty == ty);
        let options = field.map(|d| d.rules.options.as_slice()).unwrap_or(&[]);
        if options.is_empty() {
            return Err(bad(format!("{name}: not a choice of {}", f.entity)));
        }
        Ok(options)
    };
    for among in [&f.people, &f.left] {
        let known = options(&among.field, FieldType::Text)?;
        if among.values.is_empty() || among.values.iter().any(|v| !known.contains(v)) {
            return Err(bad(format!("values are options of {}", among.field)));
        }
    }
    for (name, ty) in [
        (&f.first_name, FieldType::Text),
        (&f.last_name, FieldType::Text),
        (&f.email, FieldType::Text),
        (&f.settled, FieldType::Date),
        (&f.done, FieldType::Date),
        (&f.certificate, FieldType::File),
        (&f.since, FieldType::Date),
        (&f.reminded, FieldType::Date),
        (&f.reminders, FieldType::Int),
    ] {
        if !b.fields.iter().any(|d| &d.name == name && d.ty == ty) {
            return Err(bad(format!("{name}: not a {ty:?} field of {}", f.entity)));
        }
    }
    let modes = options(&f.group_by, FieldType::Json)?;
    if let Some(k) = registry.iter_mut().find(|k| k.key == GROUPS) {
        k.allowed = modes.to_vec();
    }
    if let Some(k) = registry.iter_mut().find(|k| k.key == STEPS) {
        let of = |j: &JourneyDecl| -> Vec<String> {
            let steps = j.steps.iter();
            steps.map(|s| format!("{}/{}", j.id, s.id)).collect()
        };
        let journeys = onboarding.journeys.iter().filter(|j| j.subject == f.entity);
        k.allowed = journeys.flat_map(of).collect();
    }
    let command = |field: &str| crate::onboarding::step_command(b, field).map_err(bad);
    let done_command = command(&f.done)?.to_string();
    let noted_command = command(&f.since)?.to_string();
    for field in [&f.reminded, &f.reminders] {
        if command(field)? != noted_command {
            return Err(bad(format!("{field}: not written with {}", f.since)));
        }
    }
    Ok(TrainingPeople {
        table: b.table.clone(),
        entity: f.entity,
        people: f.people,
        left: f.left,
        group_by: f.group_by,
        first_name: f.first_name,
        last_name: f.last_name,
        email: f.email,
        settled: f.settled,
        done: f.done,
        done_command,
        certificate: f.certificate,
        since: f.since,
        reminded: f.reminded,
        reminders: f.reminders,
        noted_command,
    })
}
