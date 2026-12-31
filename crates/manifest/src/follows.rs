//! `follows` of a blueprint (ADR 046): fields that start from, or stay equal to, those of a related record or of the
//! record itself. This module holds the declaration and its load checks (decisions 5 to 8); it evaluates nothing.
use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::form_rules::{self, internal};
use crate::model::{Blueprint, CodedDecl, Field, FieldRules, FieldType, Manifest, RelationDecl};
use crate::{cel, sources, sources_fill};

/// One entry of a blueprint's `follows`, on the blueprint that holds the copies.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FollowDecl {
    pub id: String,
    /// A relation of this blueprint by one of its references: the record followed. None: this record's own fields.
    pub from: Option<String>,
    /// Who follows: one field with options and its value. Empty: every record.
    #[serde(default)]
    pub when: BTreeMap<String, String>,
    /// Who is followed, said the same way of the record `from` finds.
    #[serde(default)]
    pub source: BTreeMap<String, String>,
    /// While it holds the copies are the source's. None: they only start from it, on a create.
    #[serde(rename = "while")]
    pub holds: Option<String>,
    /// This record's field: the source's.
    pub fields: BTreeMap<String, String>,
}

impl FollowDecl {
    /// The relation followed and the blueprint of its records.
    fn source_of<'a>(
        &self,
        m: &'a Manifest,
        b: &'a Blueprint,
    ) -> Option<(&'a RelationDecl, &'a Blueprint)> {
        let r = b.relations.get(self.from.as_ref()?)?;
        Some((r, m.blueprint(&r.entity)?))
    }
}

/// No record is on both sides: the two ask one field for different values.
fn apart(a: &BTreeMap<String, String>, b: &BTreeMap<String, String>) -> bool {
    a.iter().any(|(k, v)| b.get(k).is_some_and(|w| w != v))
}

/// Checks the `follows` of `b`. The message names the entry and what is wrong.
pub(crate) fn check(m: &Manifest, b: &Blueprint) -> Result<(), String> {
    let (mut ids, mut copies) = (BTreeSet::new(), BTreeSet::new());
    for e in &b.follows {
        let at = |x: String| format!("{}: {x}", e.id);
        if !crate::validate::ident(&e.id) {
            return Err(at("an id is lowercase letters, digits and _".into()));
        }
        if !ids.insert(&e.id) {
            return Err(at("declared twice".into()));
        }
        one(m, b, e).map_err(at)?;
        if let Some(f) = e.fields.keys().find(|f| !copies.insert(f.as_str())) {
            return Err(at(format!("{f} already follows")));
        }
    }
    for e in &b.follows {
        sides(m, b, e).map_err(|x| format!("{}: {x}", e.id))?;
        holds(m, b, e, &copies).map_err(|x| format!("{}: while: {x}", e.id))?;
    }
    Ok(())
}

fn one(m: &Manifest, b: &Blueprint, e: &FollowDecl) -> Result<(), String> {
    if e.fields.is_empty() {
        return Err("names no field".into());
    }
    let sb = match &e.from {
        None if e.source.is_empty() => b,
        None => return Err("source goes with from".into()),
        Some(name) => linked(m, b, name)?,
    };
    kind(b, &e.when).map_err(|x| format!("when: {x}"))?;
    kind(sb, &e.source).map_err(|x| format!("source: {x}"))?;
    for (copy, of) in &e.fields {
        let c = plain(b, copy)?;
        let s = plain(sb, of)?;
        if e.from.is_none() && copy == of {
            return Err(format!("{copy} would follow itself"));
        }
        takes(b, c)?;
        // The kernel sees a change only where a write makes it.
        if s.kernel_owned() || is_state(sb, of) || !written(sb, of) {
            return Err(format!("{of} of {} is written by no one", sb.entity));
        }
        if internal(sb, of) && !internal(b, copy) {
            return Err(format!(
                "{copy} would show the internal field {of} of {}",
                sb.entity
            ));
        }
        fits(c, s).map_err(|x| format!("{copy} {x} {of} may hold"))?;
    }
    rules(m, b, e, sb)
}

