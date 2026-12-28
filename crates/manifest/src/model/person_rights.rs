//! Rights given to one person on their own record (`access.person_rights` of a blueprint, k-tutor-creates-pupil):
//! a yes-or-no field that staff set on a person's record of some kinds, read by that person's policies as
//! `Role::"<role>".rights.contains("<field>")`. A role list or a site setting says what a role may do everywhere; a
//! person right says it of one holder, as an agency gives a tutor it trusts the right to add a pupil.
use super::*;

/// One right of `access.person_rights`, keyed by its field: a `bool` field of the blueprint.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PersonRight {
    /// The options of `person_status.kind` whose records give it: a tutor's record, not their record as a parent.
    pub kinds: Vec<String>,
    /// The roles that carry it: those of `person_status.roles` for these kinds. A caller holds the right in such a
    /// role only, never in another they also hold.
    pub roles: Vec<String>,
}

/// Checks `access.person_rights` against its blueprint; the message names what is wrong. A right reuses
/// `person_status` (the record's person, its kind, the statuses that close it), so it needs one; its field is a `bool`
/// that the person never sets themself (not in `self_update`, nor its module fields).
pub fn check_person_rights(
    b: &Blueprint,
    a: &AccessDecl,
    rights: &BTreeMap<String, PersonRight>,
) -> Result<(), String> {
    if rights.is_empty() {
        return Ok(());
    }
    let ps = a.person_status.as_ref().ok_or(
        "person_rights needs person_status (whose record, of which kind, and when it stops)",
    )?;
    let own = a
        .self_update
        .iter()
        .flat_map(|s| s.fields.iter().chain(&s.module_fields));
    let own: Vec<&String> = own.collect();
    for (field, r) in rights {
        let is_bool = b.field(field).is_some_and(|x| x.ty == FieldType::Bool);
        if !is_bool {
            return Err(format!("person_rights: {field} is not a bool field"));
        }
        if own.contains(&field) {
            return Err(format!(
                "person_rights: {field} is in self_update: a person would give the right to themself"
            ));
        }
        if r.kinds.is_empty() || r.roles.is_empty() {
            return Err(format!("person_rights: {field} names no kind or no role"));
        }
        for k in &r.kinds {
            let Some(carried) = ps.roles.get(k) else {
                return Err(format!(
                    "person_rights: {field} names {k}, which is no kind of person_status"
                ));
            };
            if let Some(role) = r.roles.iter().find(|x| !carried.contains(x)) {
                return Err(format!(
                    "person_rights: {field} gives {role}, which the kind {k} does not carry"
                ));
            }
        }
    }
    Ok(())
}

/// Checks `access.same_person`: text fields of the blueprint, each once, on a blueprint with `person_status` (whose
/// kind a match must share).
pub fn check_same_person(b: &Blueprint, a: &AccessDecl) -> Result<(), String> {
    if a.same_person.is_empty() {
        return Ok(());
    }
    if a.person_status.is_none() {
        return Err("same_person needs person_status (the kind a match must share)".into());
    }
    for (i, f) in a.same_person.iter().enumerate() {
        if !b.field(f).is_some_and(|x| x.ty == FieldType::Text) {
            return Err(format!("same_person: {f} is not a text field"));
        }
        if a.same_person[..i].contains(f) {
            return Err(format!("same_person: {f} is named twice"));
        }
    }
    Ok(())
}
