//! Where the pack's configuration uses a field, or one value of it (k-value-usage): screens, conditions, automations,
//! matching and the sources of other fields. Read before a field or a value is renamed, retired or removed. Also the
//! check behind "a label changes freely": no condition compares one ([`compared_labels`]).
use std::collections::BTreeSet;

use cel_parser::ast::{Expr, IdedExpr, operators};
use cel_parser::reference::Val;
use serde::Serialize;

use crate::model::{
    Action, Blueprint, CascadeDecl, Manifest, MatcherDecl, Notify, RecipientSet, Trigger,
};
use crate::sources::fixed;
use crate::visible::visit;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UsedBy {
    Screen,
    Condition,
    Automation,
    Matching,
    Source,
}

/// Whether a message step of a record of `own` reads `entity.field`, or with `value` compares it with that value: the
/// Party it goes to, a set of them (which may name fields of another record), or a value it tells.
fn told(own: &Blueprint, n: &Notify, entity: &str, field: &str, value: Option<&str>) -> bool {
    let here = |f: &str| value.is_none() && own.entity == entity && f == field;
    let of_parent = |f: &str| {
        let Some((name, f)) = f.split_once('.') else {
            return false;
        };
        let parent = own.relations.get(name);
        value.is_none() && f == field && parent.is_some_and(|r| r.entity == entity)
    };
    let set = |r: &RecipientSet| match r {
        RecipientSet::Field(f) | RecipientSet::GuardiansOf(f) => here(f),
        RecipientSet::FamilyOf(f) => here(&f.party) || f.except.iter().any(|f| here(f)),
        RecipientSet::Staff(s) => here(&s.at),
        RecipientSet::Related(r) => {
            let named = |vs: &Vec<String>| value.is_none_or(|v| vs.iter().any(|x| x == v));
            let person = r.person.as_ref().is_some_and(|p| {
                p.entity == entity
                    && (value.is_none() && p.by == field
                        || p.where_in.get(field).is_some_and(named))
            });
            person
                || r.except.iter().any(|f| here(f))
                || r.entity == entity
                    && (value.is_none() && (r.by == field || r.party == field)
                        || r.where_in.get(field).is_some_and(named))
        }
        RecipientSet::Through(t) => {
            let other = own.field(&t.on).and_then(|f| f.ref_to.as_deref());
            here(&t.on) || value.is_none() && other == Some(entity) && t.field == field
        }
    };
    n.to.as_deref().is_some_and(here)
        || n.recipients.iter().chain(&n.reply_to).any(set)
        || n.payload.values().any(|f| here(f))
        || n.payload.values().any(|f| of_parent(f))
}

/// Whether cascade `c` of `own`, over records of `target`, reads or writes `entity.field`, or with `value` compares it
/// with that value or writes it.
fn cascades(
    own: &str,
    target: &str,
    c: &CascadeDecl,
    entity: &str,
    field: &str,
    value: Option<&str>,
) -> bool {
    let has = |fs: &[String]| value.is_none() && fs.iter().any(|f| f == field);
    let gives = |m: &std::collections::BTreeMap<String, String>| {
        m.get(field).is_some_and(|x| value.is_none_or(|v| x == v))
    };
    let each = c.create.as_ref();
    let both = has(&c.fields)
        || each.is_some_and(|e| {
            has(&e.copy) || value.is_none() && [&e.name, &e.from, &e.to].iter().any(|f| *f == field)
        });
    let when = asks(c.when.as_deref(), field, value)
        || value.is_none() && c.assign.as_ref().is_some_and(|a| a.field == field);
    (own == entity && (both || has(&c.on_set) || each.is_some_and(|e| gives(&e.when))))
        || (target == entity
            && (both || when || has(&c.clear) || each.is_some_and(|e| gives(&e.set))))
}

/// Does the condition on a related record read `field` (and hold for `value`)?
fn asks(when: Option<&str>, field: &str, value: Option<&str>) -> bool {
    when.is_some_and(|w| reads(w, &["record"], field) && value.is_none_or(|v| holds(w, v)))
}

/// One use: what uses it, and its name there (a page id, `entity: what`, an automation's or a matcher's id).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Use {
    pub by: UsedBy,
    pub name: String,
}

