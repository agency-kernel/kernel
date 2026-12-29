//! What an erased person leaves in a record (ADR 048): `erase:` of a blueprint. For each way a record belongs to
//! someone, the fields that hold the person and what goes when they are erased; every other field is listed as staying.
//! A field nobody decided about does not load: no type says "personal", and a yes or no can be health data.
use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::{Blueprint, Field, FieldType, Manifest};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EraseDecl {
    /// Absent: no record of this entity belongs to a person the platform knows.
    #[serde(default)]
    pub of: Vec<EraseWay>,
    /// The fields no one's erasure empties. None when every way deletes: the record goes whole.
    #[serde(default)]
    pub stays: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EraseWay {
    /// The record belongs to the person that any of these holds.
    pub by: Vec<EraseBy>,
    /// What goes: null, or the empty value of a required text or json. Empty: the record names the person by id only.
    #[serde(default)]
    pub clear: Vec<String>,
    /// The record itself goes.
    #[serde(default)]
    pub delete: bool,
    /// The state the record takes at once, when the person's access closes: an offer nobody stands behind any more.
    #[serde(default)]
    pub to: Option<String>,
}

/// Where a record holds a person.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(
    untagged,
    expecting = "`by` takes a field, { issuer, subject } or { through, field }"
)]
pub enum EraseBy {
    /// A uuid field: the id of the person's record, or the actor they sign in as. Either one matches.
    Field(String),
    /// A login with no actor yet.
    Account(EraseAccount),
    /// The record that `through` references holds the person in its `field`.
    Through(EraseThrough),
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EraseAccount {
    pub issuer: String,
    pub subject: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EraseThrough {
    pub through: String,
    pub field: String,
}

impl EraseDecl {
    /// Whether the record is the file of the person `w` finds: they take all that anyone takes. Only with them go the
    /// fields the agency added and what staff typed in its commands.
    pub fn is_file_of(&self, w: &EraseWay) -> bool {
        let all = |o: &EraseWay| !o.delete && o.clear.iter().all(|f| w.clear.contains(f));
        w.delete || self.of.iter().all(all)
    }
}

const ID: &str = "id";
/// Set by the kernel on every write.
const VERSION: &str = "version";

/// Checks the block of `b`; the message names the field or the part that is wrong.
pub(crate) fn check(m: &Manifest, b: &Blueprint) -> Result<(), String> {
    let Some(e) = &b.erase else {
        return Err("missing: say what goes and what stays in an erase of a person".into());
    };
    let state = b.lifecycle.as_ref().map(|l| l.field.as_str());
    let silent = |f: &str| f == ID || f == VERSION || state == Some(f);
    let goes_whole = !e.of.is_empty() && e.of.iter().all(|w| w.delete);
    if goes_whole && !e.stays.is_empty() {
        return Err("stays: every way deletes the record, so no field stays".into());
    }
    // field -> whether it goes
    let mut said: BTreeMap<&str, bool> = BTreeMap::new();
    for f in &e.stays {
        if b.field(f).is_none() || silent(f) {
            return Err(format!("stays: {f} is no field to decide about"));
        }
        if said.insert(f, false).is_some() {
            return Err(format!("stays: {f} listed twice"));
        }
    }
    let unique: BTreeSet<&str> = (b.indexes.iter().filter(|i| i.unique))
        .flat_map(|i| {
            i.columns
                .iter()
                .map(|c| c.strip_suffix(" DESC").unwrap_or(c))
        })
        .collect();
    let mut holders = BTreeSet::new();
    for w in &e.of {
        if w.by.is_empty() {
            return Err("of: by names what holds the person".into());
        }
        for by in &w.by {
            holds(m, b, by)?;
            let key = format!("{by:?}");
            if !holders.insert(key) {
                return Err(format!("of: {by:?} listed twice"));
            }
        }
        if w.delete && !w.clear.is_empty() {
            return Err("of: delete takes the whole record, so clear is empty".into());
        }
        if let Some(to) = &w.to {
            let mut states = b.lifecycle.iter().flat_map(|l| &l.states);
            if w.delete || !states.any(|s| s.id == *to) {
                return Err(format!(
                    "of: to: {to} is no state a record that stays can take"
                ));
            }
            if w.by.iter().any(|h| !matches!(h, EraseBy::Field(_))) {
                return Err(format!(
                    "of: to: {to} is for a record that holds the person itself"
                ));
            }
        }
        let mut here = BTreeSet::new();
        for f in &w.clear {
            if !here.insert(f) {
                return Err(format!("clear: {f} listed twice"));
            }
            let field = b
                .field(f)
                .filter(|_| !silent(f))
                .ok_or_else(|| format!("clear: {f} is no field to decide about"))?;
            if said.insert(f, true) == Some(false) {
                return Err(format!("{f} both stays and goes"));
            }
            if !field.nullable && (!has_empty(field) || unique.contains(f.as_str())) {
                return Err(format!(
                    "clear: {f} is required and has no empty value two records may share"
                ));
            }
        }
    }
    if !e.of.is_empty() && !e.of.iter().any(|w| e.is_file_of(w)) {
        return Err(
            "of: no way takes all that the others take, so whose file it is stays unsaid".into(),
        );
    }
    // Emptying what holds the person would hide the record from the rest of the work.
    let held = e.of.iter().flat_map(|w| &w.by).flat_map(|by| match by {
        EraseBy::Field(f) => vec![f],
        EraseBy::Account(a) => vec![&a.issuer, &a.subject],
        EraseBy::Through(t) => vec![&t.through],
    });
    if let Some(f) = { held }.find(|f| said.get(f.as_str()) == Some(&true)) {
        return Err(format!("clear: {f} says whose the record is"));
    }
    // A reference to a person's record is one more way the record belongs to someone.
    let named = |f: &str| {
        let mut by = e.of.iter().flat_map(|w| &w.by);
        by.any(|by| matches!(by, EraseBy::Field(x) if x == f))
    };
    let missed = b.fields.iter().find(|f| {
        let to = f.single_ref().and_then(|e| entity(m, e));
        to.is_some_and(is_person) && !named(&f.name)
    });
    if let Some(f) = missed {
        return Err(format!(
            "of: {} holds a person and no `by` names it",
            f.name
        ));
    }
    if goes_whole {
        return Ok(());
    }
    let open = b.fields.iter().map(|f| f.name.as_str());
    let open: Vec<_> = open
        .filter(|f| !silent(f) && !said.contains_key(f))
        .collect();
    match open.is_empty() {
        true => Ok(()),
        false => Err(format!("nobody decided about {}", open.join(", "))),
    }
}

/// A blueprint's text with every field it adds listed under `stays` and none it lost, for a test that edits the fields.
#[doc(hidden)]
pub fn decided(text: &str) -> String {
    use serde_yaml_ng::{Mapping, Value};
    let Ok(b) = serde_yaml_ng::from_str::<Mapping>(text) else {
        return text.to_string();
    };
    let names = |v: Option<&Value>| -> Vec<Value> {
        let l = v.and_then(Value::as_sequence).into_iter().flatten();
        l.filter_map(|f| f.get("name").cloned()).collect()
    };
    let fields = names(b.get("fields"));
    let state = b.get("lifecycle").and_then(|l| l.get("field"));
    let silent = |f: &Value| f == ID || f == VERSION || Some(f) == state;
    let mut erase = b.get("erase").cloned();
    let mut said = vec![];
    let ways = erase
        .as_ref()
        .and_then(|e| e.get("of"))
        .and_then(Value::as_sequence);
    let gone = |w: &Value| w.get("delete") == Some(&Value::Bool(true));
    if ways.is_some_and(|w| !w.is_empty() && w.iter().all(gone)) {
        return text.to_string();
    }
    let ways = erase.as_mut().and_then(|e| e.get_mut("of"));
    for w in ways.and_then(Value::as_sequence_mut).into_iter().flatten() {
        if let Some(c) = w.get_mut("clear").and_then(Value::as_sequence_mut) {
            c.retain(|f| fields.contains(f));
            said.extend(c.clone());
        }
    }
    let stays = fields.iter().filter(|f| !silent(f) && !said.contains(f));
    let stays = Value::Sequence(stays.cloned().collect());
    let mut block = match erase {
        Some(Value::Mapping(m)) => m,
        _ => Mapping::new(),
    };
    block.insert("stays".into(), stays);
    // A reference it adds to a person's record is one more way the record belongs to someone; nothing goes by it.
    let ways = block
        .entry("of".into())
        .or_insert_with(|| Value::Sequence(vec![]));
    let known: Vec<Value> = (ways.as_sequence().into_iter().flatten())
        .filter_map(|w| w.get("by")?.as_sequence().cloned())
        .flatten()
        .collect();
    let all = b.get("fields").and_then(Value::as_sequence);
    let people = all.into_iter().flatten().filter(|f| {
        let of = |k: &str| f.get(k).and_then(Value::as_str);
        let to = of("ref").and_then(|e| entity(crate::tutoring(), e));
        of("type") == Some("uuid") && to.is_some_and(is_person)
    });
    for name in people.filter_map(|f| f.get("name")) {
        if let (false, Some(w)) = (known.contains(name), ways.as_sequence_mut()) {
            let by = ("by".into(), Value::Sequence(vec![name.clone()]));
            w.push(Value::Mapping(Mapping::from_iter([by])));
        }
    }
    // The block of the text goes: its key and every line under it.
    let mut own = false;
    let kept = text.split_inclusive('\n').filter(|l| {
        own = l.starts_with("erase:") || (own && l.starts_with([' ', '#']));
        !own
    });
    let mut out: String = kept.collect();
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str("erase: ");
    out.push_str(&serde_json::to_string(&block).unwrap_or_default());
    out.push('\n');
    out
}

fn entity<'m>(m: &'m Manifest, name: &str) -> Option<&'m Blueprint> {
    m.blueprints.iter().find(|b| b.entity == name)
}

