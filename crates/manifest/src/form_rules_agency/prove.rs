//! What a condition can meet (ADR 033 decision 19), field by field on each of its alternatives. It may miss a condition
//! that cannot hold, and never says so of one that can. One that holds only because a part of it fails counts as one
//! that cannot: nobody means it.
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::rc::Rc;

use cel_parser::ast::{Expr, IdedExpr};
use cel_parser::reference::Val;

use super::check::Scope;
use crate::cel;
use crate::form_rules::values;
use crate::model::{Field, FieldType};

/// The condition has more alternatives than the platform reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TooMany;

/// What one part of an alternative asks of one value.
#[derive(Debug, Clone)]
pub(super) enum Needs {
    Null,
    Value,
    OneOf(Vec<Val>),
    NoneOf(Vec<Val>),
    /// Past this one, or at it when `true`.
    Above(Val, bool),
    Below(Val, bool),
    /// A list with this value in it, or without.
    Holds(Val),
    Lacks(Val),
}

/// By the value read, as it is written: `record.kind`, `related.level.code`, `size(record.modes)`.
pub(super) type Alternative = Vec<(String, Needs)>;

type Found = Result<Rc<Vec<Alternative>>, TooMany>;

/// What it reads of conditions, each text once.
pub(super) struct Proofs<'a> {
    scope: &'a Scope<'a>,
    /// The most alternatives of one condition.
    max: usize,
    /// How many alternatives it may still try, when that is counted: a set within every limit cannot make a check long.
    left: Option<Cell<usize>>,
    read: RefCell<BTreeMap<String, Found>>,
}

impl<'a> Proofs<'a> {
    /// Of single conditions: their length is limited, and so is their number.
    pub(super) fn each(scope: &'a Scope<'a>, max: usize) -> Self {
        Proofs {
            scope,
            max,
            left: None,
            read: RefCell::default(),
        }
    }

    /// Of conditions two by two, as many tries for them all as the longest two may take together.
    pub(super) fn together(scope: &'a Scope<'a>, max: usize) -> Self {
        Proofs {
            left: Some(Cell::new(max * max)),
            ..Self::each(scope, max)
        }
    }

    /// The ways `src` can hold, none when it never does.
    pub(super) fn alternatives(&self, src: &str) -> Found {
        if let Some(known) = self.read.borrow().get(src) {
            return known.clone();
        }
        // Parsed before, by whoever asks.
        let found = cel::parse(src).map_or_else(|_| Ok(vec![]), |e| self.ways(&e, true));
        let found = found.map(Rc::new);
        self.read.borrow_mut().insert(src.into(), found.clone());
        found
    }

