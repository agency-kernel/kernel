//! Matching constraints (ADR 022) compiled to the kernel's typed list filter (docs/filters.md), and the load-time
//! checks of `matching.yaml`.
//!
//! A constraint is CEL over `candidate` (a row of the source entity) and `request` (what a person asked for), in a
//! closed subset that has an exact typed-filter form: `&&`, `||`, and comparisons of `candidate.<field>` with a
//! literal or `request.<field>` (`==`, `!=` on text and ids; `==`, `<`, `<=`, `>`, `>=` on ints and dates;
//! `>=`, `<` on timestamps; `== null` / `!= null` on nullable fields; `in [literals]`). Anything else is a load
//! error. At run time [`Constraint::render`] puts the request's values in and gives the filter JSON, which the kernel
//! checks against the entity's list contract and runs as SQL inside the caller's view residual: candidates are
//! never filtered in memory.
use cel_parser::ast::{Expr, IdedExpr};
use cel_parser::reference::Val;
use chrono::{Days, NaiveDate};
use kernel_api::{ListFilter, Value};
use serde_json::{Value as J, json};

use crate::cel::{self, Env, Ty};
use crate::model::{Blueprint, FieldType, InputDecl, Manifest, MatcherDecl};

/// A compiled constraint.
#[derive(Debug, Clone, PartialEq)]
pub enum Constraint {
    All(Vec<Constraint>),
    Any(Vec<Constraint>),
    Cmp {
        field: String,
        ty: FieldType,
        op: CmpOp,
        rhs: Operand,
    },
    Empty {
        field: String,
        empty: bool,
    },
    In {
        field: String,
        ty: FieldType,
        values: Vec<J>,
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
    Lit(J),
    /// A request field (required, so it always has a value).
    Request(String),
}

const CANDIDATE: &str = "candidate";
/// CEL variables of scoring rules and mappings (the matching module hands over exactly these).
pub const REQUEST: &str = "request";
pub const WINDOW: &str = "window";
/// The candidate's ledger row.
pub const LEDGER: &str = "ledger";
/// The stored match an outcome is built from.
pub const OFFER: &str = "offer";
pub const PARTY: &str = "party";
pub const SCORE: &str = "score";
pub const REASONS: &str = "reasons";
pub const EXPIRES_AT: &str = "expires_at";

/// Compiles `src` against the source blueprint `b` and the request fields.
pub fn compile(src: &str, b: &Blueprint, request: &[InputDecl]) -> Result<Constraint, String> {
    node(&cel::parse(src)?, b, request)
}

fn field_of<'a>(e: &'a IdedExpr, root: &str) -> Option<&'a str> {
    match &e.expr {
        Expr::Select(s) => match &s.operand.expr {
            Expr::Ident(n) if n == root => Some(s.field.as_str()),
            _ => None,
        },
        _ => None,
    }
}

fn literal(e: &IdedExpr) -> Option<J> {
    match &e.expr {
        Expr::Literal(Val::String(s)) => Some(json!(s.as_str())),
        Expr::Literal(Val::Int(i)) => Some(json!(*i)),
        Expr::Literal(Val::Boolean(b)) => Some(json!(*b)),
        _ => None,
    }
}

fn lit_fits(ty: FieldType, v: &J) -> bool {
    match ty {
        FieldType::Text | FieldType::Uuid => v.is_string(),
        FieldType::Date => v
            .as_str()
            .is_some_and(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok()),
        FieldType::Int => v.is_i64(),
        FieldType::Bool => v.is_boolean(),
        FieldType::Timestamp | FieldType::Json | FieldType::Decimal | FieldType::File => false,
    }
}

