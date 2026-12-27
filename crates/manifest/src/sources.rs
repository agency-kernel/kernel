//! `source:` of a reference field (ADR 035): which records of its target may be chosen, given the record that holds it.
//! The kernel checks it on every write (`kernel::sources`) and `/v1/meta` serves it, so a form never repeats it.
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::model::{Blueprint, Field, FieldType, JsonSchema, Manifest};

/// `on:` of a dependency read from the caller's roles instead of a field of the record.
pub const ROLES: &str = "$roles";

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceDecl {
    /// Suggestions from an outside lookup for a text field (decision 9), instead of records. The text is what is saved
    /// and typing freely is always allowed, so nothing is checked on a write; only `fill` goes with it.
    pub connector: Option<Connector>,
    /// States of the target that may be chosen anew. A record keeps an id it already holds, whatever its state.
    /// Empty: any state.
    #[serde(default)]
    pub live: Vec<String>,
    /// The nullable uuid field of this record that names the record it is generated from: a row created with it set
    /// takes that record's values, so `live` is not asked of them. A later change of the row is asked as any other.
    /// Only on a blueprint whose rows its module alone creates: a caller who could set the field would skip `live`.
    pub generated_by: Option<String>,
    /// Each narrows the targets by a value of the record as stored; all must hold.
    #[serde(default)]
    pub depends: Vec<DependsDecl>,
    /// The read-model label column of this reference holding the target's code, the value a condition compares. The
    /// code is a text field of the target that no update or command writes, so it never changes.
    pub code: Option<String>,
    /// The fields of this record a choice writes, copied from the target once, when it is chosen.
    #[serde(default)]
    pub fill: Vec<crate::FillDecl>,
    /// How a picker searches. Presentation: it changes what is offered, never what is accepted.
    pub search: Option<SearchDecl>,
    /// A text field of this record for a choice that is not in the list (decision 7): the picker offers "Other", the
    /// reference stays empty and the words go there. A record never holds both.
    pub other: Option<String>,
    /// The picker chooses the only option left once the fields it depends on are set. Presentation.
    #[serde(default)]
    pub auto_select: bool,
}

/// The outside lookups a field may name (`kernel_api::LookupKind`, `POST /v1/lookups/{kind}`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Connector {
    Address,
    Town,
}

/// What a suggestion holds beside its label (`kernel_api::Suggestion`): the fields a `fill` may read.
pub const SUGGESTED: [&str; 3] = ["street", "postcode", "town"];

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DependsDecl {
    /// A text or uuid field of this record, a multiple one (any of its values will do), or [`ROLES`].
    pub on: String,
    /// The field of the target compared with it: equal to it, or a list holding it.
    #[serde(rename = "match")]
    pub match_field: String,
    /// The values of `match` each value of `on` allows; a value with no line allows nothing. Required for `$roles`.
    #[serde(default)]
    pub map: BTreeMap<String, Vec<String>>,
    /// A target whose `match` is empty passes too ("none set: any").
    #[serde(default)]
    pub or_empty: bool,
    /// What an empty `on` allows.
    #[serde(default)]
    pub when_empty: WhenEmpty,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WhenEmpty {
    /// No choice until it is set.
    #[default]
    None,
    /// Every target the other conditions allow.
    Any,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SearchDecl {
    /// Among the target's `list.search`. Empty: all of them.
    #[serde(default)]
    pub fields: Vec<String>,
    /// Characters typed before the picker searches.
    #[serde(default)]
    pub min_length: u8,
    /// Options read at once; the list's own maximum still applies.
    pub page_size: Option<u16>,
    /// Among the target's `list.sort`.
    pub sort: Option<String>,
    /// A template over the target's fields. Default: its display.
    pub label: Option<String>,
    /// A `languages` json field of the target: its text in the reader's language is shown instead of the label.
    pub labels: Option<String>,
}

pub(crate) fn internal(b: &Blueprint, f: &str) -> bool {
    b.access
        .as_ref()
        .is_some_and(|a| a.internal.iter().any(|x| x == f))
}

/// Does no update and no command write `f`?
pub(crate) fn fixed(b: &Blueprint, f: &str) -> bool {
    let closed = b
        .update
        .as_ref()
        .and_then(|u| u.fields.as_ref())
        .is_some_and(|fs| !fs.iter().any(|x| x == f));
    closed
        && b.commands
            .values()
            .all(|c| !c.fields.iter().any(|x| x == f) && !c.set.contains_key(f))
}

/// Every value of `vs` is one of the field's closed list (when it has one).
pub(crate) fn listed<'a>(
    f: &Field,
    mut vs: impl Iterator<Item = &'a String>,
) -> Option<&'a String> {
    if f.rules.options.is_empty() {
        return None;
    }
    vs.find(|v| !f.rules.options.contains(v))
}

