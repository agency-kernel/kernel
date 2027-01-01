//! Load checks of a message step's recipients (`to`, or the sets of `recipients`): every entity, field and role a set
//! names exists and holds what the set reads from it. A set reads no internal field (ADR 004: being messaged would tell
//! a person what the field says), but for the Party the step names itself (`to`, `field`): it tells that person of
//! their own part, as a report's reminder to its author. A `staff` set may leave out whom an internal field names: the author of a report,
//! from what tells the staff about it.
use std::collections::{BTreeMap, BTreeSet};

use crate::Manifest;
use crate::model::{
    AlreadyDone, Blueprint, Fallback, FieldType, Holds, Honours, IndexDecl, KeyDecl, KeyType,
    Notify, PersonIs, PersonNames, RecipientSet, RelationDecl, RowIs, TemplateDecl, Trigger,
    VarType,
};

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

/// Whether an access attribute that follows the org tree's closure reads this field: it holds an org unit.
fn in_tree(b: &Blueprint, name: &str) -> bool {
    let mut attrs = b.access.iter().flat_map(|a| a.attrs.values());
    attrs.any(|x| x.field == name && x.closure.is_some())
}

/// A field that names a person holds their user id, which no table declares (`ref`). A record's own id, a reference
/// (one to the people's own directory too: its id is not their user id) or an org unit's would leave nobody out, in
/// silence.
fn person(b: &Blueprint, name: &str) -> Result<(), String> {
    typed(b, name, FieldType::Uuid)?;
    let refers = b.field(name).is_some_and(|f| f.ref_to.is_some());
    if refers || name == "id" || in_tree(b, name) {
        return Err(format!("{name} of {} names no person", b.entity));
    }
    Ok(())
}

/// Whom a set leaves out: people the step's own record names, in fields it shows.
fn except(b: &Blueprint, fields: &[String]) -> Result<(), String> {
    let shown = |f: &String| person(b, f).and_then(|()| readable(b, f, FieldType::Uuid));
    let each = |f: &String| shown(f).map_err(|e| format!("except: {e}"));
    fields.iter().try_for_each(each)
}

/// Whether a set leaves out people its step's record names.
fn leaves_out(s: &RecipientSet) -> bool {
    match s {
        RecipientSet::Related(r) => !r.except.is_empty(),
        RecipientSet::FamilyOf(f) => !f.except.is_empty(),
        RecipientSet::Staff(s) => !s.except.is_empty(),
        RecipientSet::Field(_) | RecipientSet::GuardiansOf(_) | RecipientSet::Through(_) => false,
    }
}

/// The rows of `of` that reference a record of `b` by `by` and hold these values.
fn rows_of(
    b: &Blueprint,
    of: &Blueprint,
    by: &str,
    where_in: &BTreeMap<String, Vec<String>>,
) -> Result<(), String> {
    readable(of, by, FieldType::Uuid)?;
    let field = of.field(by).and_then(|f| f.single_ref());
    let relation = |r: &RelationDecl| r.on == by && !r.many && r.to == "id" && r.entity == b.entity;
    if field != Some(b.entity.as_str()) && !of.relations.values().any(relation) {
        return Err(format!(
            "{by} of {} does not reference {}",
            of.entity, b.entity
        ));
    }
    for (f, values) in where_in {
        readable(of, f, FieldType::Text)?;
        if values.is_empty() {
            return Err(format!("where {f} lists no value"));
        }
    }
    Ok(())
}

/// Who already did what the message asks. A value the field's options or states do not have would leave nobody out, in
/// silence.
fn unless(m: &Manifest, b: &Blueprint, d: &AlreadyDone) -> Result<(), String> {
    let of = (m.blueprint(&d.entity)).ok_or_else(|| format!("unknown entity {}", d.entity))?;
    if let Some(p) = &d.party {
        typed(of, p, FieldType::Uuid)?;
    }
    rows_of(b, of, &d.by, &d.where_in)?;
    if d.where_in.is_empty() {
        return Err("where names no field".into());
    }
    known_values(of, &d.where_in)
}

/// The values are among the options or the states of their fields.
fn known_values(of: &Blueprint, where_in: &BTreeMap<String, Vec<String>>) -> Result<(), String> {
    for (f, values) in where_in {
        let state = of.lifecycle.as_ref().filter(|lc| lc.field == *f);
        let known = |v: &&String| match state {
            Some(lc) => lc.has_state(v),
            None => (of.field(f)).is_some_and(|x| x.rules.options.contains(v)),
        };
        if let Some(v) = values.iter().find(|v| !known(v)) {
            return Err(format!("{v} is no value of {f}"));
        }
    }
    Ok(())
}