    /// Can `b` hold on a record where `a` does? Yes as well when `b` never does by itself.
    pub(super) fn meet(&self, a: &str, b: &str) -> Result<bool, TooMany> {
        let (a, b) = (self.alternatives(a)?, self.alternatives(b)?);
        if b.is_empty() {
            return Ok(true);
        }
        for a in a.iter() {
            for b in b.iter() {
                if self.can(&[a.as_slice(), b].concat())? {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// Can one record give all that an alternative asks?
    fn can(&self, all: &Alternative) -> Result<bool, TooMany> {
        if let Some(left) = &self.left {
            left.set(left.get().checked_sub(1).ok_or(TooMany)?);
        }
        Ok(can(self.scope, all))
    }

    fn ways(&self, e: &IdedExpr, yes: bool) -> Result<Vec<Alternative>, TooMany> {
        match &e.expr {
            Expr::Literal(Val::Boolean(b)) if *b == yes => Ok(vec![vec![]]),
            Expr::Literal(Val::Boolean(_)) => Ok(vec![]),
            Expr::Call(c) if c.func_name == "!_" => self.ways(&c.args[0], !yes),
            Expr::Call(c) if ["_&&_", "_||_"].contains(&c.func_name.as_str()) => {
                let each = c.args.iter().map(|x| self.ways(x, yes));
                let each = each.collect::<Result<Vec<_>, _>>()?;
                // `!(a && b)` is `!a || !b`.
                if (c.func_name == "_||_") == yes {
                    let any = each.concat();
                    return if any.len() > self.max {
                        Err(TooMany)
                    } else {
                        Ok(any)
                    };
                }
                let mut out: Vec<Alternative> = vec![vec![]];
                for side in each {
                    let mut both = vec![];
                    for (a, b) in out.iter().flat_map(|a| side.iter().map(move |b| (a, b))) {
                        let one = [a.as_slice(), b.as_slice()].concat();
                        if self.can(&one)? {
                            both.push(one);
                        }
                        if both.len() > self.max {
                            return Err(TooMany);
                        }
                    }
                    out = both;
                }
                Ok(out)
            }
            _ => {
                let one = part(self.scope, e, yes);
                Ok(if self.can(&one)? { vec![one] } else { vec![] })
            }
        }
    }
}

/// Nobody, and meant so: the literal, whatever is around it.
pub(super) fn is_false(src: &str) -> bool {
    cel::parse(src).is_ok_and(|e| matches!(e.expr, Expr::Literal(Val::Boolean(false))))
}

/// The name of a value an expression reads, `None` for anything else.
fn name(e: &IdedExpr) -> Option<String> {
    match &e.expr {
        Expr::Ident(n) => Some(n.clone()),
        Expr::Select(s) => Some(format!("{}.{}", name(&s.operand)?, s.field)),
        Expr::Call(c) if c.func_name == "size" => Some(format!("size({})", name(&c.args[0])?)),
        _ => None,
    }
}

/// What a comparison, or a yes/no read by itself, asks when it is `yes`, or is not. Nothing for one that is not
/// understood: it can be.
fn part(scope: &Scope, e: &IdedExpr, yes: bool) -> Alternative {
    let mut out: Alternative = vec![];
    if let Some(n) = name(e) {
        out.push((n, Needs::OneOf(vec![Val::Boolean(yes)])));
    }
    if let Expr::Call(c) = &e.expr
        && let [l, r] = c.args.as_slice()
    {
        out = compared(&c.func_name, l, r, yes);
    }
    // To read a value of a linked record, or to count a list, takes the record and the list.
    let mut at = 0;
    while let Some((n, needs)) = out.get(at).cloned() {
        at += 1;
        if let Some(list) = n.strip_prefix("size(").and_then(|n| n.strip_suffix(')')) {
            out.push((list.to_string(), Needs::Value));
        }
        let Some(link) = n.strip_prefix("related.") else {
            continue;
        };
        match link.split_once('.') {
            Some((rel, _)) => out.push((format!("related.{rel}"), Needs::Value)),
            None if matches!(needs, Needs::Value) => {
                let rel = scope.b.relations.get(link);
                out.extend(rel.map(|r| (format!("record.{}", r.on), Needs::Value)));
            }
            None => {}
        }
    }
    out
}

fn compared(op: &str, l: &IdedExpr, r: &IdedExpr, yes: bool) -> Alternative {
    let (Some(n), other) = (name(l), r) else {
        return match (&l.expr, name(r)) {
            (Expr::Literal(v), Some(list)) if op == "@in" => {
                let v = v.clone();
                vec![(
                    list,
                    if yes {
                        Needs::Holds(v)
                    } else {
                        Needs::Lacks(v)
                    },
                )]
            }
            // `5 < record.n` is `record.n > 5`.
            (Expr::Literal(_), Some(_)) => {
                let turned = match op {
                    "_<_" => "_>_",
                    "_<=_" => "_>=_",
                    "_>_" => "_<_",
                    "_>=_" => "_<=_",
                    same => same,
                };
                compared(turned, r, l, yes)
            }
            _ => vec![],
        };
    };
    let one = match (&other.expr, op) {
        (Expr::Literal(Val::Null), "_==_" | "_!=_") => {
            if (op == "_==_") == yes {
                Needs::Null
            } else {
                Needs::Value
            }
        }
        (Expr::Literal(v), "_==_" | "_!=_") => {
            let v = vec![v.clone()];
            if (op == "_==_") == yes {
                Needs::OneOf(v)
            } else {
                Needs::NoneOf(v)
            }
        }
        (Expr::List(list), "@in") => {
            let each = list.elements.iter().filter_map(|x| match &x.expr {
                Expr::Literal(v) => Some(v.clone()),
                _ => None,
            });
            let each = each.collect();
            if yes {
                Needs::OneOf(each)
            } else {
                Needs::NoneOf(each)
            }
        }
        (Expr::Literal(v), _) => {
            let v = v.clone();
            match (op, yes) {
                ("_<_", true) | ("_>=_", false) => Needs::Below(v, false),
                ("_<=_", true) | ("_>_", false) => Needs::Below(v, true),
                ("_>_", true) | ("_<=_", false) => Needs::Above(v, false),
                ("_>=_", true) | ("_<_", false) => Needs::Above(v, true),
                _ => return vec![],
            }
        }
        // Two values read: they can be anything, and only equality takes one that is missing. So does "not in the
        // list" for the value looked for, never for the list.
        (_, "_==_" | "_!=_") => return vec![],
        (_, "@in") if !yes => {
            return name(other).map(|o| (o, Needs::Value)).into_iter().collect();
        }
        // The engine orders two that are missing as well.
        (_, "_<_" | "_<=_" | "_>_" | "_>=_") => return vec![],
        // "In the list": both are there.
        _ => {
            let two = [Some(n), name(other)].into_iter().flatten();
            return two.map(|n| (n, Needs::Value)).collect();
        }
    };
    vec![(n, one)]
}

/// The order of two literals of one kind.
fn order(a: &Val, b: &Val) -> Option<Ordering> {
    let int = |v: &Val| match v {
        Val::Int(n) => Some(i128::from(*n)),
        Val::UInt(n) => Some(i128::from(*n)),
        _ => None,
    };
    if let (Some(a), Some(b)) = (int(a), int(b)) {
        return Some(a.cmp(&b));
    }
    let number = |v: &Val| match v {
        Val::Int(n) => Some(*n as f64),
        Val::UInt(n) => Some(*n as f64),
        Val::Double(n) => Some(*n),
        _ => None,
    };
    match (a, b) {
        (Val::String(a), Val::String(b)) => Some(a.cmp(b)),
        (Val::Boolean(a), Val::Boolean(b)) => Some(a.cmp(b)),
        (Val::Null, Val::Null) => Some(Ordering::Equal),
        _ => number(a)?.partial_cmp(&number(b)?),
    }
}

fn among(v: &Val, list: &[Val]) -> bool {
    list.iter().any(|x| order(v, x) == Some(Ordering::Equal))
}

/// Can one record give all that an alternative asks?
fn can(scope: &Scope, all: &Alternative) -> bool {
    let mut by_name: BTreeMap<&str, Vec<&Needs>> = BTreeMap::new();
    for (n, needs) in all {
        by_name.entry(n).or_default().push(needs);
    }
    by_name.iter().all(|(n, needs)| {
        let list = n.strip_prefix("size(").and_then(|n| n.strip_suffix(')'));
        let held = list.and_then(|l| by_name.get(l)).map_or(0, |of| {
            let mut held: Vec<Val> = vec![];
            for x in of {
                if let Needs::Holds(v) = x
                    && !among(v, &held)
                {
                    held.push(v.clone());
                }
            }
            held.len()
        });
        null_fits(needs) || value_fits(scope, n, needs, held)
    })
}

fn null_fits(needs: &[&Needs]) -> bool {
    needs.iter().all(|x| match x {
        Needs::Null => true,
        Needs::OneOf(l) => among(&Val::Null, l),
        Needs::NoneOf(l) => !among(&Val::Null, l),
        _ => false,
    })
}

/// `held`: how many values the list holds at least, when `name` is its size.
fn value_fits(scope: &Scope, name: &str, needs: &[&Needs], held: usize) -> bool {
    let fits = |v: &Val| {
        needs.iter().all(|x| match x {
            Needs::Null => false,
            Needs::OneOf(l) => among(v, l),
            Needs::NoneOf(l) => !among(v, l),
            Needs::Above(w, at) => order(v, w).is_none_or(|o| o.is_gt() || (*at && o.is_eq())),
            Needs::Below(w, at) => order(v, w).is_none_or(|o| o.is_lt() || (*at && o.is_eq())),
            Needs::Value | Needs::Holds(_) | Needs::Lacks(_) => true,
        })
    };
    let size = name.starts_with("size(");
    let named = needs.iter().find_map(|x| match x {
        Needs::OneOf(l) => Some(l.clone()),
        _ => None,
    });
    if let Some(all) = named.or_else(|| known(scope, name)) {
        let enough =
            |v: &Val| !size || order(v, &Val::Int(held as i64)).is_none_or(Ordering::is_ge);
        return all
            .iter()
            .any(|v| !matches!(v, Val::Null) && enough(v) && fits(v));
    }
    let clash = needs.iter().any(|x| match x {
        Needs::Null => true,
        Needs::Holds(v) => needs
            .iter()
            .any(|y| matches!(y, Needs::Lacks(w) if among(v, std::slice::from_ref(w)))),
        _ => false,
    });
    !clash && range_fits(needs, size.then_some(held), size || whole(scope, name))
}

/// Is there a value between the bounds? `whole`: only whole numbers count.
fn range_fits(needs: &[&Needs], least: Option<usize>, whole: bool) -> bool {
    let least = least.map(|n| Needs::Above(Val::Int(n as i64), true));
    let all = || needs.iter().copied().chain(&least);
    all().all(|low| {
        let Needs::Above(l, l_at) = low else {
            return true;
        };
        all().all(|high| {
            let Needs::Below(h, h_at) = high else {
                return true;
            };
            if let (true, Val::Int(l), Val::Int(h)) = (whole, l, h) {
                let first = i128::from(*l) + i128::from(!l_at);
                let last = i128::from(*h) - i128::from(!h_at);
                // One number left, and not that one.
                let barred = |n: i128| {
                    needs.iter().any(|x| matches!(x, Needs::NoneOf(v) if v.iter().any(|v| matches!(v, Val::Int(v) if i128::from(*v) == n))))
                };
                return first <= last && !(first == last && barred(first));
            }
            match order(l, h) {
                Some(Ordering::Less) | None => true,
                Some(Ordering::Equal) => *l_at && *h_at,
                Some(Ordering::Greater) => false,
            }
        })
    })
}

/// The field a name reads: the record's own, or a linked record's.
fn field<'a>(scope: &'a Scope, name: &str) -> Option<(&'a crate::model::Blueprint, &'a Field)> {
    if let Some(f) = name.strip_prefix("record.") {
        return Some((&scope.b, scope.b.field(f)?));
    }
    let (rel, f) = name.strip_prefix("related.")?.split_once('.')?;
    let of = scope.m.blueprint(&scope.b.relations.get(rel)?.entity)?;
    Some((of, of.field(f)?))
}

/// Every value the field or the input can hold, when they are declared.
fn known(scope: &Scope, name: &str) -> Option<Vec<Val>> {
    let text = |l: Vec<&str>| {
        let l = l.into_iter().map(|v| Val::String(v.to_string()));
        Some(l.collect::<Vec<_>>()).filter(|l| !l.is_empty())
    };
    let of = |ty: FieldType, l: Vec<&str>| match ty {
        FieldType::Bool => Some(vec![Val::Boolean(true), Val::Boolean(false)]),
        FieldType::Json => None,
        _ => text(l),
    };
    if let Some(i) = name.strip_prefix("inputs.") {
        let i = scope.command?.inputs.iter().find(|x| x.name == i)?;
        return of(i.ty, i.options.iter().map(String::as_str).collect());
    }
    let (b, f) = field(scope, name)?;
    of(f.ty, values(b, f))
}

fn whole(scope: &Scope, name: &str) -> bool {
    field(scope, name).is_some_and(|(_, f)| f.ty == FieldType::Int)
}