/// Every condition of `b`, with where it is.
fn conditions(b: &Blueprint) -> Vec<(String, &str)> {
    let mut out = crate::visible::other_expressions(b);
    out.extend(
        b.rules
            .iter()
            .flat_map(|r| {
                std::iter::once(&r.require)
                    .chain(&r.when)
                    .map(move |src| (r, src))
            })
            .map(|(r, src)| (format!("rule {}", r.refused), src.as_str())),
    );
    let commands = b.commands.iter();
    let asked = commands.flat_map(|(c, d)| d.form_rules.iter().map(move |r| (Some(c), r)));
    for (c, r) in b.form_rules.iter().map(|r| (None, r)).chain(asked) {
        let of = c.map_or(String::new(), |c| format!("command {c} "));
        let all = [&r.visible, &r.required, &r.read_only];
        let all = all.into_iter().flatten();
        out.extend(all.map(|src| (format!("{of}form rule {}", r.id), src.as_str())));
    }
    out
}

/// Does `src` read `<root>.<field>`, for one of `roots`?
fn reads(src: &str, roots: &[&str], field: &str) -> bool {
    roots
        .iter()
        .any(|r| crate::cel::selected(src, r).contains(field))
}

/// Does `src` go through the rows of `table` by its bare name (`participations.exists(p, p.role == ...)`, in a timer
/// or a derived state) and read `field` of some name?
fn reads_rows(src: &str, table: &str, field: &str) -> bool {
    let mut found = false;
    let walked = crate::cel::parse(src).and_then(|e| {
        visit(&e, &mut |x, _| {
            found |= selection(x).is_some_and(|(path, f)| path.len() == 1 && f == field);
            Ok(())
        })
    });
    crate::cel::idents(src).contains(table) && (found || walked.is_err())
}

/// Does a condition of `b` read `field` of `target`: its own record (timers and derived states name its fields bare),
/// or one it reaches by a relation (a relation used whole may read every field)?
fn reads_from(b: &Blueprint, src: &str, target: &Blueprint, field: &str) -> bool {
    let entity = &target.entity;
    let own = b.entity == *entity
        && (reads(src, &["record", "before"], field) || crate::cel::idents(src).contains(field));
    own || reads_rows(src, &target.table, field)
        || crate::cel::selected_paths(src, "related")
            .iter()
            .any(|(rel, f)| {
                b.relations.get(rel).is_some_and(|r| r.entity == *entity)
                    && f.as_deref().is_none_or(|f| f == field)
            })
}

/// Does `src` hold the text `value` as a literal? An expression the walk does not know counts as holding it.
fn holds(src: &str, value: &str) -> bool {
    let mut found = false;
    let walked = crate::cel::parse(src).and_then(|e| {
        visit(&e, &mut |x, _| {
            found |= matches!(&x.expr, Expr::Literal(Val::String(s)) if s.as_str() == value);
            Ok(())
        })
    });
    found || walked.is_err()
}