fn node(e: &IdedExpr, b: &Blueprint, request: &[InputDecl]) -> Result<Constraint, String> {
    let Expr::Call(c) = &e.expr else {
        return Err("a constraint is a comparison of candidate.<field>, or && / || of them".into());
    };
    let args: Vec<&IdedExpr> = c.target.as_deref().into_iter().chain(&c.args).collect();
    match c.func_name.as_str() {
        "_&&_" | "_||_" => {
            let kids = args
                .iter()
                .map(|a| node(a, b, request))
                .collect::<Result<Vec<_>, _>>()?;
            // `a && b && c` parses as `(a && b) && c`: one flat group per run of one operator.
            let and = c.func_name == "_&&_";
            let flat = kids
                .into_iter()
                .flat_map(|k| match k {
                    Constraint::All(xs) if and => xs,
                    Constraint::Any(xs) if !and => xs,
                    other => vec![other],
                })
                .collect();
            Ok(if and {
                Constraint::All(flat)
            } else {
                Constraint::Any(flat)
            })
        }
        "@in" => {
            let field = args
                .first()
                .and_then(|a| field_of(a, CANDIDATE))
                .ok_or("in: the left side is candidate.<field>")?;
            let f = b
                .field(field)
                .ok_or_else(|| format!("candidate.{field} is not a field of {}", b.entity))?;
            let Some(Expr::List(l)) = args.get(1).map(|a| &a.expr) else {
                return Err("in: the right side is a list of literals".into());
            };
            let values = l
                .elements
                .iter()
                .map(|x| literal(x).filter(|v| lit_fits(f.ty, v)))
                .collect::<Option<Vec<_>>>()
                .filter(|v| !v.is_empty())
                .ok_or("in: the right side is a non-empty list of literals of the field's type")?;
            if !matches!(f.ty, FieldType::Text | FieldType::Uuid) {
                return Err("in: on text and id fields".into());
            }
            Ok(Constraint::In {
                field: field.into(),
                ty: f.ty,
                values,
            })
        }
        name @ ("_==_" | "_!=_" | "_<_" | "_<=_" | "_>_" | "_>=_") => {
            let op = match name {
                "_==_" => CmpOp::Eq,
                "_!=_" => CmpOp::Ne,
                "_<_" => CmpOp::Lt,
                "_<=_" => CmpOp::Le,
                "_>_" => CmpOp::Gt,
                _ => CmpOp::Ge,
            };
            let field = args
                .first()
                .and_then(|a| field_of(a, CANDIDATE))
                .ok_or("the left side of a comparison is candidate.<field>")?;
            let f = b
                .field(field)
                .ok_or_else(|| format!("candidate.{field} is not a field of {}", b.entity))?;
            let rhs = args.get(1).ok_or("a comparison has two sides")?;
            if matches!(rhs.expr, Expr::Literal(Val::Null)) {
                if !f.nullable {
                    return Err(format!("candidate.{field} is never null"));
                }
                return match op {
                    CmpOp::Eq | CmpOp::Ne => Ok(Constraint::Empty {
                        field: field.into(),
                        empty: op == CmpOp::Eq,
                    }),
                    _ => Err("null compares with == or != only".into()),
                };
            }
            let rhs = if let Some(r) = field_of(rhs, REQUEST) {
                let d = request
                    .iter()
                    .find(|d| d.name == r)
                    .ok_or_else(|| format!("request.{r} is not a request field"))?;
                if d.ty != f.ty {
                    return Err(format!("request.{r} and candidate.{field} differ in type"));
                }
                if !d.required {
                    return Err(format!("request.{r} is compared, so it must be required"));
                }
                Operand::Request(r.into())
            } else {
                let v = literal(rhs).ok_or("the right side is a literal or request.<field>")?;
                if !lit_fits(f.ty, &v) {
                    return Err(format!("the literal does not fit candidate.{field}"));
                }
                Operand::Lit(v)
            };
            let fits = match f.ty {
                FieldType::Text | FieldType::Uuid => matches!(op, CmpOp::Eq | CmpOp::Ne),
                FieldType::Bool => op == CmpOp::Eq,
                FieldType::Int | FieldType::Date => op != CmpOp::Ne,
                FieldType::Timestamp => matches!(op, CmpOp::Ge | CmpOp::Lt),
                FieldType::Json | FieldType::Decimal | FieldType::File => false,
            };
            if !fits {
                return Err(format!("{name} does not apply to candidate.{field}"));
            }
            Ok(Constraint::Cmp {
                field: field.into(),
                ty: f.ty,
                op,
                rhs,
            })
        }
        other => Err(format!("{other} is outside the constraint subset")),
    }
}