/// Whether the entity's records are people: its own id says whose the record is.
fn is_person(b: &Blueprint) -> bool {
    let mut by = b.erase.iter().flat_map(|e| &e.of).flat_map(|w| &w.by);
    by.any(|by| matches!(by, EraseBy::Field(f) if f == ID))
}

fn holds(m: &Manifest, b: &Blueprint, by: &EraseBy) -> Result<(), String> {
    let is = |b: &Blueprint, f: &str, ty: FieldType| b.field(f).is_some_and(|x| x.ty == ty);
    // An id with no `ref` may be an actor's; one that leads to a site or a list value never is.
    let id = |b: &Blueprint, f: &str| {
        let to = b.field(f).and_then(Field::single_ref);
        is(b, f, FieldType::Uuid) && to.is_none_or(|e| entity(m, e).is_some_and(is_person))
    };
    let ok = match by {
        EraseBy::Field(f) => id(b, f),
        EraseBy::Account(a) => {
            is(b, &a.issuer, FieldType::Text) && is(b, &a.subject, FieldType::Text)
        }
        EraseBy::Through(t) => {
            let to = b.field(&t.through).and_then(|f| f.single_ref());
            let to = to.and_then(|e| entity(m, e));
            to.is_some_and(|x| id(x, &t.field))
        }
    };
    match ok {
        true => Ok(()),
        false => Err(format!("of: {by:?} cannot hold a person")),
    }
}

/// Whether a required field has an empty value: a free text, or json with a declared default.
fn has_empty(f: &Field) -> bool {
    match f.ty {
        FieldType::Text => f.rules.options.is_empty() && f.rules.value_labels.is_empty(),
        FieldType::Json => f.default.is_some(),
        _ => false,
    }
}