/// The uses of `entity.field`. With `value`, of that value: a condition counts when it also holds the value, compared
/// with this field or with another one it reads (rather one use too many than one missed), a screen always (it shows
/// every value).
pub fn uses(m: &Manifest, entity: &str, field: &str, value: Option<&str>) -> Vec<Use> {
    let mut out = BTreeSet::new();
    let mut add = |by: UsedBy, name: String| out.insert(Use { by, name });
    let with = |src: &str| value.is_none_or(|v| holds(src, v));
    for p in m.ui.pages.values().filter(|p| p.entity == entity) {
        let mut nodes = vec![];
        p.root.walk(&mut nodes);
        if nodes.iter().any(|n| n.fields.iter().any(|f| f == field)) {
            add(UsedBy::Screen, p.id.clone());
        }
    }
    let target = m.blueprints.iter().find(|b| b.entity == entity);
    for b in &m.blueprints {
        for (at, src) in conditions(b) {
            if target.is_some_and(|t| reads_from(b, src, t, field)) && with(src) {
                add(UsedBy::Condition, format!("{}: {at}", b.entity));
            }
        }
        for r in b.form_rules.iter().filter(|_| b.entity == entity) {
            if value.is_none() && r.fields.iter().any(|f| f == field) {
                add(
                    UsedBy::Condition,
                    format!("{}: form rule {}", b.entity, r.id),
                );
            }
        }
        for c in &b.cascades {
            let target = b.relations.get(&c.relation).map(|r| r.entity.as_str());
            // The records an assign chooses from.
            let source = (c.assign.as_ref())
                .filter(|a| b.relations.get(&a.from).is_some_and(|r| r.entity == entity));
            if source.is_some_and(|a| asks(a.when.as_deref(), field, value)) {
                let at = format!("{}: cascade {}", b.entity, c.relation);
                add(UsedBy::Automation, at);
            }
            if target.is_some_and(|t| cascades(&b.entity, t, c, entity, field, value)) {
                add(
                    UsedBy::Automation,
                    format!("{}: cascade {}", b.entity, c.relation),
                );
            }
        }
        if let Some(c) = b.calendar.as_ref().filter(|_| b.entity == entity) {
            let held = |w: &std::collections::BTreeMap<String, String>| {
                w.get(field).is_some_and(|x| value.is_none_or(|v| x == v))
            };
            let named = value.is_none() && [&c.from, &c.to, &c.unit].iter().any(|f| *f == field);
            if named || c.spans.values().any(held) {
                add(UsedBy::Condition, format!("{}: calendar", b.entity));
            }
        }
        for t in &b.timers {
            let due = value.is_none() && b.entity == entity && t.field == field;
            if due || t.notify.iter().any(|n| told(b, n, entity, field, value)) {
                add(UsedBy::Automation, format!("{}: timer {}", b.entity, t.id));
            }
        }
        for f in &b.fields {
            let named = |v: &String| value.is_none_or(|x| x == v);
            let fixed_to = f.ref_to.as_deref() == Some(entity)
                && f.ref_where.iter().any(|(k, v)| k == field && named(v));
            let source = f.source.as_ref().is_some_and(|s| {
                let target = f.ref_to.as_deref() == Some(entity);
                s.depends.iter().any(|d| {
                    let on = b.entity == entity
                        && d.on == field
                        && (value.is_none() || d.map.keys().any(named));
                    let to = target
                        && d.match_field == field
                        && (value.is_none() || d.map.values().flatten().any(named));
                    on || to
                }) || value.is_none() && target && s.fill.iter().any(|d| d.reads().contains(&field))
            });
            if fixed_to || source {
                add(UsedBy::Source, format!("{}: {}", b.entity, f.name));
            }
        }
    }
    for a in &m.automations.automations {
        let on = a.trigger.entity();
        let tells = m
            .blueprints
            .iter()
            .find(|b| b.entity == on)
            .is_some_and(|b| {
                a.actions.iter().any(|x| match x {
                    Action::Notify(n) => told(b, n, entity, field, value),
                    Action::Command(_) => false,
                })
            });
        let filter = match &a.trigger {
            Trigger::Schedule { filter, .. } => filter.as_deref(),
            _ => None,
        };
        let conditions = [a.when.as_deref(), filter];
        let read =
            |src: &str| on == entity && reads(src, &["record", "before"], field) && with(src);
        let named = value.is_none()
            && on == entity
            && match &a.trigger {
                Trigger::RecordChanged { fields, .. } => fields.iter().any(|f| f == field),
                Trigger::RelativeTime {
                    field: f, where_in, ..
                } => f == field || where_in.contains_key(field),
                Trigger::Counted { by, .. } => m
                    .automations
                    .counting
                    .iter()
                    .any(|c| c.id == *by && c.of == field),
                _ => false,
            };
        // The fixed values a relative time is planned for.
        let planned = match (&a.trigger, value) {
            (Trigger::RelativeTime { where_in, .. }, Some(v)) if on == entity => where_in
                .get(field)
                .is_some_and(|vs| vs.iter().any(|x| x == v)),
            _ => false,
        };
        let named = named || planned;
        if tells || named || conditions.into_iter().flatten().any(read) {
            add(UsedBy::Automation, a.id.clone());
        }
    }
    for x in &m.matching.matchers {
        let asked = matcher_conditions(x).iter().any(|(_, src, names)| {
            let of = names.iter().filter(|(_, e)| *e == entity);
            let roots: Vec<&str> = of.map(|(name, _)| *name).collect();
            reads(src, &roots, field) && with(src)
        });
        let person = x.compatibility.as_ref().map(|k| &k.person);
        let paired =
            value.is_none() && person.is_some_and(|p| p.entity == entity && p.party == field);
        let written = value.is_none()
            && [
                (&x.proposal.entity, &x.proposal.fields),
                (&x.outcome.entity, &x.outcome.fields),
            ]
            .iter()
            .any(|(e, fs)| *e == entity && fs.contains_key(field));
        if asked || paired || written {
            add(UsedBy::Matching, x.id.clone());
        }
    }
    out.into_iter().collect()
}

