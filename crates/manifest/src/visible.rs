//! Load check of relations read with `read: visible` (`RelationRead::Visible`): the kernel reads only the rows the
//! writer sees, and a hidden row neither refuses the write nor counts. That keeps the answer free of hidden data only
//! when the relation is asked one question: does a visible row match? So it is read by record rules only (no guard,
//! lock, `set`, derived rule, timer or cascade), and each of its uses in those rules is the range of an `exists`
//! that no negation, comparison, `size`, `all`, `filter`/`map`, function argument or ternary condition
//! wraps (inside a predicate or a ternary branch is fine). Anything else is refused here, naming the relation: a
//! hidden row could then make the writer fail where a visible one would not, or pass where it should not. Only
//! `exists` (never `exists_one`: "exactly one visible" is not "exactly one"); every rule reading the relation has
//! `on_set` (so it is never a dependent's invariant, re-checked with the kernel's rights); and while a blueprint has a
//! visible relation, `related` appears only as `related.<name>` (an index `related['x']` names no relation the check
//! could see). The walk lists the expression kinds it knows and refuses any other (fail closed).
use cel_parser::ast::{EntryExpr, Expr, IdedExpr};
use cel_parser::reference::Val;

use crate::model::Blueprint;

/// Every expression of `b` other than its record rules, with where it is.
pub(crate) fn other_expressions(b: &Blueprint) -> Vec<(String, &str)> {
    let mut out: Vec<(String, &str)> = vec![];
    for (name, c) in &b.commands {
        for g in &c.guards {
            out.push((format!("command {name} guard"), g.require.as_str()));
        }
        for w in c.requires_when.iter().filter_map(|w| w.only_if.as_ref()) {
            out.push((format!("command {name} requires_when"), w.as_str()));
        }
        for (f, e) in &c.set {
            out.push((format!("command {name} set {f}"), e.as_str()));
        }
    }
    for l in &b.locks {
        out.push(("lock".into(), l.when.as_str()));
    }
    // A timer's condition is decided by the system timer, which reads relations whoever wrote the record.
    for t in &b.timers {
        out.push((format!("timer {}", t.id), t.when.as_str()));
    }
    let mut derived: Vec<&crate::model::Derived> = b.derived.iter().collect();
    if let Some(v) = &b.variants {
        derived.extend(v.list.iter().filter_map(|x| x.derived.as_ref()));
    }
    for d in derived {
        for r in &d.rules {
            out.push((format!("derived {}", r.state), r.when.as_str()));
        }
    }
    for r in b.marks.iter().flat_map(|k| &k.rules) {
        out.extend(r.expressions().map(|x| (format!("mark {}", r.value), x)));
    }
    out
}

pub(crate) fn check(b: &Blueprint, rel: &str) -> Result<(), String> {
    let at = |what: String| format!("relation {rel} (read: visible): {what}");
    rules_on_set_only(b, rel).map_err(at)?;
    for r in &b.rules {
        let e = crate::cel::parse(&r.require).map_err(|e| at(e.to_string()))?;
        if names(&e, rel).map_err(at)? {
            walk(&e, rel, false).map_err(|e| at(format!("rule {:?}: {e}", r.require)))?;
        }
    }
    Ok(())
}

/// `rel` is read by record rules with `on_set` and nothing else: no guard, lock, `set`, derived rule, timer or cascade.
pub(crate) fn rules_on_set_only(b: &Blueprint, rel: &str) -> Result<(), String> {
    if b.cascades.iter().any(|c| c.follows(rel)) {
        return Err("a cascade's relation".into());
    }
    for (where_, src) in other_expressions(b) {
        let e = crate::cel::parse(src).map_err(|e| format!("{where_}: {e}"))?;
        if names(&e, rel).map_err(|e| format!("{where_}: {e}"))? {
            return Err(format!("read by {where_}; record rules only"));
        }
    }
    for r in &b.rules {
        let e = crate::cel::parse(&r.require).map_err(|e| e.to_string())?;
        let reads = names(&e, rel).map_err(|e| format!("rule {:?}: {e}", r.require))?;
        if reads && r.on_set.is_empty() {
            return Err(format!("rule {:?} has no on_set", r.require));
        }
    }
    Ok(())
}

/// Whether `e` reads `related.<rel>`. A bare `related` (not the operand of a field selection, an index for
/// example) is refused: it could reach the relation by a name the check does not see.
fn names(e: &IdedExpr, rel: &str) -> Result<bool, String> {
    let mut found = false;
    visit(e, &mut |x, parent_selects| {
        match &x.expr {
            Expr::Ident(n) if n == "related" && !parent_selects => {
                return Err("`related` used other than as related.<name>".to_string());
            }
            _ => {}
        }
        if is_rel(x, rel) {
            found = true;
        }
        Ok(())
    })?;
    Ok(found)
}

