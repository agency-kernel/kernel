//! CEL (ADR 015) to a small typed IR, resolved against the entity view. Only the subset a metric needs is
//! accepted; anything else is refused at load time (`metric.unsupported_cel`), never guessed.
use cel_parser::Parser;
use cel_parser::ast::{Expr, IdedExpr};
use cel_parser::reference::Val as Lit;

use crate::catalogue::{Catalogue, Col, Entity, Refusal, Ty, refuse};

#[derive(Debug, Clone, PartialEq)]
pub enum Scope {
    Base,
    /// Many-to-one ref of the base entity (`occurrence.status`), joined as `r_<name>`.
    Ref(String),
    /// Iteration variable of an `exists` over a relation, aliased `x_<var>`.
    Var(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub scope: Scope,
    pub entity: String,
    pub column: String,
    pub ty: Ty,
    pub nullable: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Val {
    F(Field),
    Str(String),
    Int(i64),
    Bool(bool),
    Null,
    /// Integer difference; timestamps are read as epoch seconds.
    Sub(Box<Val>, Box<Val>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Pred {
    Const(bool),
    And(Box<Pred>, Box<Pred>),
    Or(Box<Pred>, Box<Pred>),
    Not(Box<Pred>),
    Cmp(Op, Val, Val),
    In(Val, Vec<String>),
    Exists {
        relation: String,
        entity: String,
        fk: String,
        var: String,
        pred: Box<Pred>,
    },
}

impl Pred {
    /// Refs of the base entity this predicate reads (they must be joined).
    pub fn refs(&self, out: &mut Vec<String>) {
        match self {
            Pred::Const(_) => {}
            Pred::And(a, b) | Pred::Or(a, b) => {
                a.refs(out);
                b.refs(out);
            }
            Pred::Not(a) => a.refs(out),
            Pred::Cmp(_, a, b) => {
                a.refs(out);
                b.refs(out);
            }
            Pred::In(v, _) => v.refs(out),
            Pred::Exists { pred, .. } => pred.refs(out),
        }
    }
}

impl Val {
    pub fn refs(&self, out: &mut Vec<String>) {
        match self {
            Val::F(Field {
                scope: Scope::Ref(r),
                ..
            }) => {
                if !out.contains(r) {
                    out.push(r.clone())
                }
            }
            Val::Sub(a, b) => {
                a.refs(out);
                b.refs(out);
            }
            _ => {}
        }
    }
}

pub fn val_ty(v: &Val) -> Ty {
    match v {
        Val::F(f) => f.ty,
        Val::Str(_) => Ty::Text,
        Val::Int(_) | Val::Sub(..) => Ty::Int,
        Val::Bool(_) => Ty::Bool,
        Val::Null => Ty::Other,
    }
}

struct Cx<'a> {
    cat: &'a Catalogue,
    base: &'a Entity,
    /// Bound `exists` variables: name -> entity.
    vars: Vec<(String, String)>,
}

fn parse(src: &str) -> Result<IdedExpr, Refusal> {
    // The parser can panic on some malformed input (found by the hostile-string check): a refusal, not a crash.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Parser::new().parse(src)))
        .map_err(|_| refuse("metric.bad_cel", src.escape_debug().to_string()))?
        .map_err(|e| refuse("metric.bad_cel", format!("{src}: {e:?}")))
}

pub fn parse_pred(cat: &Catalogue, base: &Entity, src: &str) -> Result<Pred, Refusal> {
    let e = parse(src)?;
    let mut cx = Cx {
        cat,
        base,
        vars: vec![],
    };
    cx.pred(&e)
}

pub fn parse_val(cat: &Catalogue, base: &Entity, src: &str) -> Result<Val, Refusal> {
    let e = parse(src)?;
    let mut cx = Cx {
        cat,
        base,
        vars: vec![],
    };
    cx.val(&e)
}

fn unsupported(what: impl std::fmt::Debug) -> Refusal {
    let mut s = format!("{what:?}");
    s.truncate(160);
    refuse("metric.unsupported_cel", s)
}

impl Cx<'_> {
    fn pred(&mut self, e: &IdedExpr) -> Result<Pred, Refusal> {
        match &e.expr {
            Expr::Literal(Lit::Boolean(b)) => Ok(Pred::Const(*b)),
            Expr::Call(c) if c.target.is_none() => {
                let a = &c.args;
                match (c.func_name.as_str(), a.len()) {
                    ("_&&_", 2) => Ok(Pred::And(
                        Box::new(self.pred(&a[0])?),
                        Box::new(self.pred(&a[1])?),
                    )),
                    ("_||_", 2) => Ok(Pred::Or(
                        Box::new(self.pred(&a[0])?),
                        Box::new(self.pred(&a[1])?),
                    )),
                    ("!_", 1) => Ok(Pred::Not(Box::new(self.pred(&a[0])?))),
                    ("@in", 2) => {
                        let v = self.val(&a[0])?;
                        let Expr::List(l) = &a[1].expr else {
                            return Err(unsupported("`in` needs a list literal"));
                        };
                        let mut items = Vec::new();
                        for x in &l.elements {
                            match &x.expr {
                                Expr::Literal(Lit::String(s)) => items.push(s.to_string()),
                                other => return Err(unsupported(other)),
                            }
                        }
                        for s in &items {
                            self.check_literal(&v, s)?;
                        }
                        Ok(Pred::In(v, items))
                    }
                    (f, 2) => {
                        let op = match f {
                            "_==_" => Op::Eq,
                            "_!=_" => Op::Ne,
                            "_<_" => Op::Lt,
                            "_<=_" => Op::Le,
                            "_>_" => Op::Gt,
                            "_>=_" => Op::Ge,
                            other => return Err(unsupported(other)),
                        };
                        let l = self.val(&a[0])?;
                        let r = self.val(&a[1])?;
                        self.check_cmp(op, &l, &r)?;
                        Ok(Pred::Cmp(op, l, r))
                    }
                    (other, _) => Err(unsupported(other)),
                }
            }
            Expr::Comprehension(c) => {
                // `rel.exists(v, pred)` expands to: init false, step `@result || pred`, result `@result`.
                let is_exists = matches!(c.accu_init.expr, Expr::Literal(Lit::Boolean(false)))
                    && matches!(&c.loop_step.expr, Expr::Call(s) if s.func_name == "_||_" && s.args.len() == 2)
                    && c.iter_var2.is_none();
                if !is_exists {
                    return Err(unsupported("only `exists` comprehensions"));
                }
                let Expr::Ident(rel) = &c.iter_range.expr else {
                    return Err(unsupported(
                        "`exists` over a declared relation of the base entity",
                    ));
                };
                let rd = self
                    .base
                    .relations
                    .get(rel)
                    .ok_or_else(|| refuse("metric.unknown_relation", rel.clone()))?
                    .clone();
                if !self.vars.is_empty() {
                    return Err(unsupported("nested `exists`"));
                }
                if !crate::catalogue::is_ident(&c.iter_var) {
                    return Err(refuse(
                        "metric.bad_name",
                        c.iter_var.escape_debug().to_string(),
                    ));
                }
                let Expr::Call(step) = &c.loop_step.expr else {
                    unreachable!()
                };
                self.vars.push((c.iter_var.clone(), rd.entity.clone()));
                let inner = self.pred(&step.args[1]);
                self.vars.pop();
                Ok(Pred::Exists {
                    relation: rel.clone(),
                    entity: rd.entity,
                    fk: rd.fk,
                    var: c.iter_var.clone(),
                    pred: Box::new(inner?),
                })
            }
            other => Err(unsupported(other)),
        }
    }

    fn val(&mut self, e: &IdedExpr) -> Result<Val, Refusal> {
        match &e.expr {
            Expr::Literal(Lit::String(s)) => Ok(Val::Str(s.to_string())),
            Expr::Literal(Lit::Int(i)) => Ok(Val::Int(*i)),
            Expr::Literal(Lit::Boolean(b)) => Ok(Val::Bool(*b)),
            Expr::Literal(Lit::Null) => Ok(Val::Null),
            Expr::Ident(name) => self.field(Scope::Base, &self.base.name.clone(), name),
            Expr::Select(s) if !s.test => {
                let Expr::Ident(owner) = &s.operand.expr else {
                    return Err(unsupported("one-hop field paths only"));
                };
                if let Some((_, ent)) = self.vars.iter().find(|(v, _)| v == owner).cloned() {
                    return self.field(Scope::Var(owner.clone()), &ent, &s.field);
                }
                let r = self
                    .base
                    .refs
                    .get(owner)
                    .ok_or_else(|| refuse("metric.unknown_ref", owner.clone()))?
                    .clone();
                self.field(Scope::Ref(owner.clone()), &r.entity, &s.field)
            }
            Expr::Call(c) if c.target.is_none() && c.func_name == "_-_" && c.args.len() == 2 => {
                let a = self.val(&c.args[0])?;
                let b = self.val(&c.args[1])?;
                let num =
                    |v: &Val| matches!(val_ty(v), Ty::Int | Ty::Ts) && !matches!(v, Val::Null);
                if !(num(&a) && num(&b)) || val_ty(&a) != val_ty(&b) {
                    return Err(refuse(
                        "metric.type_mismatch",
                        "`-` needs two timestamps or two ints",
                    ));
                }
                // CEL errors on `null - x`; SQL would give NULL and a sum would skip the row. Refused.
                if [&a, &b]
                    .iter()
                    .any(|v| matches!(v, Val::F(f) if f.nullable))
                {
                    return Err(refuse(
                        "metric.arithmetic_on_nullable",
                        format!("{a:?} - {b:?}"),
                    ));
                }
                Ok(Val::Sub(Box::new(a), Box::new(b)))
            }
            other => Err(unsupported(other)),
        }
    }

    fn field(&self, scope: Scope, entity: &str, column: &str) -> Result<Val, Refusal> {
        let ent = self.cat.entity(entity);
        let col: &Col = ent
            .columns
            .get(column)
            .ok_or_else(|| refuse("metric.unknown_field", format!("{entity}.{column}")))?;
        if column == self.cat.synthetic.flag {
            // The exclusion is the compiler's job; a filter never reads the flag (it could re-include rows).
            return Err(refuse("metric.reads_synthetic_flag", column.to_string()));
        }
        Ok(Val::F(Field {
            scope,
            entity: entity.to_string(),
            column: column.to_string(),
            ty: col.ty,
            nullable: col.nullable,
        }))
    }

    /// GR2: filters compare with ids from a closed list (states, roles), never with labels or free text.
    fn check_literal(&self, v: &Val, lit: &str) -> Result<(), Refusal> {
        let Val::F(f) = v else {
            return Err(refuse(
                "metric.type_mismatch",
                "literal compared with a non-field",
            ));
        };
        if f.ty != Ty::Text {
            return Err(refuse(
                "metric.type_mismatch",
                format!("{} is not text", f.column),
            ));
        }
        let closed = self.cat.entity(&f.entity).columns[&f.column].closed.clone();
        match closed {
            Some(list) if list.iter().any(|s| s == lit) => Ok(()),
            Some(_) => Err(refuse(
                "metric.unknown_state",
                format!("{}: {lit}", f.column),
            )),
            None => Err(refuse("metric.free_text_filter", f.column.clone())),
        }
    }

    fn check_cmp(&self, op: Op, l: &Val, r: &Val) -> Result<(), Refusal> {
        let nullable = |v: &Val| matches!(v, Val::F(f) if f.nullable) || matches!(v, Val::Null);
        if !matches!(op, Op::Eq | Op::Ne) && (nullable(l) || nullable(r)) {
            // CEL errors on `null < x`; SQL would silently drop the row. Refused rather than guessed.
            return Err(refuse("metric.ordering_on_nullable", format!("{l:?}")));
        }
        match (l, r) {
            (Val::F(f), Val::Null) => {
                if !matches!(op, Op::Eq | Op::Ne) || !f.nullable {
                    return Err(refuse("metric.null_on_required_field", f.column.clone()));
                }
                Ok(())
            }
            (Val::F(_), Val::Str(s)) => self.check_literal(l, s),
            (Val::F(f), Val::Bool(_)) if f.ty == Ty::Bool => Ok(()),
            (Val::F(f), Val::Int(_)) if f.ty == Ty::Int => Ok(()),
            (a, b)
                if !matches!(a, Val::Null)
                    && val_ty(a) == val_ty(b)
                    && matches!(a, Val::F(_) | Val::Sub(..)) =>
            {
                Ok(())
            }
            _ => Err(refuse("metric.type_mismatch", format!("{l:?} vs {r:?}"))),
        }
    }
}