/// Checks every `source` of `b`; the message names the field and what is wrong.
pub(crate) fn check(m: &Manifest, b: &Blueprint) -> Result<(), String> {
    let mut filled = BTreeSet::new();
    for f in &b.fields {
        if let Some(s) = &f.source {
            one(m, b, f, s, &mut filled).map_err(|e| format!("{}: source {e}", f.name))?;
        }
    }
    loops(b)
}

fn one<'a>(
    m: &Manifest,
    b: &'a Blueprint,
    f: &'a Field,
    s: &'a SourceDecl,
    filled: &mut BTreeSet<&'a str>,
) -> Result<(), String> {
    if s.connector.is_some() {
        let alone = SourceDecl {
            connector: s.connector,
            fill: s.fill.clone(),
            ..Default::default()
        };
        if *s != alone {
            return Err("connector: only fill goes with it".into());
        }
        if f.ty != FieldType::Text || f.ref_to.is_some() || !f.rules.options.is_empty() {
            return Err("connector: needs a free text field".into());
        }
        return crate::sources_fill::check_connector(b, f, &s.fill, filled);
    }
    let target = f
        .single_ref()
        .or(f.ref_list())
        .ok_or("needs a reference (ref)")?;
    let Some(tb) = m.blueprints.iter().find(|x| x.entity == target) else {
        return Ok(()); // the ref check names an unknown target
    };
    if let Some(g) = &s.generated_by {
        let named = b.fields.iter().find(|x| x.name == *g);
        if !named.is_some_and(|x| x.nullable && matches!(x.ty, FieldType::Uuid)) {
            return Err(format!("generated_by: {g} is not a nullable uuid field"));
        }
        if s.live.is_empty() {
            return Err("generated_by: nothing to lift without live".into());
        }
        if !b.create.as_ref().is_some_and(|c| c.module_only) {
            return Err("generated_by: needs `create: { module_only: true }`".into());
        }
    }
    if !s.live.is_empty() {
        let lc = tb
            .lifecycle
            .as_ref()
            .ok_or_else(|| format!("live: {target} has no lifecycle"))?;
        if let Some(x) = s.live.iter().find(|x| !lc.has_state(x)) {
            return Err(format!("live: {x} is not a state of {target}"));
        }
        if !tb.list.filter.contains(&lc.field) {
            return Err(format!(
                "live: {} is not in the list.filter of {target}",
                lc.field
            ));
        }
    }
    for d in &s.depends {
        depends(b, tb, f, d).map_err(|e| format!("depends on {}: {e}", d.on))?;
    }
    crate::sources_fill::check(b, tb, f, &s.fill, filled)?;
    if let Some(o) = &s.other {
        let of = b.field(o).filter(|x| {
            x.ty == FieldType::Text && x.nullable && x.rules.options.is_empty() && !internal(b, o)
        });
        if f.single_ref().is_none() || of.is_none() {
            return Err(format!(
                "other: {o} is not a nullable free text of this record, for a single reference"
            ));
        }
        // Choosing "Other" sends both.
        if crate::sources_fill::writable(b, &f.name) && !crate::sources_fill::writable(b, o) {
            return Err(format!("other: {o} is a field no one writes"));
        }
    }
    if let Some(c) = &s.code {
        let of = b
            .read_model
            .labels
            .iter()
            .find(|l| &l.name == c && l.of == f.name)
            .and_then(|l| l.field.as_deref())
            .ok_or_else(|| format!("code: {c} is not a label of this field copying one field"))?;
        if tb.field(of).is_none_or(|x| x.ty != FieldType::Text) || !fixed(tb, of) {
            return Err(format!(
                "code: {target}.{of} must be a text field no update or command writes"
            ));
        }
    }
    if let Some(q) = &s.search {
        if let Some(x) = q.fields.iter().find(|x| !tb.list.search.contains(x)) {
            return Err(format!("search: {x} is not in the list.search of {target}"));
        }
        if q.sort.as_ref().is_some_and(|x| !tb.list.sort.contains(x)) {
            return Err(format!("search: sort is not in the list.sort of {target}"));
        }
        if q.page_size == Some(0) {
            return Err("search: page_size is at least 1".into());
        }
        for x in q.label.iter().flat_map(|l| crate::template_fields(l)) {
            if tb.field(x).is_none() || internal(tb, x) {
                return Err(format!(
                    "search: label {x} is not a visible field of {target}"
                ));
            }
        }
        if let Some(x) = &q.labels {
            let by_language = tb
                .field(x)
                .and_then(|f| f.schema.as_ref())
                .and_then(|s| m.schemas.get(s))
                .is_some_and(|s| matches!(s, JsonSchema::Languages { .. }));
            if !by_language || internal(tb, x) {
                return Err(format!(
                    "search: labels {x} is not a visible field of {target} holding a label by language"
                ));
            }
        }
    }
    Ok(())
}