/// A JSON value (a literal or a request value, typed at load) as the port value of a field of type `ty`.
pub fn typed(ty: FieldType, v: &J) -> Result<Value, String> {
    let bad = || format!("{v} does not fit a {ty:?} field");
    Ok(match ty {
        FieldType::Text => Value::Text(v.as_str().ok_or_else(bad)?.to_string()),
        FieldType::Uuid => Value::Uuid(
            v.as_str()
                .and_then(|s| kernel_api::Uuid::parse_str(s).ok())
                .ok_or_else(bad)?,
        ),
        FieldType::Date => Value::Date(
            v.as_str()
                .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
                .ok_or_else(bad)?,
        ),
        FieldType::Decimal => return Err(bad()),
        FieldType::Int => Value::Int(v.as_i64().ok_or_else(bad)?),
        FieldType::Bool => Value::Bool(v.as_bool().ok_or_else(bad)?),
        FieldType::Timestamp => Value::Time(
            v.as_str()
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .map(|t| t.with_timezone(&chrono::Utc))
                .ok_or_else(bad)?,
        ),
        FieldType::Json | FieldType::File => return Err(bad()),
    })
}

/// The next value of an int or a date (an inclusive bound made exclusive).
fn succ(v: &Value) -> Result<Value, String> {
    match v {
        Value::Int(i) => i
            .checked_add(1)
            .map(Value::Int)
            .ok_or_else(|| "int out of range".to_string()),
        Value::Date(d) => d
            .checked_add_days(Days::new(1))
            .map(Value::Date)
            .ok_or_else(|| "date out of range".to_string()),
        _ => Err("no successor".into()),
    }
}

impl Constraint {
    /// The typed list filter with `request`'s values put in.
    pub fn render(&self, request: &serde_json::Map<String, J>) -> Result<ListFilter, String> {
        Ok(match self {
            Constraint::All(xs) | Constraint::Any(xs) => {
                let kids = xs
                    .iter()
                    .map(|x| x.render(request))
                    .collect::<Result<Vec<_>, _>>()?;
                if matches!(self, Constraint::All(_)) {
                    ListFilter::All(kids)
                } else {
                    ListFilter::Any(kids)
                }
            }
            Constraint::Empty { field, empty: true } => ListFilter::IsEmpty(field.clone()),
            Constraint::Empty {
                field,
                empty: false,
            } => ListFilter::IsNotEmpty(field.clone()),
            Constraint::In { field, ty, values } => ListFilter::In(
                field.clone(),
                values
                    .iter()
                    .map(|v| typed(*ty, v))
                    .collect::<Result<_, _>>()?,
            ),
            Constraint::Cmp { field, ty, op, rhs } => {
                let raw = match rhs {
                    Operand::Lit(v) => v.clone(),
                    Operand::Request(r) => request
                        .get(r)
                        .filter(|v| !v.is_null())
                        .cloned()
                        .ok_or_else(|| format!("request.{r} has no value"))?,
                };
                let v = typed(*ty, &raw)?;
                let f = field.clone();
                // Dates filter by range only (a day is [d, d + 1)); ints and dates take every order.
                match (op, ty) {
                    (CmpOp::Eq, FieldType::Date) => {
                        let next = succ(&v)?;
                        ListFilter::Range(f, Some(v), Some(next))
                    }
                    (CmpOp::Eq, _) => ListFilter::Eq(f, v),
                    (CmpOp::Ne, _) => ListFilter::NotIn(f, vec![v]),
                    (CmpOp::Lt, _) => ListFilter::Range(f, None, Some(v)),
                    (CmpOp::Le, _) => ListFilter::Range(f, None, Some(succ(&v)?)),
                    (CmpOp::Ge, _) => ListFilter::Range(f, Some(v), None),
                    (CmpOp::Gt, _) => ListFilter::Range(f, Some(succ(&v)?), None),
                }
            }
        })
    }

    /// Fields the constraint reads (each must be in the entity's `list.filter` contract).
    pub fn fields(&self) -> Vec<&str> {
        match self {
            Constraint::All(xs) | Constraint::Any(xs) => {
                xs.iter().flat_map(|x| x.fields()).collect()
            }
            Constraint::Cmp { field, .. }
            | Constraint::Empty { field, .. }
            | Constraint::In { field, .. } => {
                vec![field.as_str()]
            }
        }
    }
}

