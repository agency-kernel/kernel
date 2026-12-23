//! Load checks of a message step's recipients (`to`, or the sets of `recipients`): every entity, field and role a set
//! names exists and holds what the set reads from it. A set reads no internal field (ADR 004: being messaged would tell
//! a person what the field says), but for the Party the step names itself (`to`, `field`): it tells that person of
//! their own part, as a report's reminder to its author.
use crate::Manifest;
use crate::model::{Blueprint, Fallback, FieldType, Notify, RecipientSet, Trigger};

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

fn set(m: &Manifest, b: &Blueprint, s: &RecipientSet) -> Result<(), String> {
    let entity = |e: &str| m.blueprint(e).ok_or_else(|| format!("unknown entity {e}"));
    match s {
        RecipientSet::Field(f) => typed(b, f, FieldType::Uuid),
        RecipientSet::GuardiansOf(f) => readable(b, f, FieldType::Uuid),
        RecipientSet::Related(r) => {
            let of = entity(&r.entity)?;
            readable(of, &r.by, FieldType::Uuid)?;
            readable(of, &r.party, FieldType::Uuid)?;
            if of.field(&r.by).and_then(|f| f.single_ref()) != Some(b.entity.as_str()) {
                return Err(format!(
                    "{} of {} does not reference {}",
                    r.by, r.entity, b.entity
                ));
            }
            for (f, values) in &r.where_in {
                readable(of, f, FieldType::Text)?;
                if values.is_empty() {
                    return Err(format!("where {f} lists no value"));
                }
            }
            Ok(())
        }
        RecipientSet::Staff(s) => {
            readable(b, &s.at, FieldType::Uuid)?;
            // An access attribute that follows the org tree's closure is what makes a field an org unit.
            let in_tree = b.access.iter().flat_map(|a| a.attrs.values());
            if !in_tree
                .into_iter()
                .any(|x| x.field == s.at && x.closure.is_some())
            {
                return Err(format!("{} does not reference an org unit", s.at));
            }
            if s.roles.is_empty() {
                return Err("staff lists no role".into());
            }
            let known = declared_roles(m);
            match s.roles.iter().find(|r| !known.contains(r)) {
                Some(r) => Err(format!("role {r} is not in {ROLE_ORDER}")),
                None => Ok(()),
            }
        }
        RecipientSet::Through(t) => {
            readable(b, &t.on, FieldType::Uuid)?;
            let of = b
                .field(&t.on)
                .and_then(|f| f.single_ref())
                .ok_or_else(|| format!("{} references no record", t.on))?;
            readable(entity(of)?, &t.field, FieldType::Uuid)
        }
    }
}

const ROLE_ORDER: &str = "access.role_order";

/// The roles of the agency, as the pack orders them.
fn declared_roles(m: &Manifest) -> Vec<String> {
    m.pack_config
        .get(ROLE_ORDER)
        .or_else(|| m.key(ROLE_ORDER).map(|k| &k.default))
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|r| r.as_str().map(String::from))
        .collect()
}

/// The recipients of one step on a record of `b`, run by `trigger` (`None`: a blueprint timer, whose module sends to
/// one Party, so its steps say `to`).
pub(crate) fn check(
    m: &Manifest,
    b: &Blueprint,
    n: &Notify,
    trigger: Option<&Trigger>,
) -> Result<(), String> {
    if n.except_actor {
        let timed = matches!(
            trigger,
            None | Some(Trigger::RelativeTime { .. } | Trigger::Schedule { .. })
        );
        if timed {
            return Err("except_actor: nobody acts when a time comes".into());
        }
        // Whom a fallback reaches is known at send time only, and it may be the actor.
        if n.fallback == Fallback::Guardian {
            return Err("except_actor with a guardian fallback: name guardians_of instead".into());
        }
    }
    match (&n.to, n.recipients.as_slice()) {
        (Some(to), []) => typed(b, to, FieldType::Uuid).map_err(|e| format!("to: {e}")),
        (None, []) => Err("names nobody: give to or recipients".into()),
        (Some(_), _) => Err("gives both to and recipients".into()),
        (None, _) if trigger.is_none() => Err("a timer's step says to, not recipients".into()),
        (None, all) => all
            .iter()
            .try_for_each(|s| set(m, b, s).map_err(|e| format!("recipients: {e}"))),
    }
}
