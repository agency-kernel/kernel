//! Load check of relations read with `read: facts` (`RelationRead::Facts`): a record rule judges a person by the one
//! record about them that the writer may not see (whether a provider's background check holds, asked by staff of
//! another site). The writer chooses the person, so what the answer can tell is kept small: at most one record, by a
//! unique field; only the fields in `shows`, each a yes or no, a date or a time and none internal, and nothing else of
//! the record is there for the rule; and only record rules with `on_set` read it, so a refusal is always the
//! answer to the writer's own change, never a guard's flag shown on a list.
use cel_parser::ast::{Expr, IdedExpr};
use cel_parser::reference::Val;

use crate::model::{Blueprint, FieldType, RelationDecl};

pub(crate) fn check(
    b: &Blueprint,
    target: &Blueprint,
    rel: &str,
    r: &RelationDecl,
) -> Result<(), String> {
    let at = |what: String| Err(format!("relation {rel} (read: facts): {what}"));
    let one = target
        .indexes
        .iter()
        .any(|i| i.unique && i.where_eq.is_empty() && i.columns == ["tenant_id", r.to.as_str()]);
    if r.many || !one || !r.where_eq.is_empty() || !r.also.is_empty() || r.through.is_some() {
        return at(format!(
            "one record by a unique field of {}, with no where, also or through",
            r.entity
        ));
    }
    if r.shows.is_empty() {
        return at("shows names the fields read".into());
    }
    // A record whose readers the agency lists (`access.readers`, a health need) says nothing to anyone else.
    if target.access.iter().any(|a| a.readers.is_some()) {
        return at(format!("{} is for its listed readers only", r.entity));
    }
    let internal = |f: &String| target.access.iter().any(|a| a.internal.contains(f));
    for f in &r.shows {
        let small = target.field(f).is_some_and(|x| {
            matches!(
                x.ty,
                FieldType::Bool | FieldType::Date | FieldType::Timestamp
            )
        });
        if !small || internal(f) {
            return at(format!(
                "shows {f}: not a bool, date or timestamp field of {}, or internal",
                r.entity
            ));
        }
    }
    crate::visible::rules_on_set_only(b, rel).or_else(at)?;
    for rule in &b.rules {
        let e = crate::cel::parse(&rule.require).map_err(|e| e.to_string())?;
        only_shown(&e, rel, r).or_else(|e| at(format!("rule {:?} {e}", rule.require)))?;
    }
    Ok(())
}

/// Every use of `related.<rel>` is `related.<rel>.<field>` with a field in `shows`, or its comparison with null. Any
/// other (an index, a function's argument, the record compared with something) could read a field by a name the check
/// does not see, and is refused.
fn only_shown(e: &IdedExpr, rel: &str, r: &RelationDecl) -> Result<(), String> {
    let mut uses = 0usize;
    let mut fine = 0usize;
    crate::visible::visit(e, &mut |x, _| {
        if crate::visible::is_rel(x, rel) {
            uses += 1;
        }
        match &x.expr {
            Expr::Select(s) if crate::visible::is_rel(&s.operand, rel) => {
                if !r.shows.contains(&s.field) {
                    return Err(format!("reads {}, not in shows", s.field));
                }
                fine += 1;
            }
            Expr::Call(c) if matches!(c.func_name.as_str(), "_==_" | "_!=_") => {
                let null = |a: &IdedExpr| matches!(&a.expr, Expr::Literal(Val::Null));
                if let [a, b] = c.args.as_slice()
                    && ((crate::visible::is_rel(a, rel) && null(b))
                        || (crate::visible::is_rel(b, rel) && null(a)))
                {
                    fine += 1;
                }
            }
            _ => {}
        }
        Ok(())
    })?;
    if uses == fine {
        Ok(())
    } else {
        Err(format!(
            "uses related.{rel} other than as related.{rel}.<field> or against null"
        ))
    }
}