fn depends(b: &Blueprint, tb: &Blueprint, f: &Field, d: &DependsDecl) -> Result<(), String> {
    let mf = tb
        .field(&d.match_field)
        .filter(|x| x.name != "id")
        .ok_or_else(|| format!("{} is not a field of {}", d.match_field, tb.entity))?;
    // A refusal would tell the value of a hidden field (ADR 004).
    if internal(tb, &mf.name) {
        return Err(format!("{} is internal", mf.name));
    }
    let many = mf.ty == FieldType::Json && mf.rules.multiple;
    if !many && !matches!(mf.ty, FieldType::Text | FieldType::Uuid) {
        return Err(format!("{} is not a text, uuid or multiple field", mf.name));
    }
    // The picker asks the target's list with the same filter.
    if !tb.list.filter.contains(&mf.name) {
        return Err(format!(
            "{} is not in the list.filter of {}",
            mf.name, tb.entity
        ));
    }
    if d.or_empty && !mf.nullable && !many {
        return Err(format!("or_empty: {} is never empty", mf.name));
    }
    // A list of references holds ids, a multi-select its options.
    let ids = mf.ty == FieldType::Uuid || mf.ref_list().is_some();
    if ids && !d.map.is_empty() {
        return Err("map gives values, not ids".into());
    }
    if let Some(v) = listed(mf, d.map.values().flatten()) {
        return Err(format!("map: {v} is not an option of {}", mf.name));
    }
    if d.on == ROLES {
        return if d.map.is_empty() {
            Err("needs a map".into())
        } else if d.when_empty != WhenEmpty::None {
            Err("when_empty is for a field".into())
        } else {
            Ok(())
        };
    }
    let of = b
        .field(&d.on)
        .filter(|x| x.name != f.name && x.name != "id")
        .ok_or("is not another field of the record")?;
    if internal(b, &of.name) {
        return Err("is internal".into());
    }
    let several = of.ty == FieldType::Json && of.rules.multiple;
    if !several && !matches!(of.ty, FieldType::Text | FieldType::Uuid) {
        return Err("is not a text, uuid or multiple field".into());
    }
    if let Some(v) = listed(of, d.map.keys()) {
        return Err(format!("map: {v} is not an option of it"));
    }
    if d.map.is_empty() {
        if ids != (of.ty == FieldType::Uuid || of.ref_list().is_some()) {
            return Err(format!("{} is of another type", mf.name));
        }
        // Both name records: of the same entity, or the comparison never holds.
        if let (Some(x), Some(y)) = (&of.ref_to, &mf.ref_to)
            && x != y
        {
            return Err(format!("{} names a {y}, not a {x}", mf.name));
        }
    }
    Ok(())
}

/// No field depends on itself through others: a form could never set the first.
fn loops(b: &Blueprint) -> Result<(), String> {
    let on = |f: &str| -> Vec<&str> {
        b.field(f)
            .and_then(|x| x.source.as_ref())
            .map(|s| s.depends.iter().map(|d| d.on.as_str()).collect())
            .unwrap_or_default()
    };
    for f in b.fields.iter().filter(|f| f.source.is_some()) {
        let (mut seen, mut todo) = (BTreeSet::new(), on(&f.name));
        while let Some(x) = todo.pop() {
            if x == f.name {
                return Err(format!("{}: source depends on itself in a loop", f.name));
            }
            if seen.insert(x) {
                todo.extend(on(x));
            }
        }
    }
    Ok(())
}

/// The yes/no fields of a chosen record that its reference carries (read-model labels copying a bool `field`): what the
/// agency says of a value of its list, such as that it needs a detail.
pub fn flags(b: &Blueprint) -> impl Iterator<Item = &crate::LabelDecl> {
    let chosen = |of: &str| b.field(of).is_some_and(|f| f.source.is_some());
    let labels = b.read_model.labels.iter();
    labels.filter(move |l| l.ty == Some(FieldType::Bool) && chosen(&l.of))
}

/// A record rule reads such an answer only when the choice is made: the agency may change it later, and that refuses no
/// record that already holds the choice.
pub(crate) fn check_rule(b: &Blueprint, r: &crate::model::RuleDecl) -> Result<(), String> {
    let mut read = crate::cel::selected(&r.require, "record");
    let when = r.when.iter();
    read.extend(when.flat_map(|w| crate::cel::selected(w, "record")));
    for l in flags(b).filter(|l| read.contains(&l.name)) {
        if r.on_set != [l.of.as_str()] {
            return Err(format!("reads {}, so it needs on_set: [{}]", l.name, l.of));
        }
    }
    Ok(())
}
