//! Related filters of a blueprint list (G-PCW-18): the child rows a list filters by with `exists` (`list.related`).
//! Checked at load, so a filter can only ask what the pack declared and the reader may see.
use crate::model::{Blueprint, FieldType, Manifest, RelatedDecl};
use crate::sources::internal;

/// Each declared related set of `b`: a new name; a child entity with access (its rows are read under the reader's
/// view); `by` a uuid field of the child (a ref to `b` when there is no `on`); `on` a uuid field of `b`, never
/// internal; `where` a field of the child with declared values (options or lifecycle states), each value one of
/// them, never internal; `fields` filterable fields of the child, never internal (which rows match would tell what
/// they hold), never a reference or a json field (a condition names plain values only).
pub(crate) fn related(m: &Manifest, b: &Blueprint) -> Result<(), String> {
    let mut seen = vec![];
    for r in &b.list.related {
        check(m, b, r).map_err(|e| format!("list.related {}: {e}", r.name))?;
        if seen.contains(&r.name.as_str()) {
            return Err(format!("list.related {}: declared twice", r.name));
        }
        seen.push(r.name.as_str());
    }
    Ok(())
}

/// A search through a related set (`list.search: [<set>.<field>]`, k-search-related): the field is one its own list
/// searches, so what may be searched there is decided once. Never of an entity some read as a summary only: a child's
/// field is in no summary, and their search would be refused whole.
pub(crate) fn searched(m: &Manifest, b: &Blueprint, path: &str) -> Result<(), String> {
    let (set, field) = path.split_once('.').ok_or("not <set>.<field>")?;
    let r = (b.list.related.iter().find(|r| r.name == set))
        .ok_or_else(|| format!("no list.related {set}"))?;
    let c = m.blueprint(&r.entity).ok_or("no such entity")?;
    if c.entity == b.entity {
        return Err("rows of the same entity".into());
    }
    if b.access.as_ref().is_some_and(|a| !a.summary.is_empty()) {
        return Err("some read this entity as a summary only (access.summary)".into());
    }
    if field.contains('.') || !c.list.search.iter().any(|f| f == field) {
        return Err(format!("{field} is not in the list.search of {}", r.entity));
    }
    Ok(())
}

fn check(m: &Manifest, b: &Blueprint, r: &RelatedDecl) -> Result<(), String> {
    if !crate::validate::ident(&r.name) {
        return Err("not an identifier".into());
    }
    if b.field(&r.name).is_some() || b.read_columns().any(|c| c == r.name) {
        return Err("names a field or a read-model column already".into());
    }
    let Some(c) = m.blueprints.iter().find(|x| x.entity == r.entity) else {
        return Err(format!("no entity {}", r.entity));
    };
    if c.access.is_none() {
        return Err(format!(
            "{} has no access (its rows are read under the reader's view)",
            r.entity
        ));
    }
    let uuid = |x: &Blueprint, f: &str| x.field(f).is_some_and(|fd| fd.ty == FieldType::Uuid);
    let by_ok = match &r.on {
        None => c
            .field(&r.by)
            .is_some_and(|fd| fd.single_ref() == Some(b.entity.as_str())),
        Some(_) => uuid(c, &r.by),
    };
    if !by_ok || internal(c, &r.by) {
        return Err(format!(
            "by {}: not a ref to {} on {} (with `on`, a uuid), or internal",
            r.by, b.entity, r.entity
        ));
    }
    if let Some(on) = &r.on
        && (!uuid(b, on) || internal(b, on))
    {
        return Err(format!(
            "on {on}: not a uuid field of {}, or internal",
            b.entity
        ));
    }
    for (wf, vals) in &r.where_in {
        let declared: Vec<&str> = match c.field(wf) {
            Some(fd) if !fd.rules.options.is_empty() && !fd.rules.multiple => {
                fd.rules.options.iter().map(String::as_str).collect()
            }
            Some(_) => c
                .lifecycle
                .as_ref()
                .filter(|lc| &lc.field == wf)
                .map(|lc| lc.states.iter().map(|s| s.id.as_str()).collect())
                .unwrap_or_default(),
            None => vec![],
        };
        if declared.is_empty()
            || vals.is_empty()
            || internal(c, wf)
            || vals.iter().any(|v| !declared.contains(&v.as_str()))
        {
            return Err(format!(
                "where {wf}: not a field of {} with declared values, a value not one of them, or internal",
                r.entity
            ));
        }
    }
    if r.fields.is_empty() {
        return Err("names no field".into());
    }
    for f in &r.fields {
        // Internal first: which rows match would tell what the field holds, whatever else it is.
        if internal(c, f) {
            return Err(format!("field {f}: internal on {}", r.entity));
        }
        let plain = c
            .field(f)
            .is_some_and(|fd| fd.ty != FieldType::Json && fd.ref_to.is_none());
        if !plain || !c.list.filter.contains(f) {
            return Err(format!(
                "field {f}: not a filterable plain field of {} (a reference and a json field are not)",
                r.entity
            ));
        }
    }
    Ok(())
}
