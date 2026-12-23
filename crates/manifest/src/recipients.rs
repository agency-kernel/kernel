//! Load checks of a message step's recipients (`to`, or the sets of `recipients`): every field a set names exists and
//! holds what the set reads from it. A set reads no internal field (ADR 004: being messaged would tell
//! a person what the field says), but for the Party the step names itself (`to`, `field`): it tells that person of
//! their own part, as a report's reminder to its author.
use crate::model::{Blueprint, FieldType, Notify, RecipientSet};

/// A field of `b` of type `ty`.
fn typed(b: &Blueprint, name: &str, ty: FieldType) -> Result<(), String> {
    let e = &b.entity;
    match b.field(name) {
        Some(f) if f.ty == ty => Ok(()),
        Some(f) => Err(format!("{name} of {e} is {:?}, not {ty:?}", f.ty)),
        None => Err(format!("{e} has no field {name}")),
    }
}

/// A field of `b` of type `ty`, not internal.
fn readable(b: &Blueprint, name: &str, ty: FieldType) -> Result<(), String> {
    typed(b, name, ty)?;
    let e = &b.entity;
    let internal = b.access.as_ref().map(|a| a.internal.as_slice());
    if internal.unwrap_or_default().iter().any(|i| i == name) {
        return Err(format!("{name} of {e} is internal"));
    }
    Ok(())
}

fn set(b: &Blueprint, s: &RecipientSet) -> Result<(), String> {
    match s {
        RecipientSet::Field(f) => typed(b, f, FieldType::Uuid),
        RecipientSet::GuardiansOf(f) => readable(b, f, FieldType::Uuid),
    }
}

/// The recipients of one step on a record of `b`. `sets` is whether `recipients` may be used here: a blueprint
/// timer's module sends to one Party, so its steps say `to`.
pub(crate) fn check(b: &Blueprint, n: &Notify, sets: bool) -> Result<(), String> {
    match (&n.to, n.recipients.as_slice()) {
        (Some(to), []) => typed(b, to, FieldType::Uuid).map_err(|e| format!("to: {e}")),
        (None, []) => Err("names nobody: give to or recipients".into()),
        (Some(_), _) => Err("gives both to and recipients".into()),
        (None, _) if !sets => Err("a timer's step says to, not recipients".into()),
        (None, all) => all
            .iter()
            .try_for_each(|s| set(b, s).map_err(|e| format!("recipients: {e}"))),
    }
}