/// `request`: the request fields by type.
pub fn request_ty(m: &MatcherDecl) -> Ty {
    Ty::Object(
        REQUEST.into(),
        m.request
            .iter()
            .map(|d| (d.name.clone(), cel::field_ty(d.ty)))
            .collect(),
    )
}

/// Variables of scoring rules: the request and the candidate's window and capacity rows.
pub fn score_env(man: &Manifest, m: &MatcherDecl) -> Env {
    let mut e = Env::from([(REQUEST.to_string(), request_ty(m))]);
    if let Some(b) = man.blueprint(&m.windows.entity) {
        e.insert(WINDOW.into(), cel::record_ty(WINDOW, b));
    }
    if let Some(b) = man.blueprint(&m.capacity.entity) {
        e.insert(LEDGER.into(), cel::record_ty(LEDGER, b));
    }
    e
}

/// Variables of the proposal's field mappings.
pub fn proposal_env(man: &Manifest, m: &MatcherDecl) -> Env {
    let mut e = score_env(man, m);
    e.insert(PARTY.into(), Ty::String);
    e.insert(SCORE.into(), Ty::Int);
    e.insert(REASONS.into(), Ty::Dyn);
    e.insert(EXPIRES_AT.into(), Ty::Timestamp);
    e
}

/// Variables of the outcome's field mappings.
pub fn outcome_env(man: &Manifest, m: &MatcherDecl) -> Env {
    let mut e = Env::new();
    if let Some(b) = man.blueprint(&m.proposal.entity) {
        e.insert(OFFER.into(), cel::record_ty(OFFER, b));
    }
    e
}

/// Load-time checks of every matcher.
pub(crate) fn validate(man: &Manifest) -> Result<(), String> {
    let mut ids = std::collections::BTreeSet::new();
    for m in &man.matching.matchers {
        if !ids.insert(m.id.as_str()) {
            return Err(format!("matcher {} is declared twice", m.id));
        }
        check(man, m).map_err(|e| format!("matcher {}: {e}", m.id))?;
    }
    Ok(())
}

fn blueprint<'a>(man: &'a Manifest, e: &str) -> Result<&'a Blueprint, String> {
    man.blueprint(e)
        .ok_or_else(|| format!("{e} is not a blueprint of the pack"))
}

fn field_typed(b: &Blueprint, f: &str, ty: FieldType) -> Result<(), String> {
    match b.field(f) {
        Some(x) if x.ty == ty => Ok(()),
        Some(_) => Err(format!("{}.{f} is not of type {ty:?}", b.entity)),
        None => Err(format!("{}.{f} is not a field", b.entity)),
    }
}

/// A command the module runs inside its own unit of work must be module-only, or the generic edges could run it
/// alone (an accept without its capacity take, a take without an accept).
fn module_only(b: &Blueprint, c: &str) -> Result<(), String> {
    match b.commands.get(c) {
        Some(d) if d.module_only => Ok(()),
        Some(_) => Err(format!("{}.{c} must be module_only", b.entity)),
        None => Err(format!("{}.{c} is not a command", b.entity)),
    }
}

fn mapping(
    b: &Blueprint,
    fields: &std::collections::BTreeMap<String, String>,
    env: &Env,
) -> Result<(), String> {
    let creatable = b.create.as_ref().and_then(|c| c.fields.as_ref());
    for (f, src) in fields {
        let decl = b
            .field(f)
            .ok_or_else(|| format!("{}.{f} is not a field", b.entity))?;
        if creatable.is_some_and(|c| !c.contains(f)) {
            return Err(format!(
                "{}.{f} is not in the blueprint's create fields",
                b.entity
            ));
        }
        let t = cel::check(src, env).map_err(|e| format!("{}.{f}: {e}", b.entity))?;
        let want = cel::field_ty(decl.ty);
        if t != want && t != Ty::Dyn && want != Ty::Dyn && !(decl.nullable && t == Ty::Null) {
            return Err(format!(
                "{}.{f}: the expression's type does not fit the field",
                b.entity
            ));
        }
    }
    Ok(())
}

fn constraints(
    b: &Blueprint,
    cs: &[crate::model::ConstraintDecl],
    request: &[InputDecl],
) -> Result<(), String> {
    for c in cs {
        let constraint =
            compile(&c.when, b, request).map_err(|e| format!("constraint {}: {e}", c.name))?;
        if let Some(f) = constraint
            .fields()
            .into_iter()
            .find(|f| !b.list.filter.iter().any(|x| x == f))
        {
            return Err(format!(
                "constraint {}: {}.{f} is not in the list.filter contract",
                c.name, b.entity
            ));
        }
    }
    Ok(())
}