/// The blueprint `from` names: one record, by its id, through a reference of this one that an index finds back.
fn linked<'a>(m: &'a Manifest, b: &Blueprint, name: &str) -> Result<&'a Blueprint, String> {
    let r = b
        .relations
        .get(name)
        .ok_or_else(|| format!("from: no relation {name}"))?;
    let by_id = !r.many && r.through.is_none() && r.to == "id";
    let whole = r.where_eq.is_empty() && r.also.is_empty();
    let on = b.field(&r.on).and_then(Field::single_ref);
    if !by_id || !whole || on != Some(r.entity.as_str()) {
        return Err(format!(
            "from: {name} is not one record named by a reference (say who is followed in source)"
        ));
    }
    let found = |i: &crate::IndexDecl| matches!(i.columns.as_slice(), [t, c, ..] if t == "tenant_id" && *c == r.on);
    if !b.indexes.iter().any(found) {
        return Err(format!("from: needs an index on [tenant_id, {}]", r.on));
    }
    let sb = m
        .blueprint(&r.entity)
        .ok_or_else(|| format!("from: unknown entity {}", r.entity))?;
    // A write that starts to follow is asked who may see the source, and the trail who may see the copy.
    if sb.access.is_none() || b.access.is_none() {
        return Err("from: both entities need access rules".into());
    }
    Ok(sb)
}

/// `when` and `source`: at most one field with options, every reader's, and one of them.
fn kind(b: &Blueprint, w: &BTreeMap<String, String>) -> Result<(), String> {
    if w.len() > 1 {
        return Err("one field and its value".into());
    }
    for (f, v) in w {
        let listed = b
            .field(f)
            .filter(|x| x.ty == FieldType::Text && !x.rules.options.is_empty());
        let fd = listed.ok_or_else(|| format!("{f} is not a field with options"))?;
        if !fd.rules.options.contains(v) {
            return Err(format!("{v} is not an option of {f}"));
        }
        if internal(b, f) {
            return Err(format!("{f} is internal"));
        }
    }
    Ok(())
}

/// A field whose value can be copied as it is.
fn plain<'a>(b: &'a Blueprint, f: &str) -> Result<&'a Field, String> {
    use FieldType::*;
    b.field(f)
        .filter(|x| x.name != "id" && x.ref_to.is_none() && !matches!(x.ty, Uuid | Json | File))
        .ok_or_else(|| format!("{f} is not a plain field of {}", b.entity))
}

fn is_state(b: &Blueprint, f: &str) -> bool {
    b.lifecycle.as_ref().is_some_and(|l| l.field == f)
}

/// Does a write a person can make set `f`, itself or by a choice?
fn written(b: &Blueprint, f: &str) -> bool {
    sources_fill::writable(b, f) || filled(b, f)
}

/// Does choosing a record write `f`? (A connector's `fill` is the form's: the server takes the text it sends.)
fn filled(b: &Blueprint, f: &str) -> bool {
    b.fields
        .iter()
        .filter(|x| x.ref_to.is_some())
        .filter_map(|x| x.source.as_ref())
        .any(|s| s.fill.iter().any(|d| d.to().contains(&f)))
}

