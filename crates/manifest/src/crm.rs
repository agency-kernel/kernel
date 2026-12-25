//! What a pack lets leave for an outside CRM (ADR 041): `packs/<pack>/crm.yaml`, a closed list of the fields of one
//! entity, each saying whether it is sensitive. It fills the choices of the settings an agency picks from, so a field
//! the pack does not list, or a sensitive one offered as an ordinary one, is refused like any unknown choice.
use std::collections::BTreeSet;

use serde::Deserialize;

use crate::{Blueprint, FieldType, KeyDecl, Manifest, ManifestError, err};

pub const PATH: &str = "crm.yaml";
const FORMAT: &str = "crm/1";
/// The settings the list fills.
pub const FIELDS: &str = "crm.fields";
pub const SENSITIVE: &str = "crm.sensitive_fields";
pub const NAMES: &str = "crm.names";
pub const PEOPLE: &str = "crm.people";

/// One field that may leave.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CrmField {
    pub name: String,
    /// It tells of health, special needs, a birth date and the like: an agency adds it with a confirmation.
    /// Always stated, never assumed.
    pub sensitive: bool,
}

/// The values of a field that say a person has left.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CrmLeft {
    pub field: String,
    pub values: Vec<String>,
}

/// The entity whose records are the people sent, and its fields that may leave. Empty without the file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CrmPeople {
    pub entity: String,
    /// Its table.
    pub table: String,
    /// The field whose options an agency chooses people by.
    pub kind: String,
    /// A person who has left is removed from the CRM.
    pub left: CrmLeft,
    pub fields: Vec<CrmField>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CrmFile {
    format: String,
    entity: String,
    kind: String,
    left: CrmLeft,
    fields: Vec<CrmField>,
}

/// The list of `f`, checked against the pack's blueprints, and the choices of the CRM settings filled from it.
pub(crate) fn people(
    f: CrmFile,
    blueprints: &[Blueprint],
    registry: &mut [KeyDecl],
) -> Result<CrmPeople, ManifestError> {
    let bad = |m: String| err(PATH, m);
    if f.format != FORMAT {
        return Err(bad(format!("format {}", f.format)));
    }
    let b = blueprints
        .iter()
        .find(|b| b.entity == f.entity)
        .ok_or_else(|| bad(format!("entity {} not found", f.entity)))?;
    let options = |name: &str| -> Result<&[String], ManifestError> {
        let field = b.fields.iter().find(|d| d.name == name);
        let options = field.map(|d| d.rules.options.as_slice()).unwrap_or(&[]);
        if options.is_empty() || field.is_some_and(|d| d.ty != FieldType::Text) {
            return Err(bad(format!("{name}: not a choice of {}", f.entity)));
        }
        Ok(options)
    };
    let kinds = options(&f.kind)?;
    let states = options(&f.left.field)?;
    if f.left.values.is_empty() || f.left.values.iter().any(|v| !states.contains(v)) {
        return Err(bad(format!("left: values are options of {}", f.left.field)));
    }
    let mut seen = BTreeSet::new();
    for x in &f.fields {
        if !seen.insert(x.name.as_str()) {
            return Err(bad(format!("field {} listed twice", x.name)));
        }
        let field = b
            .fields
            .iter()
            .find(|d| d.name == x.name)
            .ok_or_else(|| bad(format!("field {}.{} not found", f.entity, x.name)))?;
        // An id says nothing outside, a file is not a value, and json without options can hold anything.
        let plain = match field.ty {
            FieldType::Uuid | FieldType::File => false,
            FieldType::Json => !field.rules.options.is_empty(),
            _ => true,
        };
        if !plain || field.ref_to.is_some() {
            return Err(bad(format!("field {}: not a plain value", x.name)));
        }
    }
    let of = |keep: &dyn Fn(&CrmField) -> bool| -> Vec<String> {
        let kept = f.fields.iter().filter(|x| keep(x));
        kept.map(|x| x.name.clone()).collect()
    };
    for k in registry {
        match k.key.as_str() {
            FIELDS => k.allowed = of(&|x| !x.sensitive),
            SENSITIVE => k.allowed = of(&|x| x.sensitive),
            NAMES => k.allowed = of(&|_| true),
            PEOPLE => k.allowed = kinds.to_vec(),
            _ => {}
        }
    }
    Ok(CrmPeople {
        table: b.table.clone(),
        entity: f.entity,
        kind: f.kind,
        left: f.left,
        fields: f.fields,
    })
}

/// Nobody is without a kind or a state, else the round could not tell who may leave. Runs after the blueprints' own
/// checks, so a blueprint that breaks its own rule is told that first.
pub(crate) fn check(m: &Manifest) -> Result<(), ManifestError> {
    let Some(b) = m.blueprint(&m.crm.entity) else {
        return Ok(());
    };
    for name in [&m.crm.kind, &m.crm.left.field] {
        if b.fields.iter().any(|d| d.name == *name && d.nullable) {
            return Err(err(
                PATH,
                format!("{name}: not a required choice of {}", b.entity),
            ));
        }
    }
    Ok(())
}