fn check(man: &Manifest, m: &MatcherDecl) -> Result<(), String> {
    let md = man
        .module(&m.module)
        .ok_or_else(|| format!("module {} is not declared", m.module))?;
    for e in [&m.proposal.entity, &m.capacity.entity] {
        if !md.provides.entities.contains(e) {
            return Err(format!("module {} does not provide {e}", m.module));
        }
    }
    let mut names = std::collections::BTreeSet::new();
    for r in &m.request {
        if !names.insert(r.name.as_str()) {
            return Err(format!("request field {} is declared twice", r.name));
        }
    }
    let w = blueprint(man, &m.windows.entity)?;
    field_typed(w, &m.windows.party, FieldType::Uuid)?;
    constraints(w, &m.windows.constraints, &m.request)?;
    let c = blueprint(man, &m.capacity.entity)?;
    field_typed(c, &m.capacity.party, FieldType::Uuid)?;
    field_typed(c, &m.capacity.remaining, FieldType::Int)?;
    for f in [&m.capacity.party, &m.capacity.remaining] {
        if !c.list.filter.contains(f) {
            return Err(format!(
                "{}.{f} is not in the list.filter contract",
                c.entity
            ));
        }
    }
    if !w.list.filter.contains(&m.windows.party) {
        return Err(format!(
            "{}.{} is not in the list.filter contract",
            w.entity, m.windows.party
        ));
    }
    // An accept re-reads the ledger row with no request at hand: its constraints read literals only.
    constraints(c, &m.capacity.constraints, &[])?;
    module_only(c, &m.capacity.take)?;
    let take = &c.commands[&m.capacity.take];
    if !take
        .inputs
        .iter()
        .any(|i| i.name == m.capacity.count && i.ty == FieldType::Int && i.required)
    {
        return Err(format!(
            "{}.{} has no required int input {}",
            c.entity, m.capacity.take, m.capacity.count
        ));
    }
    if let Some(r) = &m.capacity.reference
        && !take
            .inputs
            .iter()
            .any(|i| i.name == *r && i.ty == FieldType::Uuid)
    {
        return Err(format!(
            "{}.{} has no uuid input {r}",
            c.entity, m.capacity.take
        ));
    }
    let env = score_env(man, m);
    let mut rules = std::collections::BTreeSet::new();
    for s in &m.scoring {
        if !rules.insert(s.name.as_str()) {
            return Err(format!("scoring rule {} is declared twice", s.name));
        }
        cel::check_bool(&s.when, &env).map_err(|e| format!("scoring rule {}: {e}", s.name))?;
        match man.key(&s.weight_key) {
            Some(k) if k.ty == crate::model::KeyType::Int => {}
            _ => {
                return Err(format!(
                    "scoring rule {}: {} is not a declared int key",
                    s.name, s.weight_key
                ));
            }
        }
    }
    let p = blueprint(man, &m.proposal.entity)?;
    // A proposal a client could create itself would name any party with any score: only the module saves them.
    if !p.create.as_ref().is_some_and(|c| c.module_only) {
        return Err(format!("{}: create must be module_only", p.entity));
    }
    mapping(p, &m.proposal.fields, &proposal_env(man, m))?;
    field_typed(p, &m.proposal.party, FieldType::Uuid)?;
    module_only(p, &m.proposal.accept)?;
    if !p.commands[&m.proposal.accept]
        .fields
        .contains(&m.proposal.link)
    {
        return Err(format!(
            "{}.{} does not set {}",
            p.entity, m.proposal.accept, m.proposal.link
        ));
    }
    let o = blueprint(man, &m.outcome.entity)?;
    field_typed(p, &m.proposal.link, FieldType::Uuid)?;
    mapping(o, &m.outcome.fields, &outcome_env(man, m))?;
    if let Some(h) = &m.holds {
        holds(man, m, h, c, p, o).map_err(|e| format!("holds: {e}"))?;
    }
    if let Some(k) = &m.compatibility {
        compatibility(man, m, k).map_err(|e| format!("compatibility: {e}"))?;
    }
    if let Some(g) = &m.group {
        if !m
            .request
            .iter()
            .any(|r| r.name == g.member && r.ty == FieldType::Uuid)
        {
            return Err(format!(
                "group member {} is not a uuid request field",
                g.member
            ));
        }
        if let Some(a) = &g.allowed {
            let b = blueprint(man, &a.entity)?;
            if !m
                .request
                .iter()
                .any(|r| r.name == a.id && r.ty == FieldType::Uuid && r.required)
            {
                return Err(format!(
                    "group gate id {} is not a required uuid request field",
                    a.id
                ));
            }
            let env = Env::from([("record".to_string(), cel::record_ty("record", b))]);
            cel::check_bool(&a.require, &env).map_err(|e| format!("group gate: {e}"))?;
            if man.reason(&a.refused).is_none() {
                return Err(format!("group gate reason {} is not declared", a.refused));
            }
        }
    }
    Ok(())
}

