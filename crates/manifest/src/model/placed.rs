//! Where a new record goes, and how many there may be (`goes_last:` and `at_most:` of a blueprint): a background no
//! one gave a place goes after the others, and an agency keeps so many of them in use. The kernel applies both to
//! every create and update (`kernel::placed`).
use std::collections::BTreeMap;

use serde::Deserialize;

use super::*;

/// A number a create that names none takes: one more than the highest of its group.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoesLastDecl {
    /// The whole-number field, never null.
    pub field: String,
    /// The text fields that hold the same value within one group; empty: the tenant's records are one group.
    #[serde(default)]
    pub within: Vec<String>,
}

/// How many records of one sort a tenant may have at once.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AtMostDecl {
    /// The records counted: each field at this value (`{ kind: background, status: active }`).
    pub when: BTreeMap<String, String>,
    /// `int` key holding the number.
    pub setting: String,
    /// The reason (409) of a write that makes one record too many.
    pub refused: String,
}

/// The names in `names` are required text fields everyone reads: a refusal or a place tells of the records counted.
fn plain<'a>(b: &Blueprint, names: impl Iterator<Item = &'a String>) -> Result<(), String> {
    for name in names {
        let f = b
            .field(name)
            .ok_or_else(|| format!("unknown field {name}"))?;
        if f.ty != FieldType::Text || f.nullable || crate::sources::internal(b, name) {
            return Err(format!(
                "{name} is not a required text field everyone reads"
            ));
        }
    }
    Ok(())
}

impl GoesLastDecl {
    /// Checks the declaration against its blueprint; the message names what is wrong.
    pub(crate) fn check(&self, b: &Blueprint) -> Result<(), String> {
        plain(b, self.within.iter())?;
        // A create may leave such a field out, and its place would then be read before its value is known.
        let known = |f: &&String| b.field(f).is_some_and(|x| x.default.is_some());
        if let Some(f) = self.within.iter().find(known) {
            return Err(format!("within: {f} has a default"));
        }
        if b.goes_last.iter().filter(|g| g.field == self.field).count() > 1 {
            return Err(format!("{} is placed twice", self.field));
        }
        // It is never asked for: a create that leaves it out is given one.
        if let Some(r) = b.form_rules.iter().find(|r| r.fields.contains(&self.field)) {
            return Err(format!("{} is in the form rule {}", self.field, r.id));
        }
        let f = b
            .field(&self.field)
            .ok_or_else(|| format!("unknown field {}", self.field))?;
        if f.ty != FieldType::Int || f.nullable || crate::sources::internal(b, &self.field) {
            return Err(format!(
                "{} is not a whole number everyone reads",
                self.field
            ));
        }
        // Without both ends the next number could leave the column's own range.
        if f.rules.min.is_none() || f.rules.max.is_none() {
            return Err(format!("{} declares no min and max", self.field));
        }
        // The create takes the number, so a caller may leave it out only where the field has a default.
        if f.default.is_none() {
            return Err(format!("{} has no default", self.field));
        }
        Ok(())
    }
}

impl AtMostDecl {
    /// Checks the declaration against its blueprint, the registry and the reasons; the message names what is wrong.
    pub(crate) fn check(&self, m: &Manifest, b: &Blueprint) -> Result<(), String> {
        if self.when.is_empty() {
            return Err("when: names no field".into());
        }
        plain(b, self.when.keys())?;
        for (name, v) in &self.when {
            let state = b.lifecycle.as_ref().filter(|l| l.field == *name);
            let known = match state {
                Some(l) => l.states.iter().any(|s| s.id == *v),
                None => b.field(name).is_some_and(|f| f.rules.options.contains(v)),
            };
            if !known {
                return Err(format!("{v} is no value {name} may hold"));
            }
        }
        let d = m
            .key(&self.setting)
            .ok_or_else(|| format!("undeclared key {}", self.setting))?;
        // Read for the whole tenant: a value set elsewhere would silently do nothing.
        if d.ty != KeyType::Int || d.scopes.contains(&Scope::OrgUnit) || !d.targets.is_empty() {
            return Err(format!("{} is not an int key of the tenant", self.setting));
        }
        match m.reason(&self.refused) {
            Some(d) if d.status == 409 => Ok(()),
            _ => Err(format!("{} is not a declared 409 reason", self.refused)),
        }
    }
}