/// Is `field` of `b` text people read, which may change at any time: a stored copy of another record's display or of a
/// field that is not fixed, or a field of the record's own display?
fn label(m: &Manifest, b: &Blueprint, field: &str) -> bool {
    let copied = b.read_model.labels.iter().find(|l| l.name == field);
    if let Some(l) = copied {
        let target = b.field(&l.of).and_then(|f| f.ref_to.as_deref());
        let tb = target.and_then(|t| m.blueprints.iter().find(|x| x.entity == t));
        return match (&l.field, tb) {
            (Some(f), Some(tb)) => label(m, tb, f) && !fixed(tb, f),
            _ => true,
        };
    }
    let shown = b.display.as_deref().map(crate::template_fields);
    shown.is_some_and(|fs| fs.contains(&field)) && !fixed(b, field)
}

/// The conditions that compare a label with a written text, as `(where, label)`: renaming it would change what they
/// decide. They compare a `code`, a state or an id instead.
pub fn compared_labels(m: &Manifest) -> Vec<(String, String)> {
    let mut out = vec![];
    let find = |e: &str| m.blueprints.iter().find(|b| b.entity == e);
    let mut look = |at: String, src: &str, of: &dyn Fn(&IdedExpr) -> Option<String>| {
        let unread = |e: String| vec![format!("unread: {e}")];
        let found = crate::cel::parse(src).map_or_else(unread, |e| compared(&e, of));
        out.extend(found.into_iter().map(|l| (at.clone(), l)));
    };
    for b in &m.blueprints {
        for (at, src) in conditions(b) {
            look(format!("{}: {at}", b.entity), src, &|e| {
                let (path, f) = selection(e)?;
                let owner = match path.as_slice() {
                    [] | ["record" | "before"] => b,
                    ["related", rel] => find(&b.relations.get(*rel)?.entity)?,
                    _ => return None,
                };
                label(m, owner, f).then(|| format!("{}.{f}", owner.entity))
            });
        }
        // A cascade's conditions are asked of the related records.
        for (c, (rel, w)) in (b.cascades.iter()).flat_map(|c| c.conditions().map(move |x| (c, x))) {
            if let Some(tb) = b.relations.get(rel).and_then(|r| find(&r.entity)) {
                look(format!("{}: cascade {}", b.entity, c.relation), w, &|e| {
                    let (path, f) = selection(e)?;
                    (path == ["record"] && label(m, tb, f)).then(|| format!("{}.{f}", tb.entity))
                });
            }
        }
    }
    for a in &m.automations.automations {
        let Some(b) = find(a.trigger.entity()) else {
            continue;
        };
        let filter = match &a.trigger {
            Trigger::Schedule { filter, .. } => filter.as_deref(),
            _ => None,
        };
        for src in [a.when.as_deref(), filter].into_iter().flatten() {
            look(format!("automation {}", a.id), src, &|e| {
                let (path, f) = selection(e)?;
                (matches!(path.as_slice(), ["record" | "before"]) && label(m, b, f))
                    .then(|| format!("{}.{f}", b.entity))
            });
        }
    }
    for x in &m.matching.matchers {
        for (what, src, names) in matcher_conditions(x) {
            look(format!("matcher {}: {what}", x.id), src, &|e| {
                let (path, f) = selection(e)?;
                let (_, entity) = names.iter().find(|(name, _)| path == [*name])?;
                label(m, find(entity)?, f).then(|| format!("{entity}.{f}"))
            });
        }
    }
    out
}

/// What a matcher's condition calls each record it reads: `(name, entity)`.
type Names<'a> = Vec<(&'a str, &'a str)>;