/// A uuid field of `b` that a list may filter on (the module names parties in an `in` term).
fn party_field(b: &Blueprint, f: &str) -> Result<(), String> {
    field_typed(b, f, FieldType::Uuid)?;
    if !b.list.filter.iter().any(|x| x == f) {
        return Err(format!(
            "{}.{f} is not in the list.filter contract",
            b.entity
        ));
    }
    Ok(())
}

/// `holds:` of a matcher: live outcomes (literal constraints over the outcome) and sides naming a party on the
/// outcome and on the proposal with its places.
fn holds(
    man: &Manifest,
    m: &MatcherDecl,
    h: &crate::model::HoldsDecl,
    ledger: &Blueprint,
    proposal: &Blueprint,
    outcome: &Blueprint,
) -> Result<(), String> {
    constraints(outcome, &h.live, &[])?;
    if h.sides.is_empty() {
        return Err("no side is declared".into());
    }
    let mut names = std::collections::BTreeSet::new();
    for s in &h.sides {
        if !names.insert(s.name.as_str()) {
            return Err(format!("side {} is declared twice", s.name));
        }
        party_field(outcome, &s.outcome).map_err(|e| format!("side {}: {e}", s.name))?;
        party_field(proposal, &s.proposal).map_err(|e| format!("side {}: {e}", s.name))?;
        match &s.places {
            crate::model::Places::Fixed(n) if *n >= 1 => {}
            crate::model::Places::Fixed(_) => {
                return Err(format!("side {}: places must be at least 1", s.name));
            }
            crate::model::Places::Ledger(f) => field_typed(ledger, f, FieldType::Int)
                .map_err(|e| format!("side {}: {e}", s.name))?,
        }
        if let Some(f) = &s.find {
            find(man, m, f).map_err(|e| format!("side {}: {e}", s.name))?;
        }
    }
    if let Some(slot) = &h.slot {
        for r in &slot.request {
            if !m.request.iter().any(|x| x.name == *r) {
                return Err(format!(
                    "slot request field {r} is not in the matcher's request"
                ));
            }
        }
        if slot.constraints.is_empty() {
            return Err("the slot check has no constraint".into());
        }
        constraints(proposal, &slot.constraints, &m.slot_request())?;
    }
    Ok(())
}

/// Variables of compatibility rules: each side's person record, with the items it names (`person.items`), and
/// `params`, the declared keys the rules read.
pub fn compat_env(man: &Manifest, m: &MatcherDecl) -> Env {
    let mut e = Env::new();
    if let (Some(h), Some(k)) = (&m.holds, &m.compatibility)
        && let Some(b) = man.blueprint(&k.person.entity)
    {
        for s in &h.sides {
            let mut fields = match cel::record_ty(&s.name, b) {
                Ty::Object(_, f) => f,
                _ => continue,
            };
            for (name, i) in &k.person.items {
                if let Some(t) = man.blueprint(&i.entity) {
                    let one = cel::record_ty(&format!("{}.{name}", s.name), t);
                    fields.insert(name.clone(), Ty::List(Box::new(one)));
                }
            }
            e.insert(s.name.clone(), Ty::Object(s.name.clone(), fields));
        }
        let params = k.params.iter().filter_map(|(name, key)| {
            let ty = man.key(key).and_then(|d| cel::setting_ty(d.ty))?;
            Some((name.clone(), ty))
        });
        e.insert(
            "params".into(),
            Ty::Object("params".into(), params.collect()),
        );
    }
    e
}