/// Decision 8: nothing else decides the copy, so it can always take the source's value.
fn takes(b: &Blueprint, c: &Field) -> Result<(), String> {
    let f = c.name.as_str();
    let has = |l: &[String]| l.iter().any(|x| x == f);
    let a = b.access.as_ref();
    let decides = a.is_some_and(|a| {
        a.attrs.values().any(|x| x.field == f)
            || (a.person_status.as_ref()).is_some_and(|p| p.field == f || p.kind == f)
            || a.set_by.contains_key(f)
            || has(&a.own_only)
    });
    if decides {
        return Err(format!("{f} decides access, or only some may set it"));
    }
    if is_state(b, f) || c.kernel_owned() || crate::KERNEL_COLUMNS.contains(&f) {
        return Err(format!("{f} is the kernel's to write"));
    }
    if b.fixes_variant(f) || sources::fixed(b, f) {
        return Err(format!("{f} never changes after creation"));
    }
    let create = b.create.as_ref();
    let made = create.is_some_and(|c| {
        c.copy.contains_key(f) || c.from_settings.contains_key(f) || has(&c.as_caller)
    });
    let shortened = b.shorten.iter().any(|s| s.field == f)
        || b.coded.iter().any(|c| c.field == f)
        || b.goes_last.iter().any(|g| g.field == f)
        || b.lands.iter().any(|l| l.field == f)
        || b.clears.iter().any(|c| has(&c.fields));
    // The kernel writes a copy without reading the codes again: one read from it would stay the old one.
    let read = |c: &CodedDecl| c.from == f || c.when.contains_key(f);
    if let Some(c) = b.coded.iter().find(|c| read(c)) {
        return Err(format!("{} is read from {f}", c.field));
    }
    // Nor does it count the records again, or look for a place: a copy could make one too many.
    if b.at_most.iter().any(|a| a.when.contains_key(f))
        || b.goes_last.iter().any(|g| has(&g.within))
    {
        return Err(format!(
            "{f} decides which records are counted or placed together"
        ));
    }
    let cascade = b.cascades.iter().any(|c| has(&c.fields));
    if made || filled(b, f) || shortened || cascade {
        return Err(format!("{f} is already written, or handed on, by a rule"));
    }
    if b.locks.iter().any(|l| has(&l.fields)) {
        return Err(format!("{f} can be locked"));
    }
    let asks = |x: &Field| {
        let on = x.source.iter().flat_map(|s| &s.depends);
        on.into_iter().any(|d| d.on == f)
    };
    if let Some(x) = b.fields.iter().find(|x| asks(x)) {
        return Err(format!("the list of {} depends on {f}", x.name));
    }
    let indexed =
        b.indexes.iter().filter(|i| i.unique).any(|i| {
            i.where_eq.contains_key(f) || i.columns.iter().any(|x| words(x).any(|w| w == f))
        });
    let contact = (b.unique_contacts.as_ref())
        .is_some_and(|u| u.fields.contains_key(f) || u.proven.values().any(|x| x == f));
    if indexed || contact {
        return Err(format!("{f} may have to be unique"));
    }
    let clash = b.conflicts.as_ref();
    if clash.is_some_and(|x| x.starts == f || x.ends == f) {
        return Err(format!("{f} can be refused by the overlap rule"));
    }
    let asked = |r: &&form_rules::FormRule| {
        r.fields.iter().any(|x| x == f) && (r.visible.is_some() || r.required.is_some())
    };
    if let Some(r) = b.form_rules.iter().find(asked) {
        return Err(format!(
            "{f} can be hidden or required by the form rule {}",
            r.id
        ));
    }
    Ok(())
}

fn words(x: &str) -> impl Iterator<Item = &str> {
    x.split(|c: char| !c.is_alphanumeric() && c != '_')
}

/// Every value the source may hold is one the copy takes.
fn fits(c: &Field, s: &Field) -> Result<(), &'static str> {
    if c.ty != s.ty || c.rules.scale != s.rules.scale {
        return Err("is of another type than");
    }
    if s.nullable && !c.nullable {
        return Err("is required, and not");
    }
    let FieldRules {
        min_len,
        max_len,
        options,
        format,
        min,
        max,
        trim,
        ..
    } = &c.rules;
    let r = &s.rules;
    let most = |c: Option<i64>, s: Option<i64>| c.is_none_or(|c| s.is_some_and(|s| s <= c));
    let least = |c: Option<i64>, s: Option<i64>| c.is_none_or(|c| s.is_some_and(|s| s >= c));
    let len = |x: &Option<u32>| x.map(i64::from);
    let closed = options.is_empty()
        || (!r.options.is_empty() && r.options.iter().all(|o| options.contains(o)));
    let ok = most(len(max_len), len(&r.max_len))
        && least(len(min_len), len(&r.min_len))
        && most(*max, r.max)
        && least(*min, r.min)
        && closed
        && (!trim || r.trim)
        && (format.is_none() || *format == r.format);
    ok.then_some(()).ok_or("does not take every value")
}

