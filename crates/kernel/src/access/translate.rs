//! Cedar residual (JSON policy form) to a condition tree. Moved from spike S2 and adapted to Postgres: values are
//! bound parameters, not quoted text. Any shape not listed here is an error, and an error denies (fail closed).
use std::collections::BTreeSet;

use serde_json::Value;

use crate::KernelError;
use crate::catalog::{AccessMap, Attr, AttrKind, Closure};

/// Condition over one resource row. Rendered to SQL by `render`.
#[derive(Debug, Clone, PartialEq)]
pub enum Cond {
    And(Box<Cond>, Box<Cond>),
    Or(Box<Cond>, Box<Cond>),
    Not(Box<Cond>),
    Cmp {
        op: CmpOp,
        l: Operand,
        r: Operand,
    },
    /// `resource has <attr>`.
    Has(Attr),
    /// `resource.<attr> in [ids]` over a closure table, or another entity's rows.
    InTree {
        attr: Attr,
        closure: Closure,
        ids: Vec<String>,
    },
    /// `[ids].contains(resource.<attr>)`: entities, or words on a text attribute.
    AnyOf {
        attr: Attr,
        ids: Vec<String>,
    },
    /// `resource.<attr>.contains("value")` on a list attribute.
    Holds {
        attr: Attr,
        value: String,
    },
    /// `resource.<attr>.isEmpty()` on a list attribute.
    Empty(Attr),
    If(Box<Cond>, Box<Cond>, Box<Cond>),
    /// A constant that still reads `attr`: an error when the attribute is absent (NULL), else `value`. Comparing
    /// an optional attribute with a literal of another type gives this, not a bare constant.
    Fixed {
        value: bool,
        attr: Attr,
    },
    /// One policy's condition: true only when it evaluates to true without an error (Cedar skips a policy whose
    /// condition errors, permit or forbid). Every residual policy is wrapped in one.
    Applies(Box<Cond>),
    /// The row's `column` names a row of `table` (its `id`) that `inner` holds on (blueprint `access.readers`): read
    /// where it is, in the kernel's own queries only.
    Parent {
        column: &'static str,
        table: &'static str,
        id: &'static str,
        tenant: &'static str,
        inner: Box<Cond>,
    },
    /// The multiple choice `column` holds `value`, or nothing at all when `unset`.
    Option {
        column: &'static str,
        value: String,
        unset: bool,
    },
    /// The row's `column` holds no value (`access.self_update.until_set`): read in the kernel's own queries only.
    Unset {
        column: &'static str,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Operand {
    Attr(Attr),
    Long(i64),
    Str(String),
    /// Entity literal: type and id.
    Ent(String, String),
    Arith(char, Box<Operand>, Box<Operand>),
}

/// Result of translating all residual policies for one principal and action.
#[derive(Debug, Clone, PartialEq)]
pub enum Residual {
    Always,
    Never,
    Conditional(Cond),
}

impl Residual {
    /// The rows both allow.
    pub(crate) fn and(self, other: Residual) -> Residual {
        match (self, other) {
            (Residual::Never, _) | (_, Residual::Never) => Residual::Never,
            (Residual::Always, r) | (r, Residual::Always) => r,
            (Residual::Conditional(a), Residual::Conditional(b)) => {
                Residual::Conditional(Cond::And(Box::new(a), Box::new(b)))
            }
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) enum Term {
    Bool(bool),
    Cond(Cond),
    Attr(Attr),
    Num(i64),
    Arith(Operand),
    Str(String),
    /// Entity literal: type and id. `Tenant::"u"` and `User::"u"` are different values.
    Ent(String, String),
    Set(Vec<Term>),
    Res,
}

fn shape(msg: impl Into<String>) -> KernelError {
    KernelError::AccessShape(msg.into())
}

fn lit(v: &Value) -> Result<Term, KernelError> {
    Ok(match v {
        Value::Bool(b) => Term::Bool(*b),
        Value::Number(n) => Term::Num(n.as_i64().ok_or_else(|| shape("non-integer number"))?),
        Value::String(s) => Term::Str(s.clone()),
        Value::Array(a) => Term::Set(a.iter().map(lit).collect::<Result<_, _>>()?),
        Value::Object(o) if o.contains_key("__entity") => Term::Ent(
            o["__entity"]["type"]
                .as_str()
                .ok_or_else(|| shape("entity without type"))?
                .to_string(),
            o["__entity"]["id"]
                .as_str()
                .ok_or_else(|| shape("entity without id"))?
                .to_string(),
        ),
        other => return Err(shape(format!("unsupported literal {other}"))),
    })
}

fn operand(t: Term) -> Result<Operand, KernelError> {
    Ok(match t {
        // A list has no order in Cedar and one in jsonb: only `contains` and `isEmpty` read it.
        Term::Attr(a) if a.kind == AttrKind::StringSet => {
            return Err(shape(format!("{} is a list, not a scalar", a.column)));
        }
        Term::Attr(a) => Operand::Attr(a),
        Term::Num(n) => Operand::Long(n),
        Term::Str(s) => Operand::Str(s),
        Term::Ent(t, s) => Operand::Ent(t, s),
        Term::Arith(o) => o,
        other => return Err(shape(format!("not a scalar: {other:?}"))),
    })
}

fn is_lit(t: &Term) -> bool {
    matches!(
        t,
        Term::Num(_) | Term::Str(_) | Term::Ent(..) | Term::Bool(_)
    )
}

fn lit_eq(a: &Term, b: &Term) -> Option<bool> {
    match (a, b) {
        (Term::Num(x), Term::Num(y)) => Some(x == y),
        (Term::Str(x), Term::Str(y)) => Some(x == y),
        (Term::Ent(tx, x), Term::Ent(ty, y)) => Some(tx == ty && x == y),
        (Term::Bool(x), Term::Bool(y)) => Some(x == y),
        _ => None,
    }
}

/// Ids of the entities in `t` that can match `at`: only entity literals of the attribute's own type. Strings and
/// entities of other types never equal an entity reference, so they are dropped (not compared as bare ids).
fn ids(t: Term, at: &Attr) -> Result<Vec<String>, KernelError> {
    let items = match t {
        Term::Set(v) => v,
        one @ (Term::Ent(..) | Term::Str(_)) => vec![one],
        o => return Err(shape(format!("not an id set: {o:?}"))),
    };
    let mut out = vec![];
    for x in items {
        match x {
            Term::Ent(ty, s) if at.ent_type == Some(ty.as_str()) => out.push(s),
            Term::Ent(..) | Term::Str(_) => {}
            o => return Err(shape(format!("set item {o:?}"))),
        }
    }
    Ok(out)
}

/// The words in `t` that can equal a text attribute; an entity or a number never does, so they are dropped.
fn words(t: Term) -> Result<Vec<String>, KernelError> {
    let Term::Set(items) = t else {
        return Err(shape(format!("not a set of words: {t:?}")));
    };
    items
        .into_iter()
        .filter_map(|x| match x {
            Term::Str(s) => Some(Ok(s)),
            x if is_lit(&x) => None,
            o => Some(Err(shape(format!("set item {o:?}")))),
        })
        .collect()
}

/// An attribute compared with a literal that can never be equal to it (another entity type, or another kind).
fn mismatched(a: &Term, b: &Term) -> Option<Attr> {
    let (at, l) = match (a, b) {
        (Term::Attr(at), l) | (l, Term::Attr(at)) if is_lit(l) => (at, l),
        _ => return None,
    };
    let differs = match l {
        Term::Ent(ty, _) => at.ent_type != Some(ty.as_str()),
        Term::Str(_) => at.kind != AttrKind::String,
        Term::Num(_) => !matches!(at.kind, AttrKind::Long | AttrKind::EpochSeconds),
        _ => true,
    };
    differs.then(|| at.clone())
}

/// A constant result that still reads `at` (see `Cond::Fixed`).
fn fixed(value: bool, at: Attr) -> Term {
    if at.nullable {
        Term::Cond(Cond::Fixed { value, attr: at })
    } else {
        Term::Bool(value)
    }
}

fn as_cond(t: Term) -> Result<Cond, KernelError> {
    match t {
        Term::Cond(c) => Ok(c),
        other => Err(shape(format!("not a condition: {other:?}"))),
    }
}

/// A constant or a condition; anything else (a scalar) is not a boolean.
fn boolean(t: Term) -> Result<Term, KernelError> {
    match t {
        Term::Bool(_) | Term::Cond(_) => Ok(t),
        other => Err(shape(format!("not a condition: {other:?}"))),
    }
}

pub(crate) fn and(a: Term, b: Term) -> Result<Term, KernelError> {
    Ok(match (a, b) {
        (Term::Bool(false), _) | (_, Term::Bool(false)) => Term::Bool(false),
        (Term::Bool(true), x) | (x, Term::Bool(true)) => boolean(x)?,
        (x, y) => Term::Cond(Cond::And(Box::new(as_cond(x)?), Box::new(as_cond(y)?))),
    })
}

pub(crate) fn or(a: Term, b: Term) -> Result<Term, KernelError> {
    Ok(match (a, b) {
        (Term::Bool(true), _) | (_, Term::Bool(true)) => Term::Bool(true),
        (Term::Bool(false), x) | (x, Term::Bool(false)) => boolean(x)?,
        (x, y) => Term::Cond(Cond::Or(Box::new(as_cond(x)?), Box::new(as_cond(y)?))),
    })
}

pub(crate) fn not(a: Term) -> Result<Term, KernelError> {
    Ok(match a {
        Term::Bool(b) => Term::Bool(!b),
        x => Term::Cond(Cond::Not(Box::new(as_cond(x)?))),
    })
}

fn attr<'m>(map: &'m AccessMap, name: &str) -> Result<&'m Attr, KernelError> {
    map.attrs
        .get(name)
        .ok_or_else(|| shape(format!("attribute without column: {name}")))
}

/// Translates one Cedar JSON expression. `shapes` collects the expression kinds seen (for reports and tests).
pub(crate) fn tr(
    e: &Value,
    map: &AccessMap,
    shapes: &mut BTreeSet<String>,
) -> Result<Term, KernelError> {
    let obj = e
        .as_object()
        .ok_or_else(|| shape("expression is not an object"))?;
    if obj.len() != 1 {
        return Err(shape("expression with several keys"));
    }
    let (k, v) = obj.iter().next().ok_or_else(|| shape("empty expression"))?;
    shapes.insert(k.clone());
    let bin = |shapes: &mut BTreeSet<String>| -> Result<(Term, Term), KernelError> {
        Ok((tr(&v["left"], map, shapes)?, tr(&v["right"], map, shapes)?))
    };
    Ok(match k.as_str() {
        "Value" => lit(v)?,
        "Var" if v == "resource" => Term::Res,
        // TPE leaves the resource as the extension call `unknown("resource")`. Any other unknown (a principal or
        // context value the request did not supply) is not something SQL can decide: fail closed.
        "unknown" => match v.as_array().map(|a| a.as_slice()) {
            Some([name]) if name.get("Value").and_then(Value::as_str) == Some("resource") => {
                Term::Res
            }
            _ => return Err(shape(format!("unknown other than the resource: {v}"))),
        },
        "Set" => Term::Set(
            v.as_array()
                .ok_or_else(|| shape("bad set"))?
                .iter()
                .map(|x| tr(x, map, shapes))
                .collect::<Result<_, _>>()?,
        ),
        "." => match tr(&v["left"], map, shapes)? {
            Term::Res => Term::Attr(attr(map, v["attr"].as_str().unwrap_or_default())?.clone()),
            o => return Err(shape(format!("attribute access on {o:?}"))),
        },
        "has" => match tr(&v["left"], map, shapes)? {
            Term::Res => Term::Cond(Cond::Has(
                attr(map, v["attr"].as_str().unwrap_or_default())?.clone(),
            )),
            o => return Err(shape(format!("has on {o:?}"))),
        },
        "&&" => {
            let (a, b) = bin(shapes)?;
            and(a, b)?
        }
        "||" => {
            let (a, b) = bin(shapes)?;
            or(a, b)?
        }
        "!" => not(tr(&v["arg"], map, shapes)?)?,
        "==" | "!=" => {
            let (a, b) = bin(shapes)?;
            let neg = k == "!=";
            if let Some(x) = lit_eq(&a, &b) {
                return Ok(Term::Bool(x != neg));
            }
            if is_lit(&a) && is_lit(&b) {
                return Ok(Term::Bool(neg));
            }
            if let Some(at) = mismatched(&a, &b) {
                return Ok(fixed(neg, at));
            }
            let op = if neg { CmpOp::Ne } else { CmpOp::Eq };
            Term::Cond(Cond::Cmp {
                op,
                l: operand(a)?,
                r: operand(b)?,
            })
        }
        "<" | "<=" | ">" | ">=" => {
            let (a, b) = bin(shapes)?;
            if let (Term::Num(x), Term::Num(y)) = (&a, &b) {
                return Ok(Term::Bool(match k.as_str() {
                    "<" => x < y,
                    "<=" => x <= y,
                    ">" => x > y,
                    _ => x >= y,
                }));
            }
            let op = match k.as_str() {
                "<" => CmpOp::Lt,
                "<=" => CmpOp::Le,
                ">" => CmpOp::Gt,
                _ => CmpOp::Ge,
            };
            Term::Cond(Cond::Cmp {
                op,
                l: operand(a)?,
                r: operand(b)?,
            })
        }
        "+" | "-" | "*" => {
            let (a, b) = bin(shapes)?;
            if let (Term::Num(x), Term::Num(y)) = (&a, &b) {
                // Cedar errors on overflow; fail closed rather than wrap.
                let r = match k.as_str() {
                    "+" => x.checked_add(*y),
                    "-" => x.checked_sub(*y),
                    _ => x.checked_mul(*y),
                };
                return Ok(Term::Num(r.ok_or_else(|| shape("overflow"))?));
            }
            let op = k.chars().next().unwrap_or('+');
            Term::Arith(Operand::Arith(
                op,
                Box::new(operand(a)?),
                Box::new(operand(b)?),
            ))
        }
        // Hierarchy: only attributes with a closure table are hierarchical.
        "in" => {
            let (a, b) = bin(shapes)?;
            match a {
                Term::Attr(at) => {
                    let of_people = at.people.as_deref();
                    let units = || map.closures.iter().find(|c| c.column == at.column);
                    let closure = of_people.or_else(units).cloned().ok_or_else(|| {
                        shape(format!("`in` on {} without closure table", at.column))
                    })?;
                    let set = ids(
                        b,
                        &Attr {
                            ent_type: closure.above_type,
                            ..at.clone()
                        },
                    )?;
                    if set.is_empty() {
                        fixed(false, at)
                    } else {
                        Term::Cond(Cond::InTree {
                            attr: at,
                            closure,
                            ids: set,
                        })
                    }
                }
                o => return Err(shape(format!("`in` on {o:?} is not supported"))),
            }
        }
        "contains" => {
            let (a, b) = bin(shapes)?;
            if let Term::Attr(at) = a {
                return match b {
                    Term::Str(value) if at.kind == AttrKind::StringSet => {
                        Ok(Term::Cond(Cond::Holds { attr: at, value }))
                    }
                    o => Err(shape(format!("{} contains {o:?}", at.column))),
                };
            }
            match b {
                Term::Attr(at) => {
                    let set = if at.kind == AttrKind::String {
                        words(a)?
                    } else {
                        ids(a, &at)?
                    };
                    if set.is_empty() {
                        fixed(false, at)
                    } else {
                        Term::Cond(Cond::AnyOf { attr: at, ids: set })
                    }
                }
                o => return Err(shape(format!("contains of {o:?}"))),
            }
        }
        "isEmpty" => match tr(&v["arg"], map, shapes)? {
            Term::Attr(at) if at.kind == AttrKind::StringSet => Term::Cond(Cond::Empty(at)),
            o => return Err(shape(format!("isEmpty of {o:?}"))),
        },
        "if-then-else" => {
            let c = tr(&v["if"], map, shapes)?;
            let t = tr(&v["then"], map, shapes)?;
            let f = tr(&v["else"], map, shapes)?;
            match c {
                Term::Bool(true) => t,
                Term::Bool(false) => f,
                c => Term::Cond(Cond::If(
                    Box::new(as_cond(c)?),
                    Box::new(bool_cond(t)?),
                    Box::new(bool_cond(f)?),
                )),
            }
        }
        other => return Err(shape(format!("unsupported expression `{other}`"))),
    })
}

/// Branches of `if` may be constants; turn them into conditions so `CASE` has something to return.
fn bool_cond(t: Term) -> Result<Cond, KernelError> {
    match t {
        Term::Bool(b) => Ok(Cond::Cmp {
            op: if b { CmpOp::Eq } else { CmpOp::Ne },
            l: Operand::Long(1),
            r: Operand::Long(1),
        }),
        x => as_cond(x),
    }
}

/// One residual policy (Cedar JSON) to a term: scope plus every when/unless clause.
pub(crate) fn policy(
    p: &Value,
    map: &AccessMap,
    shapes: &mut BTreeSet<String>,
) -> Result<Term, KernelError> {
    // Principal and action are known, so TPE has decided their scope. The resource scope must be "all" or
    // "is <entity type>"; anything else fails closed.
    match p["resource"]["op"].as_str() {
        Some("All") => {}
        Some("is")
            if p["resource"]["entity_type"] == map.entity_type
                && p["resource"].get("in").is_none() => {}
        other => return Err(shape(format!("resource scope {other:?} not supported"))),
    }
    let mut acc = Term::Bool(true);
    // A policy always has a (possibly empty) `conditions` array. A residual without one is malformed, and must not
    // read as "no conditions", which would grant everything.
    let conds = p["conditions"]
        .as_array()
        .ok_or_else(|| shape("residual without a conditions array"))?;
    for c in conds {
        let t = tr(&c["body"], map, shapes)?;
        let t = match c["kind"].as_str() {
            Some("when") => t,
            Some("unless") => not(t)?,
            other => return Err(shape(format!("condition kind {other:?}"))),
        };
        acc = and(acc, t)?;
    }
    Ok(match acc {
        Term::Cond(c) => Term::Cond(Cond::Applies(Box::new(c))),
        other => other,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A row that meets one of two conditions is not read: both stay in the answer.
    #[test]
    fn both_residuals_must_allow_a_row() {
        let c = |n: i64| Cond::Cmp {
            op: CmpOp::Eq,
            l: Operand::Long(n),
            r: Operand::Long(0),
        };
        let one = |n| Residual::Conditional(c(n));
        assert_eq!(
            one(1).and(one(2)),
            Residual::Conditional(Cond::And(Box::new(c(1)), Box::new(c(2)))),
            "ONE CONDITION was enough"
        );
        for r in [Residual::Always, Residual::Never, one(1)] {
            assert_eq!(Residual::Always.and(r.clone()), r);
            assert_eq!(r.clone().and(Residual::Always), r);
            assert_eq!(Residual::Never.and(r.clone()), Residual::Never);
            assert_eq!(r.and(Residual::Never), Residual::Never);
        }
    }
}