/// Every condition of matcher `x`: what it is, its text and the records it names.
fn matcher_conditions(x: &MatcherDecl) -> Vec<(&str, &str, Names<'_>)> {
    let mut rows = vec![
        (&x.windows.entity, &x.windows.constraints),
        (&x.capacity.entity, &x.capacity.constraints),
    ];
    if let Some(h) = &x.holds {
        rows.push((&x.outcome.entity, &h.live));
        rows.extend(h.slot.iter().map(|s| (&x.proposal.entity, &s.constraints)));
        for f in h.sides.iter().filter_map(|s| s.find.as_ref()) {
            rows.push((&f.windows.entity, &f.windows.constraints));
            rows.push((&f.pool.entity, &f.pool.constraints));
        }
    }
    let mut out = vec![];
    for (entity, cs) in rows {
        let named = || vec![("candidate", entity.as_str())];
        out.extend(
            cs.iter()
                .map(|c| (c.name.as_str(), c.when.as_str(), named())),
        );
    }
    let scored = || {
        vec![
            ("window", x.windows.entity.as_str()),
            ("ledger", x.capacity.entity.as_str()),
        ]
    };
    out.extend(
        x.scoring
            .iter()
            .map(|s| (s.name.as_str(), s.when.as_str(), scored())),
    );
    if let Some(k) = &x.compatibility {
        // Compatibility rules read each side's person record under the side's name.
        let sides = || {
            let sides = x.holds.iter().flat_map(|h| &h.sides);
            sides
                .map(|s| (s.name.as_str(), k.person.entity.as_str()))
                .collect()
        };
        out.extend(
            k.rules
                .iter()
                .map(|r| (r.name.as_str(), r.when.as_str(), sides())),
        );
    }
    if let Some(g) = x.group.as_ref().and_then(|g| g.allowed.as_ref()) {
        out.push((
            "group",
            g.require.as_str(),
            vec![("record", g.entity.as_str())],
        ));
    }
    out
}

/// `a.b.c` as the path before the last name, and that name; a bare name has no path.
fn selection(e: &IdedExpr) -> Option<(Vec<&str>, &str)> {
    if let Expr::Ident(n) = &e.expr {
        return Some((vec![], n));
    }
    let Expr::Select(s) = &e.expr else {
        return None;
    };
    let mut path = vec![];
    let mut at = &s.operand;
    loop {
        match &at.expr {
            Expr::Select(x) => {
                path.push(x.field.as_str());
                at = &x.operand;
            }
            Expr::Ident(n) => {
                path.push(n.as_str());
                path.reverse();
                return Some((path, &s.field));
            }
            _ => return None,
        }
    }
}

/// `e`, or for `c ? a : b` what it may give: `a` and `b`.
fn given<'a>(e: &'a IdedExpr, out: &mut Vec<&'a IdedExpr>) {
    match &e.expr {
        Expr::Call(c) if c.func_name == operators::CONDITIONAL => {
            c.args.iter().skip(1).for_each(|x| given(x, out));
        }
        _ => out.push(e),
    }
}

/// The labels (`of` names one) that a call of `e` takes beside a written text: `==`, `in`, `startsWith`... An
/// expression the walk does not know is one too: it may hide a comparison.
fn compared(e: &IdedExpr, of: &dyn Fn(&IdedExpr) -> Option<String>) -> Vec<String> {
    let text = |x: &IdedExpr| match &x.expr {
        Expr::Literal(Val::String(s)) => !s.is_empty(),
        Expr::List(l) => l
            .elements
            .iter()
            .any(|y| matches!(&y.expr, Expr::Literal(Val::String(_)))),
        _ => false,
    };
    let joins = [
        operators::LOGICAL_AND,
        operators::LOGICAL_OR,
        operators::CONDITIONAL,
    ];
    let mut out = vec![];
    let walked = visit(e, &mut |x, _| {
        if let Expr::Call(c) = &x.expr
            && !joins.contains(&c.func_name.as_str())
        {
            let mut args = vec![];
            for x in c.target.iter().map(|t| &**t).chain(&c.args) {
                given(x, &mut args);
            }
            if args.iter().any(|a| text(a)) {
                out.extend(args.iter().filter_map(|a| of(a)));
            }
        }
        Ok(())
    });
    out.extend(walked.err().map(|e| format!("unread: {e}")));
    out
}
