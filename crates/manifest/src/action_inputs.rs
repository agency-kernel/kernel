//! Inputs an automation's command action gives (lesson C54): commands declare typed inputs (`inputs:`), and an
//! automation that runs one gives them as scalars in its config. Checked at load: every input given is declared,
//! every required one is given (one of two answers too), each value reads as its declared type and is one of its options. Conditional
//! requirements (`required_when`) and length bounds are checked by the kernel when the command runs.
use std::collections::BTreeMap;

use crate::model::{CommandDecl, FieldType, InputDecl};

/// Does `v` read as a value of `ty`?
pub fn input_reads_as(ty: FieldType, v: &str) -> bool {
    match ty {
        FieldType::Text | FieldType::Json => true,
        FieldType::Int => v.parse::<i64>().is_ok(),
        // Refused as a command input at load (x-decimal-field, part A).
        FieldType::Decimal => false,
        // A file comes only through the files port (ADR 031), never as a command input.
        FieldType::File => false,
        FieldType::Bool => v.parse::<bool>().is_ok(),
        FieldType::Uuid => v.len() == 36 && v.chars().all(|c| c.is_ascii_hexdigit() || c == '-'),
        FieldType::Timestamp => chrono::DateTime::parse_from_rfc3339(v).is_ok(),
        FieldType::Date => v.parse::<chrono::NaiveDate>().is_ok(),
    }
}

/// The first problem with the values of `given` for `cmd`, if any; an input left out is not one (a cascade's fixed
/// inputs are only part of what its command gets).
pub fn check_given(cmd: &CommandDecl, given: &BTreeMap<String, String>) -> Result<(), String> {
    for (name, v) in given {
        let Some(i) = cmd.inputs.iter().find(|i| &i.name == name) else {
            return Err(format!("input {name} is not declared by the command"));
        };
        if !input_reads_as(i.ty, v) {
            return Err(format!("input {name}: {v:?} is not a {:?}", i.ty));
        }
        if !i.options.is_empty() && !i.options.contains(v) {
            return Err(format!("input {name}: {v:?} is not one of its options"));
        }
    }
    Ok(())
}

/// Must `i` be given, when `given` tells which inputs are? One of two answers (`required_when: "inputs.b == null"`) is
/// required while the other is not given; any other condition is decided when the command runs.
pub(crate) fn needed(i: &InputDecl, given: impl Fn(&str) -> bool) -> bool {
    let other = i.required_when.as_deref().and_then(|w| {
        let name = w.trim().strip_prefix("inputs.")?;
        name.strip_suffix("== null").map(str::trim)
    });
    (i.required || other.is_some_and(|o| !given(o))) && !given(&i.name)
}

/// The first problem with `given` for `cmd`, if any.
pub fn check(cmd: &CommandDecl, given: &BTreeMap<String, String>) -> Result<(), String> {
    check_given(cmd, given)?;
    if let Some(i) = cmd
        .inputs
        .iter()
        .find(|i| needed(i, |n| given.contains_key(n)))
    {
        return Err(format!("input {} is required", i.name));
    }
    Ok(())
}