/// `compatibility:` of a matcher: a declared principal, a person entity naming parties, the request field of every
/// side but the searched one, and rules checked as booleans over the sides, each with a declared bool key.
fn compatibility(
    man: &Manifest,
    m: &MatcherDecl,
    k: &crate::model::CompatDecl,
) -> Result<(), String> {
    let h = m.holds.as_ref().ok_or("needs holds: (its sides)")?;
    // The rules judge every write of the outcome, an accept's included, through the module's write check (ADR 022).
    let owner = man
        .module_of_entity(&m.proposal.entity)
        .ok_or_else(|| format!("{} is provided by no module", m.proposal.entity))?;
    if !owner.provides.write_checks.contains(&m.outcome.entity) {
        return Err(format!(
            "module {} has no write check on {}: an outcome write, an accept's included, would skip the rules",
            owner.id, m.outcome.entity
        ));
    }
    if man.principal(&k.principal).is_none() {
        return Err(format!("{} is not a declared principal", k.principal));
    }
    party_field(blueprint(man, &k.person.entity)?, &k.person.party)?;
    for s in &h.sides {
        if s.name == "params" {
            return Err("a side named params would hide the rules' params".into());
        }
        let searched = s.proposal == m.proposal.party;
        match k.request.get(&s.name) {
            None if searched => {}
            Some(_) if searched => {
                return Err(format!(
                    "side {} is the one searched: no request field",
                    s.name
                ));
            }
            None => return Err(format!("side {} has no request field", s.name)),
            Some(r)
                if m.request
                    .iter()
                    .any(|d| d.name == *r && d.required && d.ty == FieldType::Uuid) => {}
            Some(r) => return Err(format!("request.{r} is not a required uuid request field")),
        }
    }
    if let Some(x) = k
        .request
        .keys()
        .find(|x| !h.sides.iter().any(|s| s.name == **x))
    {
        return Err(format!("{x} is not a side"));
    }
    let person = blueprint(man, &k.person.entity)?;
    for (name, i) in &k.person.items {
        if cel::record_fields(person).contains_key(name) {
            return Err(format!("items {name}: the person has a field of that name"));
        }
        if person
            .field(&i.field)
            .is_none_or(|f| f.ty != FieldType::Json)
        {
            return Err(format!(
                "items {name}: {} is not a json field of the person",
                i.field
            ));
        }
        blueprint(man, &i.entity).map_err(|e| format!("items {name}: {e}"))?;
    }
    for (name, key) in &k.params {
        if man.key(key).and_then(|d| cel::setting_ty(d.ty)).is_none() {
            return Err(format!("params {name}: {key} is not a declared key"));
        }
    }
    if k.rules.is_empty() {
        return Err("no rule is declared".into());
    }
    let env = compat_env(man, m);
    let mut names = std::collections::BTreeSet::new();
    for r in &k.rules {
        if !names.insert(r.name.as_str()) {
            return Err(format!("rule {} is declared twice", r.name));
        }
        cel::check_bool(&r.when, &env).map_err(|e| format!("rule {}: {e}", r.name))?;
        if !man
            .key(&r.setting)
            .is_some_and(|d| d.ty == crate::model::KeyType::Bool)
        {
            return Err(format!(
                "rule {}: {} is not a declared bool key",
                r.name, r.setting
            ));
        }
    }
    Ok(())
}