/// Visits every node of `e` (fail closed: an expression kind this module does not list is refused). The flag tells
/// whether the node is the operand of a field selection.
pub(crate) fn visit(
    e: &IdedExpr,
    f: &mut dyn FnMut(&IdedExpr, bool) -> Result<(), String>,
) -> Result<(), String> {
    fn go(
        e: &IdedExpr,
        selected: bool,
        f: &mut dyn FnMut(&IdedExpr, bool) -> Result<(), String>,
    ) -> Result<(), String> {
        f(e, selected)?;
        match &e.expr {
            Expr::Ident(_) | Expr::Literal(_) => Ok(()),
            Expr::Select(s) => go(&s.operand, true, f),
            Expr::Call(c) => {
                if let Some(t) = &c.target {
                    go(t, false, f)?;
                }
                c.args.iter().try_for_each(|a| go(a, false, f))
            }
            Expr::Comprehension(c) => [
                &c.iter_range,
                &c.accu_init,
                &c.loop_cond,
                &c.loop_step,
                &c.result,
            ]
            .into_iter()
            .try_for_each(|x| go(x, false, f)),
            Expr::List(l) => l.elements.iter().try_for_each(|x| go(x, false, f)),
            Expr::Map(m) => m.entries.iter().try_for_each(|en| match &en.expr {
                EntryExpr::MapEntry(me) => {
                    go(&me.key, false, f)?;
                    go(&me.value, false, f)
                }
                _ => Err("an expression kind the check does not know".into()),
            }),
            _ => Err("an expression kind the check does not know".into()),
        }
    }
    go(e, false, f)
}

/// `related.<rel>`, the expression the relation's rows come from.
pub(crate) fn is_rel(e: &IdedExpr, rel: &str) -> bool {
    matches!(&e.expr, Expr::Select(s)
        if s.field == rel && matches!(&s.operand.expr, Expr::Ident(n) if n == "related"))
}

/// The macro a comprehension comes from, by its accumulator: `exists` starts false (`exists_one` at 0, `all` true,
/// `filter` and `map` a list).
fn exists_like(c: &cel_parser::ast::ComprehensionExpr) -> bool {
    matches!(&c.accu_init.expr, Expr::Literal(Val::Boolean(false)))
}

/// Refuses a use of `related.<rel>` that is not the range of an `exists` in a positive position.
/// `neg`: the position is not positive (under `!`, a comparison, `size`, `all`, `filter`, a function argument or a
/// ternary condition).
fn walk(e: &IdedExpr, rel: &str, neg: bool) -> Result<(), String> {
    if is_rel(e, rel) {
        return Err("used other than as the range of exists".into());
    }
    match &e.expr {
        Expr::Comprehension(c) => {
            let positive_exists = exists_like(c);
            if is_rel(&c.iter_range, rel) {
                if !positive_exists {
                    return Err("exists_one, all, filter or map over it".into());
                }
                if neg {
                    return Err("an exists under a negation, comparison, size or condition".into());
                }
            } else {
                walk(&c.iter_range, rel, neg || !positive_exists)?;
            }
            let inner = neg || !positive_exists;
            for x in [&c.accu_init, &c.loop_cond, &c.loop_step, &c.result] {
                walk(x, rel, inner)?;
            }
            Ok(())
        }
        Expr::Call(c) => {
            let name = c.func_name.as_str();
            let args: Vec<&IdedExpr> = c.target.iter().map(|t| &**t).chain(c.args.iter()).collect();
            match name {
                "_&&_" | "_||_" => args.iter().try_for_each(|a| walk(a, rel, neg)),
                "_?_:_" => {
                    walk(args[0], rel, true)?;
                    args[1..].iter().try_for_each(|a| walk(a, rel, neg))
                }
                // Negations, comparisons, size and any other function: never a positive position.
                _ => args.iter().try_for_each(|a| walk(a, rel, true)),
            }
        }
        Expr::Select(s) => walk(&s.operand, rel, true),
        Expr::List(l) => l.elements.iter().try_for_each(|x| walk(x, rel, true)),
        Expr::Map(m) => m.entries.iter().try_for_each(|en| match &en.expr {
            EntryExpr::MapEntry(me) => {
                walk(&me.key, rel, true)?;
                walk(&me.value, rel, true)
            }
            _ => Err("an expression kind the check does not know".into()),
        }),
        Expr::Ident(_) | Expr::Literal(_) => Ok(()),
        _ => Err("an expression kind the check does not know".into()),
    }
}

/// A relation whose `on` is a list of references (a membership's scope): many, read by the caller, and asked by record
/// rules on the moment a field is set only. A rule that must always hold is checked again from the related record,
/// which finds its readers by one id; so do cascades.
pub(crate) fn list_relation(
    b: &Blueprint,
    rel: &str,
    r: &crate::model::RelationDecl,
) -> Result<(), String> {
    let at = |what: String| format!("relation {rel} (on a list): {what}");
    if !r.many || r.through.is_some() || r.read != crate::model::RelationRead::Caller {
        return Err(at("many, read by the caller, without through".into()));
    }
    if (b.cascades.iter()).any(|c| c.follows(rel)) {
        return Err(at("a cascade's relation".into()));
    }
    // Any use counts, `size` included, and an expression the walk cannot follow counts as one.
    let reads = |src: &str| crate::cel::parse(src).map_or(true, |e| names(&e, rel).unwrap_or(true));
    if let Some((what, _)) = (other_expressions(b).into_iter()).find(|(_, src)| reads(src)) {
        return Err(at(format!("read by {what}; record rules only")));
    }
    if b.rules
        .iter()
        .any(|r| r.on_set.is_empty() && reads(&r.require))
    {
        return Err(at("read by a rule that must always hold".into()));
    }
    Ok(())
}