/// A row a message depends on. A message sent, or not sent, tells what the row holds: no field of it is internal, but
/// the one that names the person it is for.
fn row_is(m: &Manifest, b: &Blueprint, r: &RowIs) -> Result<(), String> {
    let of = (m.blueprint(&r.entity)).ok_or_else(|| format!("unknown entity {}", r.entity))?;
    if let Some(p) = &r.party {
        typed(of, p, FieldType::Uuid)?;
    }
    if r.where_is.is_empty() {
        return Err("where names no field".into());
    }
    let mut lists = BTreeMap::new();
    for (f, holds) in &r.where_is {
        match holds {
            Holds::OneOf(v) => {
                lists.insert(f.clone(), v.clone());
            }
            Holds::Set(_) => {
                let field = of.field(f);
                let field = field.ok_or_else(|| format!("{} has no field {f}", of.entity))?;
                readable(of, f, field.ty)?;
                if !field.nullable {
                    return Err(format!("{f} of {} always has a value", of.entity));
                }
            }
        }
    }
    rows_of(b, of, &r.by, &lists)?;
    // It is asked for every message, each time one is tried: by its record, or by the person.
    let first = |i: &IndexDecl| {
        let c = i.columns.get(1);
        i.where_eq.is_empty() && (c == Some(&r.by) || (c.is_some() && c == r.party.as_ref()))
    };
    if !of.indexes.iter().any(first) {
        return Err(format!(
            "no index of {} starts with tenant_id and {} or the party",
            of.entity, r.by
        ));
    }
    known_values(of, &lists)
}

/// A settings record: its `party` a uuid field, its `field` a bool with a declared default, which holds for a person
/// with no row.
pub(crate) fn honours(m: &Manifest, h: &Honours) -> Result<(), String> {
    let of = (m.blueprint(&h.entity)).ok_or_else(|| format!("unknown entity {}", h.entity))?;
    typed(of, &h.party, FieldType::Uuid)?;
    typed(of, &h.field, FieldType::Bool)?;
    match of.field(&h.field).and_then(|f| f.default.as_ref()) {
        Some(serde_yaml_ng::Value::Bool(_)) => Ok(()),
        _ => Err(format!(
            "{} of {} has no true or false default",
            h.field, h.entity
        )),
    }
}

