//! Fields a tenant adds (ADR 038): which blueprints take them, and the one that holds their definitions. A definition is
//! a record of the pack's own entity, so its rights, trail and lifecycle are those of any record; what the kernel reads
//! from it is fixed here and checked at load.
use std::collections::BTreeSet;

use serde::Deserialize;

use crate::model::{Blueprint, Field, FieldType, Manifest};

/// The prefix of a tenant's field on the wire and in configuration (`x.<code>`): no field of a pack takes it.
pub const PREFIX: &str = "x";

/// The types a definition may name.
pub const TYPES: [&str; 8] = [
    "text",
    "long_text",
    "int",
    "decimal",
    "date",
    "bool",
    "choice",
    "choices",
];

/// `tenant_fields:` of a blueprint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TenantFields {
    /// A tenant may add fields to it.
    Open,
    /// Its records are the definitions.
    Definitions,
}

/// The fields of a definition the kernel reads, and whether each is fixed at creation.
const READ: [(&str, FieldType, bool); 12] = [
    ("entity", FieldType::Text, true),
    ("code", FieldType::Text, true),
    ("type", FieldType::Text, true),
    ("list_id", FieldType::Uuid, true),
    ("label", FieldType::Text, false),
    ("labels", FieldType::Json, false),
    ("required", FieldType::Bool, false),
    ("min_value", FieldType::Int, false),
    ("max_value", FieldType::Int, false),
    ("max_len", FieldType::Int, false),
    ("read_by", FieldType::Json, false),
    ("by_person", FieldType::Bool, false),
];

fn options<'a>(b: &'a Blueprint, field: &str) -> BTreeSet<&'a str> {
    let of = |f: &'a Field| f.rules.options.iter().map(String::as_str).collect();
    b.field(field).map(of).unwrap_or_default()
}

/// Checks `tenant_fields` of `b`, and that `b` leaves [`PREFIX`] free. The message names what is wrong.
pub(crate) fn check(m: &Manifest, b: &Blueprint) -> Result<(), String> {
    let copies = b.read_model.labels.iter().map(|l| l.name.as_str());
    let mut names = b.fields.iter().map(|f| f.name.as_str()).chain(copies);
    if names.any(|n| n == PREFIX) {
        return Err(format!("{PREFIX} is kept for the fields a tenant adds"));
    }
    let of = |k: TenantFields| {
        m.blueprints
            .iter()
            .filter(move |b| b.tenant_fields == Some(k))
    };
    match b.tenant_fields {
        None => Ok(()),
        // Unread by default means read as an internal field: with none declared, nobody has been given that right.
        Some(TenantFields::Open) => {
            let internal = b.access.as_ref().is_some_and(|a| !a.internal.is_empty());
            if !internal {
                return Err(
                    "an entity tenants extend needs internal fields (access.internal)".into(),
                );
            }
            if of(TenantFields::Definitions).count() != 1 {
                return Err(
                    "an entity tenants extend needs one blueprint of definitions in the pack"
                        .into(),
                );
            }
            Ok(())
        }
        Some(TenantFields::Definitions) => {
            for (name, ty, fixed) in READ {
                let Some(f) = b.field(name).filter(|f| f.ty == ty) else {
                    return Err(format!("definitions need a field {name} of type {ty:?}"));
                };
                let listed = b.update.as_ref().and_then(|u| u.fields.as_ref());
                let open = listed.is_none_or(|l| l.contains(&f.name));
                let set = b
                    .commands
                    .values()
                    .any(|c| c.set.contains_key(name) || c.fields.contains(&f.name));
                if fixed && (open || set) {
                    return Err(format!("{name} is fixed at creation"));
                }
            }
            if options(b, "type") != BTreeSet::from(TYPES) {
                return Err(format!("type takes exactly {TYPES:?}"));
            }
            let opened: BTreeSet<&str> =
                of(TenantFields::Open).map(|b| b.entity.as_str()).collect();
            if options(b, "entity") != opened {
                return Err(format!(
                    "entity takes exactly the entities tenants extend: {opened:?}"
                ));
            }
            // A choice's values are read through its list: the list's own relation to them.
            let list = b.field("list_id").and_then(|f| f.single_ref());
            let list = list.and_then(|l| m.blueprint(l));
            if !list.is_some_and(|l| l.relations.get("values").is_some_and(|r| r.many)) {
                return Err("list_id needs a list with a relation values to many".into());
            }
            let code = b.field("code").and_then(|f| f.rules.format.as_deref());
            let key = ["tenant_id", "entity", "code"];
            if code != Some("name")
                || !b
                    .indexes
                    .iter()
                    .any(|i| i.unique && i.where_eq.is_empty() && i.columns == key)
            {
                return Err(
                    "code needs the name format and a unique index on tenant_id, entity, code"
                        .into(),
                );
            }
            Ok(())
        }
    }
}