/// The record rules that read a copy: they judged the value on the source, where they are the same, and are not asked
/// again of the copy.
fn rules(m: &Manifest, b: &Blueprint, e: &FollowDecl, sb: &Blueprint) -> Result<(), String> {
    let same = e.from.is_some() && sb.entity == b.entity;
    for r in &b.rules {
        let srcs = || std::iter::once(&r.require).chain(&r.when);
        let read = ["record", "before"].map(|v| srcs().flat_map(move |s| cel::selected(s, v)));
        let read: BTreeSet<String> = read.into_iter().flatten().collect();
        let Some(f) = read.iter().find(|x| e.fields.contains_key(*x)) else {
            continue;
        };
        let own = |x: &String| e.fields.get(x) == Some(x);
        let names: BTreeSet<String> = srcs().flat_map(|s| cel::idents(s)).collect();
        let alone = ["related", "actor", "subject", "now"]
            .iter()
            .all(|v| !names.contains(*v));
        if !same || !alone || !read.iter().all(own) {
            return Err(format!(
                "the record rule {} reads {f} and more than the source was asked for",
                r.refused
            ));
        }
    }
    // Asked again of another record when this one changes.
    for x in &m.blueprints {
        for r in x.rules.iter().filter(|r| r.on_set.is_empty()) {
            let hit = cel::selected_paths(&r.require, "related")
                .into_iter()
                .any(|(rel, f)| {
                    x.relations.get(&rel).is_some_and(|t| t.entity == b.entity)
                        && f.is_none_or(|f| e.fields.contains_key(&f))
                });
            if hit {
                return Err(format!(
                    "a record rule of {} ({}) reads it",
                    x.entity, r.refused
                ));
            }
        }
    }
    Ok(())
}

/// Decision 5: a record is a source or a follower, never both, so there is no chain and no loop.
fn sides(m: &Manifest, b: &Blueprint, e: &FollowDecl) -> Result<(), String> {
    for x in &m.blueprints {
        for o in &x.follows {
            let of = o.source_of(m, x).map(|(_, sb)| sb);
            // `o` follows records of this blueprint, some of which follow by `e`.
            if e.from.is_some()
                && of.is_some_and(|sb| sb.entity == b.entity)
                && !apart(&e.when, &o.source)
            {
                return Err(format!(
                    "a record of {} could follow and be followed ({}): `when` and `source` give one field different values",
                    b.entity, o.id
                ));
            }
            // A copy that is a source: of a record's own field, or of a record beside this one.
            let own = o.from.is_none() && x.entity == b.entity;
            let of_this = own || of.is_some_and(|sb| sb.entity == b.entity);
            let chained = |f: &&String| of_this && e.fields.contains_key(*f);
            if (own || e.from.is_none())
                && let Some(f) = o.fields.values().find(chained)
            {
                return Err(format!("{f} follows, and {} follows it", o.id));
            }
        }
    }
    Ok(())
}

/// Decision 6: `while` reads the record's own stored fields and nothing else.
fn holds(
    m: &Manifest,
    b: &Blueprint,
    e: &FollowDecl,
    copies: &BTreeSet<&str>,
) -> Result<(), String> {
    let Some(src) = &e.holds else {
        return Ok(());
    };
    let mut env = form_rules::env(m, b);
    env.retain(|name, _| name == "record");
    form_rules::check_expr(m, b, &env, src)?;
    for f in cel::selected(src, "record") {
        if copies.contains(f.as_str()) {
            return Err(format!("{f} follows itself"));
        }
        if is_state(b, &f) {
            return Err(format!("{f} changes by itself, not by a write"));
        }
        // The condition is served to every form (ADR 004).
        if internal(b, &f)
            && let Some(c) = e.fields.keys().find(|c| !internal(b, c))
        {
            return Err(format!("{c} is shown to every reader, {f} is internal"));
        }
    }
    Ok(())
}
