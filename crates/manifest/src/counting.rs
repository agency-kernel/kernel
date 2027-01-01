//! Load checks of `counting` (automations.yaml) and of the `counted` trigger: a count that could never be reached, or
//! that would read a whole table each time, is refused here and not found out later.
use std::collections::{BTreeMap, BTreeSet};

use crate::Manifest;
use crate::model::{Blueprint, Counting, FieldType, KeyDecl, KeyType, Trigger};
use crate::recipients::known_values;
use crate::validate::ident;

pub(crate) fn check(m: &Manifest) -> Result<(), String> {
    let mut ids = BTreeSet::new();
    for c in &m.automations.counting {
        if !ident(&c.id) || !ids.insert(&c.id) {
            return Err(format!("counting {} malformed or repeated", c.id));
        }
        one(m, c).map_err(|e| format!("counting {}: {e}", c.id))?;
        let used = |t: &Trigger| matches!(t, Trigger::Counted { by, .. } if *by == c.id);
        if !m.automations.automations.iter().any(|a| used(&a.trigger)) {
            return Err(format!("counting {} is used by no automation", c.id));
        }
    }
    Ok(())
}

fn one(m: &Manifest, c: &Counting) -> Result<(), String> {
    let b = (m.blueprint(&c.entity)).ok_or_else(|| format!("unknown entity {}", c.entity))?;
    let is = |name: &str, ty| b.field(name).is_some_and(|f| f.ty == ty);
    if !is(&c.of, FieldType::Uuid) || target(b, &c.of).is_none() {
        return Err(format!("{} of {} references no record", c.of, c.entity));
    }
    if !is(&c.order, FieldType::Timestamp) {
        return Err(format!("{} of {} is no timestamp", c.order, c.entity));
    }
    let want = [&c.of, &c.order];
    if !(b.indexes.iter())
        .any(|i| i.where_eq.is_empty() && i.columns.get(1..3).is_some_and(|c| c.iter().eq(want)))
    {
        return Err(format!(
            "no index of {} starts with tenant_id, {}, {}",
            c.entity, c.of, c.order
        ));
    }
    if c.counts.is_empty() {
        return Err("counts names no field".into());
    }
    for x in [&c.counts, &c.skips, &c.put_away] {
        texts(b, x)?;
    }
    let whose = target(b, &c.of).unwrap_or_default();
    if let Some(of) = m.blueprint(whose) {
        texts(of, &c.only_for)?;
    }
    if let Some(r) = &c.run_by {
        let (cmd, f) = (&r.command, &r.field);
        let known = b.commands.contains_key(cmd);
        let names =
            (m.blueprint(whose).and_then(|x| x.field(f))).is_some_and(|f| f.ty == FieldType::Uuid);
        if !known || !names {
            return Err(format!(
                "run_by: {cmd} is no command of {}, or {f} of {whose} names nobody",
                c.entity
            ));
        }
    } else if !c.put_away.is_empty() {
        return Err("put_away reads the history, so it needs run_by".into());
    }
    if c.rules.is_empty() {
        return Err("no rule".into());
    }
    let mut ids = BTreeSet::new();
    for r in &c.rules {
        if !ident(&r.id) || !ids.insert(&r.id) {
            return Err(format!("rule {} malformed or repeated", r.id));
        }
        for (key, least) in [(Some(&r.count), 0), (r.among_last.as_ref(), 1)] {
            let Some(key) = key else { continue };
            let most = i64::from(crate::model::COUNTED_AT_MOST);
            let fits = |d: &KeyDecl| {
                d.ty == KeyType::Int
                    && d.min.is_some_and(|x| x >= least)
                    && d.max.is_some_and(|x| x <= most)
            };
            if !m.key(key).is_some_and(fits) {
                return Err(format!("{key} is no int key from {least} to {most}"));
            }
        }
    }
    Ok(())
}

fn texts(b: &Blueprint, x: &BTreeMap<String, Vec<String>>) -> Result<(), String> {
    for (f, values) in x {
        if !b.field(f).is_some_and(|d| d.ty == FieldType::Text) || values.is_empty() {
            return Err(format!("{f} of {} is no text with values", b.entity));
        }
    }
    known_values(b, x)
}

/// The entity `field` of `b` references.
fn target<'a>(b: &'a Blueprint, field: &str) -> Option<&'a str> {
    let by_id = b.relations.values();
    let mut by_id = by_id.filter(|r| r.on == field && !r.many && r.to == "id");
    let own = b.field(field).and_then(|f| f.single_ref());
    own.or_else(|| by_id.next().map(|r| r.entity.as_str()))
}

/// An automation on `b` runs for a counting made for its records, by rules that has.
pub(crate) fn trigger(
    m: &Manifest,
    b: &Blueprint,
    by: &str,
    rules: &[String],
) -> Result<(), String> {
    let c = (m.automations.counting.iter().find(|c| c.id == by))
        .ok_or_else(|| format!("no counting {by}"))?;
    let counted = m.blueprint(&c.entity).and_then(|x| target(x, &c.of));
    if counted != Some(b.entity.as_str()) {
        return Err(format!("{by} is not counted for {}", b.entity));
    }
    let known = |r: &String| c.rules.iter().any(|x| x.id == *r);
    match rules.iter().find(|r| !known(r)) {
        Some(r) => Err(format!("{by} has no rule {r}")),
        None if rules.is_empty() => Err("names no rule".into()),
        None => Ok(()),
    }
}