/// `find:` of a side: request fields a subset of the matcher's, windows constraints compiled against them, pool
/// constraints literal-only, both party fields uuid and filterable.
fn find(man: &Manifest, m: &MatcherDecl, f: &crate::model::FindDecl) -> Result<(), String> {
    for r in &f.request {
        if !m.request.iter().any(|x| x.name == *r) {
            return Err(format!(
                "find request field {r} is not in the matcher's request"
            ));
        }
    }
    let w = blueprint(man, &f.windows.entity)?;
    party_field(w, &f.windows.party)?;
    constraints(w, &f.windows.constraints, &m.request_subset(&f.request))?;
    let p = blueprint(man, &f.pool.entity)?;
    party_field(p, &f.pool.party)?;
    constraints(p, &f.pool.constraints, &[])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window() -> &'static Blueprint {
        crate::tutoring()
            .blueprint(&crate::tutoring().matching.matchers[0].windows.entity)
            .unwrap()
    }

    fn req() -> Vec<InputDecl> {
        crate::tutoring().matching.matchers[0].request.clone()
    }

    fn text(f: &str, v: &str) -> ListFilter {
        ListFilter::Eq(f.into(), Value::Text(v.into()))
    }
    fn int(i: i64) -> Option<Value> {
        Some(Value::Int(i))
    }
    fn date(d: &str) -> Option<Value> {
        Some(Value::Date(
            NaiveDate::parse_from_str(d, "%Y-%m-%d").unwrap(),
        ))
    }

    #[test]
    fn constraints_compile_to_typed_filters() {
        use ListFilter::*;
        let r = serde_json::json!({
            "weekday": "wed", "start_minute": 900, "end_minute": 960, "starts_on": "2026-09-30"
        });
        let r = r.as_object().unwrap();
        let c = compile(
            "candidate.weekday == request.weekday && candidate.start_minute <= request.start_minute \
             && candidate.end_minute >= request.end_minute",
            window(),
            &req(),
        )
        .unwrap();
        assert_eq!(
            c.render(r).unwrap(),
            All(vec![
                text("weekday", "wed"),
                Range("start_minute".into(), None, int(901)),
                Range("end_minute".into(), int(960), None),
            ])
        );
        let c = compile(
            "candidate.valid_until == null || candidate.valid_until >= request.starts_on",
            window(),
            &req(),
        )
        .unwrap();
        assert_eq!(
            c.render(r).unwrap(),
            Any(vec![
                IsEmpty("valid_until".into()),
                Range("valid_until".into(), date("2026-09-30"), None),
            ])
        );
        // A date equality is the day's range; `<` keeps the bound exclusive, `>` moves it one on.
        let c = compile("candidate.valid_from == '2026-02-28'", window(), &req()).unwrap();
        assert_eq!(
            c.render(r).unwrap(),
            Range("valid_from".into(), date("2026-02-28"), date("2026-03-01"))
        );
        let c = compile(
            "candidate.start_minute > 10 && candidate.start_minute < 20",
            window(),
            &req(),
        )
        .unwrap();
        assert_eq!(
            c.render(r).unwrap(),
            All(vec![
                Range("start_minute".into(), int(11), None),
                Range("start_minute".into(), None, int(20)),
            ])
        );
        let c = compile(
            "candidate.kind in ['available'] && candidate.weekday != 'sun'",
            window(),
            &req(),
        )
        .unwrap();
        assert_eq!(
            c.render(r).unwrap(),
            All(vec![
                In("kind".into(), vec![Value::Text("available".into())]),
                NotIn("weekday".into(), vec![Value::Text("sun".into())]),
            ])
        );
        // A request value is typed by the field: a bad one is an error, never a widened filter.
        let bad = serde_json::json!({ "starts_on": "not a date" });
        let c = compile(
            "candidate.valid_from <= request.starts_on",
            window(),
            &req(),
        )
        .unwrap();
        assert!(c.render(bad.as_object().unwrap()).is_err());
    }

    #[test]
    fn anything_outside_the_subset_is_refused() {
        for bad in [
            "true",
            "candidate.nope == 'x'",
            "candidate.weekday < 'mon'",
            "candidate.weekday == 3",
            "request.weekday == candidate.weekday",
            "candidate.start_minute == request.weekday",
            "candidate.start_minute <= candidate.end_minute",
            "candidate.start_minute == null", // not nullable: an equality with null is refused
            "candidate.valid_until < null",
            "!(candidate.weekday == 'mon')",
            "candidate.weekday.startsWith('m')",
            "candidate.start_minute in [1, 2]",
            "candidate.weekday == request.nope",
            "candidate.weekday ==",
        ] {
            assert!(compile(bad, window(), &req()).is_err(), "{bad} compiled");
        }
    }

    #[test]
    fn the_pack_matchers_load() {
        let m = crate::tutoring();
        assert!(!m.matching.matchers.is_empty());
        validate(m).unwrap();
    }
}