fn set(m: &Manifest, b: &Blueprint, s: &RecipientSet) -> Result<(), String> {
    let entity = |e: &str| m.blueprint(e).ok_or_else(|| format!("unknown entity {e}"));
    match s {
        RecipientSet::Field(f) => typed(b, f, FieldType::Uuid),
        RecipientSet::GuardiansOf(f) => readable(b, f, FieldType::Uuid),
        RecipientSet::FamilyOf(f) => {
            readable(b, &f.party, FieldType::Uuid)?;
            except(b, &f.except)
        }
        RecipientSet::Related(r) => {
            let of = entity(&r.entity)?;
            readable(of, &r.party, FieldType::Uuid)?;
            rows_of(b, of, &r.by, &r.where_in)?;
            except(b, &r.except)?;
            r.person.as_ref().map_or(Ok(()), |p| {
                person_is(entity(&p.entity)?, p).map_err(|e| format!("person: {e}"))
            })
        }
        RecipientSet::Staff(s) => {
            readable(b, &s.at, FieldType::Uuid)?;
            if !in_tree(b, &s.at) {
                return Err(format!("{} does not reference an org unit", s.at));
            }
            let from_key = match &s.roles_key {
                Some(_) if !s.roles.is_empty() => {
                    return Err("staff takes roles or roles_key, not both".into());
                }
                Some(k) => match m.key(k) {
                    Some(d) if d.ty == KeyType::TextList => d.allowed.clone(),
                    _ => return Err(format!("staff: roles_key {k} is no text_list setting")),
                },
                None => s.roles.clone(),
            };
            if from_key.is_empty() {
                return Err("staff lists no role".into());
            }
            // Internal or not: only the person left out could notice. Name one who knows already (the author of a
            // report), not the subject of what colleagues are told. A shadow run keeps whom it would reach, and the
            // history leaves that list out for every reader.
            let named = |f: &String| person(b, f).map_err(|e| format!("except: {e}"));
            s.except.iter().try_for_each(named)?;
            let known = declared_roles(m);
            match from_key.iter().find(|r| !known.contains(r)) {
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

/// The fields asked of a Party's own record are closed lists it shows, and the values are among their options: a value
/// nobody can hold would leave everyone out in silence.
fn person_is(of: &Blueprint, p: &PersonIs) -> Result<(), String> {
    readable(of, &p.by, FieldType::Uuid)?;
    if p.where_in.is_empty() {
        return Err("where names no field".into());
    }
    for (name, values) in &p.where_in {
        let field = of.field(name);
        let list = field.is_some_and(|f| f.ty == FieldType::Json && f.rules.multiple);
        let ty = if list {
            FieldType::Json
        } else {
            FieldType::Text
        };
        readable(of, name, ty)?;
        let options = field
            .map(|f| f.rules.options.as_slice())
            .unwrap_or_default();
        let none = values.is_empty();
        if none {
            return Err(format!("where {name} gives no value"));
        }
        if let Some(v) = values.iter().find(|v| !options.contains(v)) {
            return Err(format!("{v} is no option of {name}"));
        }
    }
    Ok(())
}

const ROLE_ORDER: &str = "access.role_order";

/// The roles of the agency, as the pack orders them.
pub(crate) fn declared_roles(m: &Manifest) -> Vec<String> {
    texts(m, ROLE_ORDER)
}

/// The roles whose memberships may list children.
pub(crate) fn children_roles(m: &Manifest) -> Vec<String> {
    texts(m, "access.children_roles")
}

fn texts(m: &Manifest, key: &str) -> Vec<String> {
    m.pack_config
        .get(key)
        .or_else(|| m.key(key).map(|k| &k.default))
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
    // Whom a fallback reaches is known at send time only, and it may be someone left out.
    if n.fallback == Fallback::Guardian && n.recipients.iter().any(leaves_out) {
        return Err("except with a guardian fallback: name guardians_of instead".into());
    }
    if n.once && trigger.is_none() {
        return Err("once is for an automation's step".into());
    }
    if !n.unless.is_empty() {
        if trigger.is_none() {
            return Err("unless is for an automation's step".into());
        }
        // Whom it reaches is known at send time only, and they may have done it.
        if matches!(n.fallback, Fallback::Guardian) {
            return Err("unless with a guardian fallback: name guardians_of instead".into());
        }
        let each = |d| unless(m, b, d).map_err(|e| format!("unless: {e}"));
        n.unless.iter().try_for_each(each)?;
    }
    for r in n.still.some.iter().chain(&n.still.none) {
        row_is(m, b, r).map_err(|e| format!("still: {e}"))?;
    }
    if let Some(h) = &n.honours {
        if trigger.is_none() {
            return Err("honours is for an automation's step".into());
        }
        // A guardian reached instead is somebody else, whose own choice is not the one read.
        if matches!(n.fallback, Fallback::Guardian) {
            return Err("honours with a guardian fallback: name guardians_of instead".into());
        }
        honours(m, h).map_err(|e| format!("honours: {e}"))?;
    }
    match &n.reply_to {
        None => {}
        // Everyone the message reaches learns the address, so an internal Party is refused here.
        Some(RecipientSet::Field(f)) => {
            readable(b, f, FieldType::Uuid).map_err(|e| format!("reply_to: {e}"))?;
        }
        Some(s @ RecipientSet::Through(_)) => set(m, b, s).map_err(|e| format!("reply_to: {e}"))?,
        Some(_) => return Err("reply_to names one person: a field or through".into()),
    }
    due(b, n)?;
    address(b, n).map_err(|e| format!("address: {e}"))?;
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

/// When a step's message is still worth sending: states of its record, and one of its times.
fn due(b: &Blueprint, n: &Notify) -> Result<(), String> {
    let known = |s: &String| b.lifecycle.as_ref().is_some_and(|lc| lc.has_state(s));
    if let Some(s) = n.while_in.iter().find(|s| !known(s)) {
        return Err(format!("while_in: {s} is no state of {}", b.entity));
    }
    if let Some(end) = &n.until {
        typed(b, end, FieldType::Timestamp).map_err(|e| format!("until: {e}"))?;
    }
    Ok(())
}

/// A step's `address` is an email address its record shows, for one person the record names: no set of people and no
/// guardian ever gets a message sent to somebody else's address.
fn address(b: &Blueprint, n: &Notify) -> Result<(), String> {
    let Some(f) = &n.address else {
        return Ok(());
    };
    readable(b, f, FieldType::Text)?;
    let email = |d: &crate::Field| d.rules.format.as_deref() == Some("email") && !d.rules.multiple;
    if !b.field(f).is_some_and(email) {
        return Err(format!("{f} of {} is not one email address", b.entity));
    }
    if !n.also.is_empty() {
        return Err("an email address on other channels (`also`)".into());
    }
    if n.channel != "email" {
        return Err(format!("an email address on the channel {}", n.channel));
    }
    let one = n.to.is_some() || matches!(n.recipients.as_slice(), [RecipientSet::Field(_)]);
    if !one || n.fallback != Fallback::None {
        return Err("reaches the one person of a field, with no fallback".into());
    }
    Ok(())
}

/// `person_names` names a declared entity with a display; its word for someone not named is a label.
pub(crate) fn person_names(m: &Manifest, p: &PersonNames) -> Result<(), String> {
    match m.blueprint(&p.entity) {
        None => return Err(format!("unknown entity {}", p.entity)),
        Some(b) if b.display.is_none() => return Err(format!("{} has no display", p.entity)),
        Some(_) => {}
    }
    match m.label_in(&p.unknown, None) {
        Some(w) if !w.trim().is_empty() => Ok(()),
        _ => Err(format!("{} has no text", p.unknown)),
    }
}

/// The step's `names` fill text variables of its template that its payload does not, each with a label of its record
/// that holds a person's display.
pub(crate) fn names(
    m: &Manifest,
    b: &Blueprint,
    t: &TemplateDecl,
    n: &Notify,
) -> Result<(), String> {
    if n.names.is_empty() {
        return Ok(());
    }
    let person = (m.messaging.person_names.as_ref())
        .map(|p| p.entity.as_str())
        .ok_or("names: messaging.yaml declares no person_names")?;
    let rm = &b.read_model;
    let labels = rm.labels.iter().filter(|l| l.field.is_none());
    let labels = labels.filter_map(|l| Some((&l.name, b.field(&l.of)?.single_ref()?)));
    let lookups = rm.lookups.iter().filter(|l| l.field.is_none());
    let lookups = lookups.map(|l| (&l.name, l.entity.as_str()));
    let people: Vec<&String> = labels
        .chain(lookups)
        .filter_map(|(name, of)| (of == person).then_some(name))
        .collect();
    for (var, label) in &n.names {
        if n.payload.contains_key(var) {
            return Err(format!("{var} is in both payload and names"));
        }
        if t.variables.get(var) != Some(&VarType::Text) {
            return Err(format!(
                "names {var} is no text variable of template {}",
                t.key
            ));
        }
        if !people.contains(&label) {
            return Err(format!(
                "names {var}: {label} is no label of {} that names a person",
                b.entity
            ));
        }
    }
    Ok(())
}

/// The formats whose values are one plain line with no hidden character. `email` is not one: it refuses only spaces and
/// `@`.
const PLAIN: [&str; 4] = ["code", "https", "phone", "short_line"];

/// The step's `settings` fill text variables of its template that nothing else does.
pub(crate) fn settings(m: &Manifest, t: &TemplateDecl, n: &Notify) -> Result<(), String> {
    for (var, key) in &n.settings {
        if n.payload.contains_key(var) || n.names.contains_key(var) {
            return Err(format!("{var} is in settings and in payload or names"));
        }
        if t.variables.get(var) != Some(&VarType::Text) {
            return Err(format!(
                "settings {var} is no text variable of template {}",
                t.key
            ));
        }
        // Everyone the message reaches reads the value: only what a format holds to one plain value.
        let plain = |f: &String| PLAIN.contains(&f.as_str());
        let shown = |d: &KeyDecl| d.ty == KeyType::Text && d.format.as_ref().is_some_and(plain);
        if !m.key(key).is_some_and(shown) {
            return Err(format!(
                "settings {var}: {key} is no text setting with one of the formats {}",
                PLAIN.join(", ")
            ));
        }
        if m.key(key).is_some_and(|d| d.secret) {
            return Err(format!("settings {var}: {key} is secret"));
        }
    }
    Ok(())
}

/// The step's `link` and its template's `link` variable come together, and the page and argument are plain names.
pub(crate) fn link(b: &Blueprint, t: &TemplateDecl, n: &Notify) -> Result<(), String> {
    let plain = |s: &str| {
        s.starts_with(|c: char| c.is_ascii_lowercase())
            && s.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._-".contains(c))
    };
    if let Some(l) = &n.link {
        let mut args: Vec<&String> = vec![&l.arg];
        args.extend(l.agency.iter().chain(l.fields.keys()));
        let names = args.iter().copied().chain([&l.page]);
        if let Some(bad) = names.into_iter().find(|s| !plain(s)) {
            return Err(format!("link {bad:?} is not a page or argument name"));
        }
        if args.iter().collect::<BTreeSet<_>>().len() != args.len() {
            return Err("link gives one argument twice".into());
        }
        // Only a step with an address reads its record when it sends, and no inbox shows its message.
        if !l.fields.is_empty() && n.address.is_none() {
            return Err("link shows fields: the step needs an address".into());
        }
        for f in l.fields.values() {
            readable(b, f, FieldType::Int).map_err(|e| format!("link: {e}"))?;
            if b.field(f).is_some_and(|d| d.nullable) {
                return Err(format!("link: {f} of {} may be empty", b.entity));
            }
        }
    }
    let vars = t.variables.values().filter(|v| **v == VarType::Link);
    match (vars.count(), &n.link) {
        (0, None) | (1, Some(_)) => Ok(()),
        (0, Some(_)) => Err(format!("template {} has no link variable", t.key)),
        (1, None) => Err(format!("template {} needs the step's link", t.key)),
        _ => Err(format!("template {} has more than one link", t.key)),
    }
}
