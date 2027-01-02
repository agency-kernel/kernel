//! Typed list filters (docs/filters.md): a closed vocabulary of terms (`eq`, `in`, `not_in`, `range`, `is_empty`,
//! `is_not_empty`, `contains`, `relative`) combined with AND and OR groups, checked against a table's `list` contract
//! and compiled to SQL inside the caller's view residual.
//!
//! Three steps, each with one job:
//! - [`parse`]: wire JSON to a [`Filter`] (shape only; values stay JSON until a table types them).
//! - [`check`]: a [`Filter`] against a table: fields in the contract, operators of the field's kind, values of the
//!   column's type and closed list, and the declared limits (H11). The result is a typed [`Plan`].
//! - [`Compiled::render`]: SQL text from catalog names only, every value a bound parameter. Reference terms only
//!   match targets the caller can see, so a hidden record and a missing one give the same answer.
//!
//! Saved views reuse [`check`] when saving and [`degrade`] when reading (dropping what the contract no longer has).
use std::collections::BTreeMap;

use chrono::{DateTime, Datelike, NaiveDate, TimeDelta, TimeZone, Utc, Weekday};
use chrono_tz::Tz;
use kernel_api::{Reason, Value};
use manifest::CALENDAR_SPANS;
use serde_json::{Map, Value as J, json};

use crate::KernelError;
use crate::access::{Residual, render};
use crate::catalog::{SqlType, Table};
use crate::db::Param;
use crate::folded::like;
use crate::query::{Binder, like_pattern, prefix_pattern, visible_ids};

/// A filter as a client sends it or a saved view stores it. Values stay JSON until [`check`] types them.
#[derive(Debug, Clone, PartialEq)]
pub enum Filter {
    All(Vec<Filter>),
    Any(Vec<Filter>),
    Term(Term),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Term {
    pub field: String,
    pub op: TermOp,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TermOp {
    Eq(J),
    In(Vec<J>),
    NotIn(Vec<J>),
    /// `from` inclusive, `to` exclusive; at least one is set.
    Range {
        from: Option<J>,
        to: Option<J>,
    },
    IsEmpty,
    IsNotEmpty,
    Contains(String),
    /// A text field's value begins with this text, case ignored (a postcode's department, G-PCW-17).
    StartsWith(String),
    Relative(Period),
    /// A multi-select (`multiple`) holding at least one of the values (each a declared option).
    ContainsAny(Vec<J>),
    /// At least one child row of a related set (`list.related`, G-PCW-18) that the reader may view and that matches
    /// the inner filter, whose terms name only the set's fields.
    Exists(Box<Filter>),
}

/// Calendar periods in the tenant's zone. Days are local days: bounds are local midnights.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Period {
    Today,
    ThisWeek,
    ThisMonth,
    /// The calendar year (f-stats-period).
    ThisYear,
    /// The three calendar months ending with this one: a rolling span, not a quarter (f-stats-period).
    Last3Months,
    /// The `n` days ending today (today included).
    LastDays(u32),
    /// The `n` days starting today (today included).
    NextDays(u32),
    /// A calendar span `back` periods earlier (`back` from 1 to `records.filter_max_back`): last week, the month before, the previous
    /// three months. What a dashboard compares the current period with (f-stats-period).
    Earlier(CalendarSpan, u8),
    /// A span of the agency's own calendar, by its place in [`manifest::CALENDAR_SPANS`].
    Calendar(usize),
}

/// The calendar spans a `relative` term may move back by whole periods.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalendarSpan {
    Day,
    Week,
    Month,
    ThreeMonths,
    Year,
}

/// Relative span names, the `span` of a `relative` term (served by the meta endpoint, with those of the agency's
/// calendar: `Kernel::filter_spans`).
pub const SPANS: [&str; 7] = [
    "today",
    "this_week",
    "this_month",
    "last_3_months",
    "this_year",
    "last_days",
    "next_days",
];

impl CalendarSpan {
    fn of(p: Period) -> Option<Self> {
        Some(match p {
            Period::Today => Self::Day,
            Period::ThisWeek => Self::Week,
            Period::ThisMonth => Self::Month,
            Period::Last3Months => Self::ThreeMonths,
            Period::ThisYear => Self::Year,
            Period::LastDays(_)
            | Period::NextDays(_)
            | Period::Earlier(..)
            | Period::Calendar(_) => {
                return None;
            }
        })
    }

    fn current(self) -> Period {
        match self {
            Self::Day => Period::Today,
            Self::Week => Period::ThisWeek,
            Self::Month => Period::ThisMonth,
            Self::ThreeMonths => Period::Last3Months,
            Self::Year => Period::ThisYear,
        }
    }
}

impl TermOp {
    pub fn name(&self) -> &'static str {
        match self {
            TermOp::Eq(_) => "eq",
            TermOp::In(_) => "in",
            TermOp::NotIn(_) => "not_in",
            TermOp::Range { .. } => "range",
            TermOp::IsEmpty => "is_empty",
            TermOp::IsNotEmpty => "is_not_empty",
            TermOp::Contains(_) => "contains",
            TermOp::StartsWith(_) => "starts_with",
            TermOp::Relative(_) => "relative",
            TermOp::ContainsAny(_) => "contains_any",
            TermOp::Exists(_) => "exists",
        }
    }
}

fn malformed(at: &str) -> KernelError {
    KernelError::Invalid(Reason::new("filter.malformed").with("at", at))
}

fn bad_value(field: &str) -> KernelError {
    KernelError::Invalid(Reason::new("filter.bad_value").with("field", field))
}

/// Wire JSON to a filter. Unknown keys, empty groups and unknown operators are refused.
pub fn parse(j: &J) -> Result<Filter, KernelError> {
    node(j, "filter")
}

fn node(j: &J, at: &str) -> Result<Filter, KernelError> {
    let o = j.as_object().ok_or_else(|| malformed(at))?;
    for key in ["and", "or"] {
        let Some(g) = o.get(key) else { continue };
        if o.len() != 1 {
            return Err(malformed(at));
        }
        let kids = g
            .as_array()
            .filter(|a| !a.is_empty())
            .ok_or_else(|| malformed(at))?
            .iter()
            .enumerate()
            .map(|(i, x)| node(x, &format!("{at}.{key}[{i}]")))
            .collect::<Result<Vec<_>, _>>()?;
        return Ok(if key == "and" {
            Filter::All(kids)
        } else {
            Filter::Any(kids)
        });
    }
    term(o, at).map(Filter::Term)
}

fn term(o: &Map<String, J>, at: &str) -> Result<Term, KernelError> {
    let text = |k: &str| o.get(k).and_then(J::as_str);
    let field = text("field").ok_or_else(|| malformed(at))?.to_string();
    let op = text("op").ok_or_else(|| malformed(at))?;
    let keys: &[&str] = match op {
        "eq" | "contains" | "starts_with" => &["value"],
        "in" | "not_in" | "contains_any" => &["values"],
        "range" => &["from", "to"],
        "is_empty" | "is_not_empty" => &[],
        "relative" => &["span", "n", "back"],
        "exists" => &["where"],
        _ => {
            return Err(KernelError::Invalid(
                Reason::new("filter.bad_operator")
                    .with("field", field)
                    .with("op", op),
            ));
        }
    };
    if o.keys()
        .any(|k| k != "field" && k != "op" && !keys.contains(&k.as_str()))
    {
        return Err(malformed(at));
    }
    let need = |k: &str| o.get(k).filter(|v| !v.is_null()).cloned();
    let list = || {
        need("values")
            .and_then(|v| v.as_array().cloned())
            .filter(|a| !a.is_empty())
            .ok_or_else(|| malformed(at))
    };
    let op = match op {
        "eq" => TermOp::Eq(need("value").ok_or_else(|| malformed(at))?),
        "in" => TermOp::In(list()?),
        "not_in" => TermOp::NotIn(list()?),
        "contains_any" => TermOp::ContainsAny(list()?),
        // The conditions on the child rows: a filter of their own, required (an empty one would ask "any child").
        "exists" => TermOp::Exists(Box::new(node(
            o.get("where").ok_or_else(|| malformed(at))?,
            &format!("{at}.where"),
        )?)),
        "range" => {
            let (from, to) = (need("from"), need("to"));
            if from.is_none() && to.is_none() {
                return Err(malformed(at));
            }
            TermOp::Range { from, to }
        }
        "is_empty" => TermOp::IsEmpty,
        "is_not_empty" => TermOp::IsNotEmpty,
        "contains" => TermOp::Contains(
            text("value")
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| bad_value(&field))?
                .to_string(),
        ),
        "starts_with" => TermOp::StartsWith(
            text("value")
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| bad_value(&field))?
                .to_string(),
        ),
        _ => {
            let n = o.get("n");
            let days = || {
                n.and_then(J::as_u64)
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|n| *n >= 1)
                    .ok_or_else(|| bad_value(&field))
            };
            let p = match text("span") {
                Some("today") => Period::Today,
                Some("this_week") => Period::ThisWeek,
                Some("this_month") => Period::ThisMonth,
                Some("last_3_months") => Period::Last3Months,
                Some("this_year") => Period::ThisYear,
                Some("last_days") => Period::LastDays(days()?),
                Some("next_days") => Period::NextDays(days()?),
                Some(s) if let Some(i) = CALENDAR_SPANS.iter().position(|x| *x == s) => {
                    Period::Calendar(i)
                }
                _ => return Err(bad_value(&field)),
            };
            if n.is_some() && !matches!(p, Period::LastDays(_) | Period::NextDays(_)) {
                return Err(malformed(at));
            }
            // `back`: the same calendar span that many periods earlier; a day count moves with its own `n`.
            let p = match o.get("back") {
                None => p,
                Some(b) => {
                    let back = b
                        .as_u64()
                        .and_then(|b| u8::try_from(b).ok())
                        .ok_or_else(|| bad_value(&field))?;
                    let cal = CalendarSpan::of(p).ok_or_else(|| malformed(at))?;
                    if back == 0 {
                        p
                    } else {
                        Period::Earlier(cal, back)
                    }
                }
            };
            TermOp::Relative(p)
        }
    };
    Ok(Term { field, op })
}

/// A module's typed filter (`kernel_api::ListFilter`) as the kernel's filter: the same terms, checked and compiled
/// like a back-office filter.
pub(crate) fn from_port(f: &kernel_api::ListFilter) -> Filter {
    use kernel_api::ListFilter as L;
    let v = crate::command::value_json;
    let term = |field: &str, op: TermOp| {
        Filter::Term(Term {
            field: field.to_string(),
            op,
        })
    };
    match f {
        L::All(xs) => Filter::All(xs.iter().map(from_port).collect()),
        L::Any(xs) => Filter::Any(xs.iter().map(from_port).collect()),
        L::Eq(n, x) => term(n, TermOp::Eq(v(x))),
        L::In(n, xs) => term(n, TermOp::In(xs.iter().map(v).collect())),
        L::NotIn(n, xs) => term(n, TermOp::NotIn(xs.iter().map(v).collect())),
        L::Range(n, a, b) => term(
            n,
            TermOp::Range {
                from: a.as_ref().map(v),
                to: b.as_ref().map(v),
            },
        ),
        L::IsEmpty(n) => term(n, TermOp::IsEmpty),
        L::IsNotEmpty(n) => term(n, TermOp::IsNotEmpty),
    }
}

/// The wire form of a filter (what a saved view stores and serves).
pub fn to_json(f: &Filter) -> J {
    match f {
        Filter::All(xs) => json!({ "and": xs.iter().map(to_json).collect::<Vec<_>>() }),
        Filter::Any(xs) => json!({ "or": xs.iter().map(to_json).collect::<Vec<_>>() }),
        Filter::Term(t) => {
            let mut o = json!({ "field": t.field, "op": t.op.name() });
            match &t.op {
                TermOp::Eq(v) => o["value"] = v.clone(),
                TermOp::Contains(s) | TermOp::StartsWith(s) => o["value"] = s.clone().into(),
                TermOp::In(vs) | TermOp::NotIn(vs) | TermOp::ContainsAny(vs) => {
                    o["values"] = vs.clone().into()
                }
                TermOp::Range { from, to } => {
                    for (k, v) in [("from", from), ("to", to)] {
                        if let Some(v) = v {
                            o[k] = v.clone();
                        }
                    }
                }
                TermOp::IsEmpty | TermOp::IsNotEmpty => {}
                TermOp::Exists(inner) => o["where"] = to_json(inner),
                TermOp::Relative(p) => {
                    let (span, back) = match p {
                        Period::Earlier(c, b) => (c.current(), Some(*b)),
                        p => (*p, None),
                    };
                    let (name, n) = match span {
                        Period::Today => ("today", None),
                        Period::ThisWeek => ("this_week", None),
                        Period::ThisMonth => ("this_month", None),
                        Period::Last3Months => ("last_3_months", None),
                        Period::ThisYear => ("this_year", None),
                        Period::LastDays(n) => ("last_days", Some(n)),
                        Period::NextDays(n) => ("next_days", Some(n)),
                        Period::Earlier(..) => unreachable!("an earlier span names a current one"),
                        Period::Calendar(i) => (CALENDAR_SPANS[i], None),
                    };
                    o["span"] = name.into();
                    if let Some(n) = n {
                        o["n"] = n.into();
                    }
                    if let Some(b) = back {
                        o["back"] = b.into();
                    }
                }
            }
            o
        }
    }
}

/// Declared limits of one filter (H11): `records.filter_max_depth`, `_terms`, `_values`, `_value_length`, `_back`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FilterLimits {
    pub depth: u32,
    pub terms: u32,
    pub values: u32,
    /// Longest text value (characters) of one term.
    pub value_len: u32,
    /// Most periods a `relative` term moves back (`back`, f-stats-period).
    pub back: u32,
}

/// What a term reads.
///
/// Hook for computed columns (branch `feat/ref-labels`): a declared computed column becomes a second variant here,
/// rendered from its declared expression and typed by its declared type; [`operand`], [`check`] and the renderer
/// need no other change. Until then every operand is a catalog column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Operand {
    Column {
        name: &'static str,
        ty: SqlType,
        nullable: bool,
    },
    /// A read-model count (D2, G28): rendered as the same correlated count under the reader's view the list shows,
    /// so a filter on it sees nothing the reader does not.
    Count { name: &'static str },
    /// A read-model lookup (G73, G-PCC-PW1: a site's city on its unit): its field's type, or text, rendered as the
    /// same correlated read under the reader's view of the looked-up table the list shows, so a row whose target the
    /// reader cannot see reads null and matches no value.
    Lookup { name: &'static str, ty: SqlType },
    /// A field the tenant added (`x.<code>`): read from its value on the row, see [`Leaf::own`].
    Own { ty: SqlType },
    /// A related set (`list.related`, G-PCW-18): asked only with `exists`.
    Related { name: &'static str },
}

impl Operand {
    fn sql(&self) -> &'static str {
        match self {
            Operand::Column { name, .. }
            | Operand::Count { name }
            | Operand::Lookup { name, .. }
            | Operand::Related { name } => name,
            Operand::Own { .. } => crate::tenant_fields::PREFIX,
        }
    }
    fn ty(&self) -> SqlType {
        match self {
            Operand::Column { ty, .. } => *ty,
            Operand::Count { .. } => SqlType::Int8,
            Operand::Lookup { ty, .. } | Operand::Own { ty } => *ty,
            Operand::Related { .. } => SqlType::Bool,
        }
    }
    /// A list: a json column is filterable only as one.
    fn is_json(&self) -> bool {
        matches!(
            self,
            Operand::Column {
                ty: SqlType::Jsonb,
                ..
            }
        )
    }

    fn nullable(&self) -> bool {
        match self {
            Operand::Column { nullable, .. } => *nullable,
            Operand::Count { .. } => false,
            Operand::Lookup { .. } | Operand::Own { .. } => true,
            Operand::Related { .. } => false,
        }
    }
}

/// The operand a field name resolves to on `t` (never the tenant column, never a stored reference label: a label
/// is masked per reader, so filtering on its stored value would reveal a hidden target's name, S66).
pub(crate) fn operand(t: &Table, field: &str) -> Option<Operand> {
    if let Some(c) = t.counts.iter().find(|c| c.name == field) {
        return Some(Operand::Count { name: c.name });
    }
    // A list-labels column (G-PCA-6) is a JSON list of names: read only.
    if let Some(k) = t.lookups.iter().find(|k| k.name == field && !k.list) {
        return Some(Operand::Lookup {
            name: k.name,
            ty: match k.instant {
                true => SqlType::Timestamptz,
                false => k.ty,
            },
        });
    }
    let c = t
        .column(field)
        .filter(|c| c.name != t.tenant_column && !t.labels.iter().any(|l| l.column == c.name))?;
    Some(Operand::Column {
        name: c.name,
        ty: c.ty,
        nullable: c.nullable,
    })
}

/// How a field filters, from the blueprint: a closed list (options or lifecycle states), a reference, or its type.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Kind {
    Closed(Vec<String>),
    Ref(String),
    /// A list of references (`refs`): matched by any of its ids the reader can see.
    RefList(String),
    Plain(SqlType),
}

fn kind(t: &Table, field: &str, o: Operand) -> Kind {
    if let Some(target) = t.refs.get(field) {
        return Kind::Ref(target.clone());
    }
    if let Some(rl) = t.ref_lists.get(field) {
        return Kind::RefList(rl.target.clone());
    }
    if let Some(lc) = t.lifecycle.as_ref().filter(|lc| lc.field == field) {
        return Kind::Closed(lc.states.iter().map(|s| s.id.clone()).collect());
    }
    match t.rules.get(field).filter(|r| !r.options.is_empty()) {
        Some(r) => Kind::Closed(r.options.clone()),
        None => Kind::Plain(o.ty()),
    }
}

/// What a client draws to filter by a field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Drawn {
    Choice,
    Ref,
    Text,
    Number,
    Date,
    YesNo,
    /// An id or a structure: nothing a person could pick from.
    Nothing,
}

/// The operators the type of `field` takes, whether or not the pack lets it filter, and what draws them.
pub(crate) fn by_type(t: &Table, field: &str) -> (Vec<&'static str>, Drawn) {
    let Some(o) = operand(t, field) else {
        return (vec![], Drawn::Nothing);
    };
    let multi = t
        .rules
        .get(field)
        .is_some_and(|r| r.multiple && !r.options.is_empty());
    // A multi-select, or a list of references: matched by any of the values (options, or ids).
    let (ops, drawn) = match kind(t, field, o) {
        Kind::RefList(_) => (&["contains_any"][..], Drawn::Ref),
        _ if multi => (&["contains_any"][..], Drawn::Choice),
        Kind::Closed(_) => (&["eq", "in", "not_in"][..], Drawn::Choice),
        Kind::Ref(_) => (&["eq", "in", "not_in"][..], Drawn::Ref),
        // A text is also matched by its start (a postcode's department).
        Kind::Plain(SqlType::Text) => (&["eq", "in", "not_in", "starts_with"][..], Drawn::Text),
        Kind::Plain(SqlType::Uuid) => (&["eq", "in", "not_in"][..], Drawn::Nothing),
        Kind::Plain(SqlType::Int8 | SqlType::Numeric(_)) => (&["eq", "range"][..], Drawn::Number),
        Kind::Plain(SqlType::Date | SqlType::Timestamptz) => {
            (&["range", "relative"][..], Drawn::Date)
        }
        Kind::Plain(SqlType::Bool) => (&["eq"][..], Drawn::YesNo),
        Kind::Plain(SqlType::Jsonb | SqlType::Bytea) => (&[][..], Drawn::Nothing),
    };
    let mut ops = ops.to_vec();
    if o.nullable() && !ops.is_empty() {
        ops.extend(["is_empty", "is_not_empty"]);
    }
    (ops, drawn)
}

/// The operators an agency's filter may give `field`: its type's, and `contains` for a text and for what the pack
/// searches today, whatever draws it.
pub(crate) fn offered(t: &Table, field: &str) -> (Vec<&'static str>, Drawn) {
    let (mut ops, drawn) = by_type(t, field);
    if drawn == Drawn::Text || operators(t, field).contains(&"contains") {
        ops.push("contains");
    }
    (ops, drawn)
}

/// [`offered`] for a field of the record a reference leads to. None on emptiness: an empty answer would tell a hidden
/// linked record from none (ADR 039 decision 6).
pub(crate) fn offered_linked(far: &Table, field: &str) -> Vec<&'static str> {
    let mut ops = offered(far, field).0;
    ops.retain(|o| !matches!(*o, "is_empty" | "is_not_empty"));
    ops
}

/// Operators a field accepts on `t` (empty: not filterable). Served to clients by the meta endpoint.
pub fn operators(t: &Table, field: &str) -> Vec<&'static str> {
    // A related set (G-PCW-18) is asked whether a matching child row exists, nothing else.
    if t.related.iter().any(|r| r.name == field) {
        return vec!["exists"];
    }
    let Some(o) = operand(t, field) else {
        return vec![];
    };
    let mut ops = match t.list.filter.iter().any(|f| f == field) {
        true => by_type(t, field).0,
        false => vec![],
    };
    if t.list.search.iter().any(|f| f == field) && o.ty() == SqlType::Text {
        ops.push("contains");
    }
    // The record id is read back by a set of ids on every entity (G-PCA-7: a chart names its top categories), under
    // the reader's own view as any list read: an id the reader cannot see just drops out.
    if field == t.id_column && o.ty() == SqlType::Uuid && !ops.contains(&"in") {
        ops.push("in");
    }
    ops
}

/// The operators of every field of `t` that filters at all: its columns, then its read-model counts and lookups
/// (G-PCW-24: a looked-up field filters as its column does, so the meta endpoint and the generated table agree).
pub(crate) fn field_operators(t: &Table) -> Vec<(&'static str, Vec<&'static str>)> {
    t.columns
        .iter()
        .map(|c| c.name)
        .chain(t.counts.iter().map(|c| c.name))
        .chain(t.related.iter().map(|r| r.name))
        .chain(t.lookups.iter().map(|c| c.name))
        .map(|n| (n, operators(t, n)))
        .filter(|(_, ops)| !ops.is_empty())
        .collect()
}

/// Every entity's operator table (`entity → field → operators`), generated for compile-time clients (the UI
/// validator) so they read the kernel's rule instead of re-deriving it. Committed as
/// `packs/<pack>/generated/filter-operators.json`; a staleness test keeps it equal to this function.
pub fn operator_table(cat: &crate::Catalog, m: &manifest::Manifest) -> J {
    let mut out = Map::new();
    for b in &m.blueprints {
        let Some(t) = cat.table(&b.table) else {
            continue;
        };
        let fields: Map<String, J> = field_operators(t)
            .into_iter()
            .map(|(f, ops)| (f.to_string(), json!(ops)))
            .collect();
        if !fields.is_empty() {
            out.insert(b.entity.clone(), J::Object(fields));
        }
    }
    J::Object(out)
}

/// A checked filter: every term typed against the table.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Plan {
    All(Vec<Plan>),
    Any(Vec<Plan>),
    Leaf(Leaf),
    /// A term on a field the tenant added, not looked at yet: the tenant's definitions are read in the caller's
    /// session ([`crate::Kernel::settle_own`]). It never renders.
    Unsettled(Term),
    /// A term on a field of the record a reference leads to, an agency's own filter (ADR 039 decision 6).
    Linked(Box<Linked>),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Linked {
    /// The reference of the filtered table.
    pub by: &'static str,
    /// The reference is an internal field of the filtered table.
    internal: bool,
    /// Its target table.
    pub target: String,
    /// The term, on the target.
    pub term: Plan,
}

/// The fields `f` names, whole.
pub(crate) fn fields<'a>(f: &'a Filter, out: &mut Vec<&'a str>) {
    match f {
        Filter::All(xs) | Filter::Any(xs) => xs.iter().for_each(|x| fields(x, out)),
        Filter::Term(t) => out.push(&t.field),
    }
}

/// Gives each term of `p` on a linked record's field its type, `far` being the target of each reference it may follow.
pub(crate) fn link(
    t: &Table,
    p: Plan,
    far: &BTreeMap<String, &Table>,
    lim: &FilterLimits,
) -> Result<Plan, KernelError> {
    let all = |xs: Vec<Plan>| {
        let each = xs.into_iter().map(|x| link(t, x, far, lim));
        each.collect::<Result<Vec<_>, _>>()
    };
    Ok(match p {
        Plan::All(xs) => Plan::All(all(xs)?),
        Plan::Any(xs) => Plan::Any(all(xs)?),
        Plan::Unsettled(x) if !crate::tenant_fields::names_one(t, &x.field) => {
            let (by, field) = x.field.split_once('.').unwrap_or_default();
            let Some(to) = far.get(by) else {
                let r = Reason::new("list.not_filterable");
                return Err(KernelError::Invalid(r.with("field", x.field.as_str())));
            };
            linked(t, by, to, field, &x, lim)?
        }
        p => p,
    })
}

/// The term `x` on `<reference>.<field>` of `t`, whose target is `far`.
fn linked(
    t: &Table,
    by: &str,
    far: &Table,
    field: &str,
    x: &Term,
    lim: &FilterLimits,
) -> Result<Plan, KernelError> {
    let refused = || {
        let r = Reason::new("list.not_filterable");
        KernelError::Invalid(r.with("field", x.field.as_str()))
    };
    let by = t.column(by).ok_or_else(refused)?.name;
    let op = x.op.name();
    if !offered_linked(far, field).contains(&op) {
        return Err(KernelError::Invalid(
            Reason::new("filter.bad_operator")
                .with("field", x.field.as_str())
                .with("op", op),
        ));
    }
    Ok(Plan::Linked(Box::new(Linked {
        by,
        internal: t.internal.contains(&by),
        target: far.name.to_string(),
        term: Plan::Leaf(typed_leaf(far, field, x, lim)?),
    })))
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Leaf {
    operand: Operand,
    /// Target table of a reference field: values match only targets the caller can see.
    target: Option<String>,
    /// An internal field (`access.internal`): the term matches only rows whose internal fields the caller may see
    /// (`view_internal`), as the field itself reads null to anyone else (ADR 004 field masks).
    internal: bool,
    test: Test,
    /// A field the tenant added: its value on the row, and the rows on which the caller reads it. The whole term is
    /// false anywhere else, so "is empty" and "not in" tell nothing of a hidden value.
    pub(crate) own: Option<Box<Own>>,
}

/// See [`Leaf::own`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Own {
    pub values: &'static str,
    pub code: String,
    /// The caller reads the field where any of these holds.
    pub readers: Vec<Residual>,
}

#[derive(Debug, Clone, PartialEq)]
enum Test {
    Eq(Value),
    In {
        values: Vec<Value>,
        negated: bool,
    },
    Range(Option<Value>, Option<Value>),
    Empty(bool),
    Contains(String),
    StartsWith(String),
    Relative(Period),
    /// A multi-select holding at least one of these declared options.
    ContainsAny(Vec<String>),
    /// A child row of the related set `outer.related[set]` matching `inner` (checked against the child table).
    Exists {
        set: usize,
        inner: Box<Plan>,
    },
}

impl Plan {
    fn inner(&self) -> Option<&Plan> {
        match self {
            Plan::Leaf(Leaf {
                test: Test::Exists { inner, .. },
                ..
            }) => Some(inner),
            _ => None,
        }
    }

    /// The child tables of the `exists` terms (each needs the caller's view residual to render).
    pub(crate) fn related(&self, t: &Table, out: &mut Vec<&'static str>) {
        match self {
            Plan::All(xs) | Plan::Any(xs) => xs.iter().for_each(|x| x.related(t, out)),
            Plan::Leaf(l) => {
                if let Test::Exists { set, .. } = l.test
                    && let Some(r) = t.related.get(set)
                    && !out.contains(&r.table)
                {
                    out.push(r.table);
                }
            }
            Plan::Unsettled(_) | Plan::Linked(_) => {}
        }
    }

    /// The child tables whose lookups a search reads through a related set.
    pub(crate) fn related_lookups(&self, t: &Table, out: &mut Vec<&'static str>) {
        match self {
            Plan::All(xs) | Plan::Any(xs) => xs.iter().for_each(|x| x.related_lookups(t, out)),
            Plan::Leaf(_) if self.inner().is_some_and(Plan::reads_lookups) => self.related(t, out),
            Plan::Leaf(_) | Plan::Unsettled(_) | Plan::Linked(_) => {}
        }
    }

    /// Whether a term filters on a read-model count (its rendering needs the reader's counts).
    pub(crate) fn reads_counts(&self) -> bool {
        match self {
            Plan::All(xs) | Plan::Any(xs) => xs.iter().any(Plan::reads_counts),
            Plan::Leaf(l) => matches!(l.operand, Operand::Count { .. }),
            Plan::Unsettled(_) | Plan::Linked(_) => false,
        }
    }

    /// Whether a term filters on the read-model count `name`.
    fn reads_count(&self, name: &str) -> bool {
        match self {
            Plan::All(xs) | Plan::Any(xs) => xs.iter().any(|x| x.reads_count(name)),
            Plan::Leaf(l) => matches!(l.operand, Operand::Count { name: n } if n == name),
            Plan::Unsettled(_) | Plan::Linked(_) => false,
        }
    }

    /// Whether a term filters on a read-model lookup (its rendering needs the reader's lookups).
    pub(crate) fn reads_lookups(&self) -> bool {
        match self {
            Plan::All(xs) | Plan::Any(xs) => xs.iter().any(Plan::reads_lookups),
            Plan::Leaf(l) => matches!(l.operand, Operand::Lookup { .. }),
            Plan::Unsettled(_) | Plan::Linked(_) => false,
        }
    }

    /// Target tables of the reference terms (each needs the caller's view residual to render).
    pub(crate) fn targets(&self, out: &mut Vec<String>) {
        match self {
            Plan::All(xs) | Plan::Any(xs) => xs.iter().for_each(|x| x.targets(out)),
            Plan::Leaf(l) => {
                if let Some(t) = &l.target
                    && !out.contains(t)
                {
                    out.push(t.clone());
                }
            }
            // Its target is read with its own filter.
            Plan::Unsettled(_) | Plan::Linked(_) => {}
        }
    }
    /// Does a term need the tenant's calendar (zone, week start)?
    pub(crate) fn has_relative(&self) -> bool {
        match self {
            Plan::All(xs) | Plan::Any(xs) => xs.iter().any(Plan::has_relative),
            Plan::Leaf(l) => {
                matches!(l.test, Test::Relative(_)) || self.inner().is_some_and(Plan::has_relative)
            }
            Plan::Unsettled(_) | Plan::Linked(_) => false,
        }
    }

    /// The terms not settled yet.
    pub(crate) fn waiting<'a>(&'a self, out: &mut Vec<&'a Term>) {
        match self {
            Plan::All(xs) | Plan::Any(xs) => xs.iter().for_each(|x| x.waiting(out)),
            Plan::Unsettled(x) => out.push(x),
            Plan::Leaf(_) | Plan::Linked(_) => {}
        }
    }

    /// The terms on linked records, in the order they render.
    pub(crate) fn linked(&self, out: &mut Vec<Linked>) {
        match self {
            Plan::All(xs) | Plan::Any(xs) => xs.iter().for_each(|x| x.linked(out)),
            Plan::Linked(l) => out.push((**l).clone()),
            Plan::Leaf(_) | Plan::Unsettled(_) => {}
        }
    }

    /// Whether a term reads a span of the agency's calendar.
    pub(crate) fn has_calendar(&self) -> bool {
        match self {
            Plan::All(xs) | Plan::Any(xs) => xs.iter().any(Plan::has_calendar),
            Plan::Leaf(l) => {
                matches!(l.test, Test::Relative(Period::Calendar(_)))
                    || self.inner().is_some_and(Plan::has_calendar)
            }
            Plan::Unsettled(_) | Plan::Linked(_) => false,
        }
    }
}

/// A JSON value as a value of a column type (generic edges and filters share it).
pub(crate) fn typed_value(ty: SqlType, j: &J) -> Option<Value> {
    Some(match ty {
        SqlType::Uuid => Value::Uuid(uuid::Uuid::parse_str(j.as_str()?).ok()?),
        SqlType::Text => Value::Text(j.as_str()?.to_string()),
        SqlType::Int8 => Value::Int(match j {
            J::String(s) => s.parse().ok()?,
            _ => j.as_i64()?,
        }),
        // Exact (x-decimal-field): the text, or an integer; refused when it does not fit the scale, never rounded.
        SqlType::Numeric(scale) => Value::Decimal(
            crate::db::numeric::canonical(
                &match j {
                    J::String(s) => s.clone(),
                    J::Number(n) if n.is_i64() => n.to_string(),
                    _ => return None,
                },
                scale,
            )
            .ok()?,
        ),
        SqlType::Bool => Value::Bool(match j {
            J::String(s) => s.parse().ok()?,
            _ => j.as_bool()?,
        }),
        SqlType::Timestamptz => Value::Time(
            DateTime::parse_from_rfc3339(j.as_str()?)
                .ok()?
                .with_timezone(&Utc),
        ),
        SqlType::Date => Value::Date(NaiveDate::parse_from_str(j.as_str()?, "%Y-%m-%d").ok()?),
        SqlType::Jsonb => Value::Json(j.clone()),
        SqlType::Bytea => return None,
    })
}

/// Checks one term against the contract of `t`.
fn check_term(t: &Table, x: &Term, lim: &FilterLimits) -> Result<Leaf, KernelError> {
    let field = x.field.as_str();
    let refused = |code: &str| KernelError::Invalid(Reason::new(code).with("field", field));
    if !operators(t, field).contains(&x.op.name()) {
        return Err(match &x.op {
            TermOp::Contains(_) => refused("filter.not_searchable"),
            _ if (!t.list.filter.iter().any(|f| f == field) && field != t.id_column)
                || operand(t, field).is_none() =>
            {
                refused("list.not_filterable")
            }
            op => KernelError::Invalid(
                Reason::new("filter.bad_operator")
                    .with("field", field)
                    .with("op", op.name()),
            ),
        });
    }
    typed_leaf(t, field, x, lim)
}

/// `x` typed by `field` of `t`: a refusal names the field as `x` does.
fn typed_leaf(t: &Table, field: &str, x: &Term, lim: &FilterLimits) -> Result<Leaf, KernelError> {
    let o = operand(t, field).ok_or_else(|| {
        let r = Reason::new("list.not_filterable");
        KernelError::Invalid(r.with("field", x.field.as_str()))
    })?;
    let k = kind(t, field, o);
    let test = check_test(x, o, &k, lim)?;
    Ok(Leaf {
        operand: o,
        target: match k {
            Kind::Ref(target) | Kind::RefList(target) => Some(target),
            _ => None,
        },
        internal: t.internal.contains(&o.sql()),
        test,
        own: None,
    })
}

/// The table a reference, or a list of references, leads to.
pub(crate) fn target<'a>(t: &'a Table, field: &str) -> Option<&'a String> {
    let list = || t.ref_lists.get(field).map(|l| &l.target);
    t.refs.get(field).or_else(list)
}

/// Checks the values of `x` against the type of `field`, whether or not the list takes it yet.
pub(crate) fn check_values(
    t: &Table,
    field: &str,
    x: &Term,
    lim: &FilterLimits,
) -> Result<(), KernelError> {
    typed_leaf(t, field, x, lim).map(|_| ())
}

/// Checks the values of `x` against a field of type `ty` that the tenant added.
pub(crate) fn check_own_values(ty: &str, x: &Term, lim: &FilterLimits) -> Result<(), KernelError> {
    let own = Own {
        values: "",
        code: String::new(),
        readers: vec![],
    };
    check_own(x, ty, own, lim).map(|_| ())
}

/// How a field the tenant added filters, by its declared type.
fn own_kind(ty: &str) -> Kind {
    match ty {
        "int" => Kind::Plain(SqlType::Int8),
        "decimal" => Kind::Plain(SqlType::Numeric(crate::tenant_fields::SCALE)),
        "date" => Kind::Plain(SqlType::Date),
        "bool" => Kind::Plain(SqlType::Bool),
        "choice" => Kind::Plain(SqlType::Uuid),
        // The ids chosen, as the list of references they are.
        "choices" => Kind::RefList(String::new()),
        _ => Kind::Plain(SqlType::Text),
    }
}

/// Operators a field of declared type `ty` that a tenant added accepts.
pub(crate) fn own_operators(ty: &str) -> Vec<&'static str> {
    let mut ops = match own_kind(ty) {
        Kind::Plain(SqlType::Text) => vec!["eq", "in", "not_in", "contains"],
        Kind::Plain(SqlType::Uuid) => vec!["eq", "in", "not_in"],
        Kind::Plain(SqlType::Int8 | SqlType::Numeric(_)) => vec!["eq", "range"],
        Kind::Plain(SqlType::Date) => vec!["range", "relative"],
        Kind::Plain(SqlType::Bool) => vec!["eq"],
        Kind::RefList(_) => vec!["contains_any"],
        Kind::Plain(_) | Kind::Closed(_) | Kind::Ref(_) => vec![],
    };
    ops.extend(["is_empty", "is_not_empty"]);
    ops
}

/// Checks a term on a field of type `ty` that the tenant added.
pub(crate) fn check_own(
    x: &Term,
    ty: &str,
    own: Own,
    lim: &FilterLimits,
) -> Result<Leaf, KernelError> {
    if !own_operators(ty).contains(&x.op.name()) {
        return Err(KernelError::Invalid(
            Reason::new("filter.bad_operator")
                .with("field", x.field.as_str())
                .with("op", x.op.name()),
        ));
    }
    let k = own_kind(ty);
    let operand = Operand::Own {
        ty: match &k {
            Kind::Plain(ty) => *ty,
            _ => SqlType::Jsonb,
        },
    };
    Ok(Leaf {
        test: check_test(x, operand, &k, lim)?,
        operand,
        target: None,
        internal: false,
        own: Some(Box::new(own)),
    })
}

/// Checks a term's values against what it reads.
fn check_test(x: &Term, o: Operand, k: &Kind, lim: &FilterLimits) -> Result<Test, KernelError> {
    let field = x.field.as_str();
    let too_long = |s: &str| -> Result<(), KernelError> {
        if s.chars().count() > lim.value_len as usize {
            return Err(KernelError::Invalid(
                Reason::new("filter.value_too_long")
                    .with("field", field)
                    .with("max", lim.value_len),
            ));
        }
        Ok(())
    };
    let one = |j: &J| -> Result<Value, KernelError> {
        if let Some(s) = j.as_str() {
            too_long(s)?;
        }
        let v = typed_value(o.ty(), j)
            .filter(|v| !matches!(v, Value::Json(_)))
            .ok_or_else(|| bad_value(field))?;
        if let (Kind::Closed(options), Value::Text(s)) = (k, &v)
            && !options.contains(s)
        {
            return Err(KernelError::Invalid(
                Reason::new("filter.not_an_option")
                    .with("field", field)
                    .with("value", s.as_str()),
            ));
        }
        Ok(v)
    };
    let many = |vs: &[J]| -> Result<Vec<Value>, KernelError> {
        if vs.len() > lim.values as usize {
            return Err(KernelError::Invalid(
                Reason::new("filter.too_many_values")
                    .with("field", field)
                    .with("max", lim.values),
            ));
        }
        vs.iter().map(one).collect()
    };
    Ok(match &x.op {
        // Checked by `exists` before any term check (walk): never a plain term.
        TermOp::Exists(_) => {
            return Err(KernelError::Invalid(
                Reason::new("list.not_filterable").with("field", field),
            ));
        }
        TermOp::Eq(v) => Test::Eq(one(v)?),
        TermOp::In(vs) => Test::In {
            values: many(vs)?,
            negated: false,
        },
        TermOp::NotIn(vs) => Test::In {
            values: many(vs)?,
            negated: true,
        },
        TermOp::Range { from, to } => Test::Range(
            from.as_ref().map(one).transpose()?,
            to.as_ref().map(one).transpose()?,
        ),
        TermOp::IsEmpty => Test::Empty(true),
        TermOp::IsNotEmpty => Test::Empty(false),
        TermOp::Contains(s) => {
            too_long(s)?;
            Test::Contains(s.clone())
        }
        TermOp::StartsWith(s) => {
            too_long(s)?;
            Test::StartsWith(s.clone())
        }
        TermOp::Relative(Period::Earlier(_, back)) if u32::from(*back) > lim.back => {
            return Err(bad_value(field));
        }
        TermOp::Relative(p) => Test::Relative(*p),
        TermOp::ContainsAny(vs) => {
            if vs.len() > lim.values as usize {
                return Err(KernelError::Invalid(
                    Reason::new("filter.too_many_values")
                        .with("field", field)
                        .with("max", lim.values),
                ));
            }
            let options: &[String] = match k {
                Kind::Closed(options) => options,
                Kind::RefList(_) => &[],
                _ => return Err(bad_value(field)),
            };
            let mut out = vec![];
            for j in vs {
                let s = j.as_str().ok_or_else(|| bad_value(field))?;
                too_long(s)?;
                // A list of references takes ids (rendered against the reader's view of the target).
                if matches!(k, Kind::RefList(_)) {
                    let id = uuid::Uuid::parse_str(s).map_err(|_| bad_value(field))?;
                    out.push(id.to_string());
                    continue;
                }
                if !options.iter().any(|o| o == s) {
                    return Err(KernelError::Invalid(
                        Reason::new("filter.not_an_option")
                            .with("field", field)
                            .with("value", s),
                    ));
                }
                out.push(s.to_string());
            }
            Test::ContainsAny(out)
        }
    })
}

/// Checks a filter against the contract of `t` and the declared limits.
pub(crate) fn check(t: &Table, f: &Filter, lim: &FilterLimits) -> Result<Plan, KernelError> {
    walk(t, f, lim, 0, &mut 0, false)
}

/// Checks filters that are ANDed together (a request's plain `field=value` terms and its typed filter) as one
/// filter, without counting the AND as a nesting level: the depth limit applies to what the caller nested, and the
/// term limit to all terms together. A field the tenant added is refused, as in [`check`].
pub(crate) fn check_all(
    t: &Table,
    parts: &[Filter],
    lim: &FilterLimits,
) -> Result<Option<Plan>, KernelError> {
    together(t, parts, lim, false)
}

/// [`check_all`], with a term on a field the tenant added left unsettled: for a reader who settles the plan
/// ([`crate::Kernel::settle_own`]) before it compiles, and for nobody else.
pub(crate) fn check_all_own(
    t: &Table,
    parts: &[Filter],
    lim: &FilterLimits,
) -> Result<Option<Plan>, KernelError> {
    together(t, parts, lim, true)
}

fn together(
    t: &Table,
    parts: &[Filter],
    lim: &FilterLimits,
    own: bool,
) -> Result<Option<Plan>, KernelError> {
    let mut terms = 0;
    let mut plans = parts
        .iter()
        .map(|f| walk(t, f, lim, 0, &mut terms, own))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(match plans.len() {
        0 => None,
        1 => plans.pop(),
        _ => Some(Plan::All(plans)),
    })
}

/// A list search as terms: each word is contained in one of `fields`, in any order (G-PCW-22). For a list that searches
/// a looked-up name (k-search-sources): the term reads the list's own lookup under the reader's view of its target, so
/// a record they may not see matches nothing.
pub(crate) fn search_terms(fields: &[String], text: &str) -> Vec<Filter> {
    let word = |w: &str| {
        let term = |f: &String| {
            Filter::Term(Term {
                field: f.clone(),
                op: TermOp::Contains(w.to_string()),
            })
        };
        Filter::Any(fields.iter().map(term).collect())
    };
    let mut lines: Vec<Vec<Filter>> = crate::query::search_lines(text)
        .map(|l| l.split_whitespace().map(word).collect())
        .collect();
    // one search is its words; several (one a line) are met by a record any of them finds (RULE-LST-004)
    match lines.len() {
        0 => vec![],
        1 => lines.remove(0),
        _ => vec![Filter::Any(lines.into_iter().map(Filter::All).collect())],
    }
}

/// Checks the terms of [`search_terms`]. Its words are bounded as any search's are (`query::search_words`); each
/// is here one term for every field it is looked for in, which the caller did not write and does not pay for. Nor is
/// a word too long: it finds nothing, as in a list that searches its own fields. `<set>.<field>` is looked for on the
/// child rows of a related set (k-search-related), as an `exists` term reads them.
pub(crate) fn check_search(
    t: &Table,
    words: &[Filter],
    lim: &FilterLimits,
) -> Result<Option<Plan>, KernelError> {
    fn one(t: &Table, f: &Filter, lim: &FilterLimits) -> Result<Plan, KernelError> {
        let all = |xs: &[Filter]| {
            xs.iter()
                .map(|x| one(t, x, lim))
                .collect::<Result<Vec<_>, KernelError>>()
        };
        Ok(match f {
            Filter::All(xs) => Plan::All(all(xs)?),
            Filter::Any(xs) => Plan::Any(all(xs)?),
            Filter::Term(x) => Plan::Leaf(match x.field.split_once('.') {
                None => check_term(t, x, lim)?,
                Some((name, field)) => {
                    let (set, r, child) = related_set(t, name)?;
                    let x = Term {
                        field: field.into(),
                        op: x.op.clone(),
                    };
                    held(set, r, Plan::Leaf(check_term(child, &x, lim)?))
                }
            }),
        })
    }
    if words.len() > lim.terms as usize {
        return Err(KernelError::Invalid(
            Reason::new("filter.too_many_terms").with("max", lim.terms),
        ));
    }
    let lim = FilterLimits {
        value_len: u32::MAX,
        depth: u32::MAX,
        ..*lim
    };
    let plans: Vec<Plan> = (words.iter().map(|w| one(t, w, &lim))).collect::<Result<_, _>>()?;
    Ok((!plans.is_empty()).then_some(Plan::All(plans)))
}

/// The related set `name` of `t`, its place there and its child table. Fail closed: a set whose child table is not
/// known answers nothing.
fn related_set<'t>(
    t: &'t Table,
    name: &str,
) -> Result<(usize, &'t crate::catalog::RelatedCol, &'t Table), KernelError> {
    let (set, r) = (t.related.iter().enumerate())
        .find(|(_, r)| r.name == name)
        .ok_or_else(|| {
            KernelError::Invalid(Reason::new("list.not_filterable").with("field", name))
        })?;
    Ok((set, r, r.child.as_deref().ok_or(KernelError::Forbidden)?))
}

/// The term that a child row of the related set holds `inner`.
fn held(set: usize, r: &crate::catalog::RelatedCol, inner: Plan) -> Leaf {
    Leaf {
        operand: Operand::Related { name: r.name },
        target: None,
        internal: false,
        test: Test::Exists {
            set,
            inner: Box::new(inner),
        },
        own: None,
    }
}

fn walk(
    t: &Table,
    f: &Filter,
    lim: &FilterLimits,
    depth: u32,
    terms: &mut u32,
    own: bool,
) -> Result<Plan, KernelError> {
    match f {
        Filter::All(xs) | Filter::Any(xs) => {
            if depth >= lim.depth {
                return Err(KernelError::Invalid(
                    Reason::new("filter.too_deep").with("max", lim.depth),
                ));
            }
            let kids = xs
                .iter()
                .map(|x| walk(t, x, lim, depth + 1, terms, own))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(match f {
                Filter::All(_) => Plan::All(kids),
                _ => Plan::Any(kids),
            })
        }
        Filter::Term(x) => {
            *terms += 1;
            // Counted before checking: an oversized filter is refused without typing every term.
            if *terms > lim.terms {
                return Err(KernelError::Invalid(
                    Reason::new("filter.too_many_terms").with("max", lim.terms),
                ));
            }
            // A field of a linked record is in the contract only by an agency's filter, whole.
            let linked = || x.field.contains('.') && t.list.filter.contains(&x.field);
            if own && (crate::tenant_fields::names_one(t, &x.field) || linked()) {
                return Ok(Plan::Unsettled(x.clone()));
            }
            if let TermOp::Exists(inner) = &x.op {
                return exists(t, &x.field, inner, lim, depth, terms).map(Plan::Leaf);
            }
            check_term(t, x, lim).map(Plan::Leaf)
        }
    }
}

/// An `exists` term (G-PCW-18): `field` names a related set of `t`, and its inner filter is checked against the
/// child table with the same limits (an `exists` is one level of depth, its terms count with the outer ones). The
/// inner terms name only the set's fields: any other field, a hidden or internal one included, is refused as an
/// unknown field is (`list.not_filterable`), so no condition is ever answered on what the reader may not see. An
/// `exists` inside another is refused (`filter.nested_exists`).
fn exists(
    t: &Table,
    field: &str,
    inner: &Filter,
    lim: &FilterLimits,
    depth: u32,
    terms: &mut u32,
) -> Result<Leaf, KernelError> {
    let (set, r, child) = related_set(t, field)?;
    fn names(f: &Filter, fields: &[&str]) -> Result<(), KernelError> {
        match f {
            Filter::All(xs) | Filter::Any(xs) => xs.iter().try_for_each(|x| names(x, fields)),
            Filter::Term(x) if matches!(x.op, TermOp::Exists(_)) => Err(KernelError::Invalid(
                Reason::new("filter.nested_exists").with("field", x.field.as_str()),
            )),
            Filter::Term(x) if !fields.contains(&x.field.as_str()) => Err(KernelError::Invalid(
                Reason::new("list.not_filterable").with("field", x.field.as_str()),
            )),
            Filter::Term(_) => Ok(()),
        }
    }
    names(inner, &r.fields)?;
    if depth >= lim.depth {
        return Err(KernelError::Invalid(
            Reason::new("filter.too_deep").with("max", lim.depth),
        ));
    }
    let plan = walk(child, inner, lim, depth + 1, terms, false)?;
    Ok(held(set, r, plan))
}

fn code_of(e: &KernelError) -> String {
    match e {
        KernelError::Invalid(r) | KernelError::Refused(r) | KernelError::Unavailable(r) => {
            r.code.clone()
        }
        _ => "internal.error".into(),
    }
}

/// A stored filter read against today's contract: terms the contract no longer accepts are dropped, each with
/// `view.filter_dropped` (`field`, `cause`); a group left empty is dropped with them. If what is left breaks a
/// limit (limits lowered since), the whole filter is dropped with `view.filter_over_limit`. Never fails.
pub(crate) fn degrade(t: &Table, f: &Filter, lim: &FilterLimits) -> (Option<Filter>, Vec<Reason>) {
    fn prune(t: &Table, f: &Filter, lim: &FilterLimits, out: &mut Vec<Reason>) -> Option<Filter> {
        match f {
            Filter::All(xs) | Filter::Any(xs) => {
                let kept: Vec<Filter> = xs.iter().filter_map(|x| prune(t, x, lim, out)).collect();
                if kept.is_empty() {
                    return None;
                }
                Some(match f {
                    Filter::All(_) => Filter::All(kept),
                    _ => Filter::Any(kept),
                })
            }
            // An `exists` term (G-PCW-18) is checked as a filter checks it, its inner filter with it: kept or
            // dropped whole, never pruned inside (a narrower inner filter would match more rows than were saved).
            Filter::Term(x) => match match &x.op {
                TermOp::Exists(inner) => exists(t, &x.field, inner, lim, 0, &mut 1).map(|_| ()),
                _ => check_term(t, x, lim).map(|_| ()),
            } {
                Ok(()) => Some(f.clone()),
                Err(e) => {
                    out.push(
                        Reason::new("view.filter_dropped")
                            .with("field", x.field.as_str())
                            .with("cause", code_of(&e)),
                    );
                    None
                }
            },
        }
    }
    let mut out = vec![];
    let kept = prune(t, f, lim, &mut out);
    match kept {
        Some(k) => match check(t, &k, lim) {
            Ok(_) => (Some(k), out),
            Err(e) => {
                out.push(Reason::new("view.filter_over_limit").with("cause", code_of(&e)));
                (None, out)
            }
        },
        None => (None, out),
    }
}

/// The table a filter term's values are ids of: a reference's target, a list of references' target, or the entity
/// itself for its own id (G-PCA-7: `id in [..]` names records of `t`, hidden from a reader like any reference).
fn id_target(t: &Table, field: &str) -> Option<String> {
    if let Some(target) = t.refs.get(field) {
        return Some(target.clone());
    }
    if let Some(rl) = t.ref_lists.get(field) {
        return Some(rl.target.clone());
    }
    (field == t.id_column).then(|| t.name.to_string())
}

/// The reference values a filter holds, per target table (to ask which the reader can see).
pub(crate) fn ref_values(
    t: &Table,
    f: &Filter,
    out: &mut BTreeMap<String, std::collections::BTreeSet<uuid::Uuid>>,
) {
    match f {
        Filter::All(xs) | Filter::Any(xs) => xs.iter().for_each(|x| ref_values(t, x, out)),
        Filter::Term(x) => {
            let Some(target) = id_target(t, x.field.as_str()) else {
                return;
            };
            let vals: Vec<&J> = match &x.op {
                TermOp::Eq(v) => vec![v],
                TermOp::In(vs) | TermOp::NotIn(vs) | TermOp::ContainsAny(vs) => vs.iter().collect(),
                _ => vec![],
            };
            let ids = vals
                .into_iter()
                .filter_map(|v| v.as_str().and_then(|s| uuid::Uuid::parse_str(s).ok()));
            out.entry(target).or_default().extend(ids);
        }
    }
}

/// A filter as one reader may see it: reference values outside `visible` are removed (an `eq`, or an `in` /
/// `not_in` left with no value, goes entirely), each field once with `view.value_hidden`, so a shared view never
/// hands its reader the id of a record they cannot see. A hidden id matches nothing for this reader anyway, so
/// removing it from `in` and `not_in` keeps their meaning; a dropped `eq` is reported.
pub(crate) fn hide_refs(
    t: &Table,
    f: &Filter,
    visible: &std::collections::BTreeSet<uuid::Uuid>,
    out: &mut Vec<Reason>,
) -> Option<Filter> {
    match f {
        Filter::All(xs) | Filter::Any(xs) => {
            let kept: Vec<Filter> = xs
                .iter()
                .filter_map(|x| hide_refs(t, x, visible, out))
                .collect();
            if kept.is_empty() {
                return None;
            }
            Some(match f {
                Filter::All(_) => Filter::All(kept),
                _ => Filter::Any(kept),
            })
        }
        Filter::Term(x) if id_target(t, x.field.as_str()).is_some() => {
            let seen = |v: &J| {
                v.as_str()
                    .and_then(|s| uuid::Uuid::parse_str(s).ok())
                    .is_some_and(|u| visible.contains(&u))
            };
            let hidden = |n: usize| {
                Reason::new("view.value_hidden")
                    .with("field", x.field.as_str())
                    .with("count", n)
            };
            match &x.op {
                TermOp::Eq(v) if !seen(v) => {
                    out.push(hidden(1));
                    None
                }
                TermOp::In(vs) | TermOp::NotIn(vs) | TermOp::ContainsAny(vs) => {
                    let kept: Vec<J> = vs.iter().filter(|v| seen(v)).cloned().collect();
                    if kept.len() < vs.len() {
                        out.push(hidden(vs.len() - kept.len()));
                    }
                    if kept.is_empty() {
                        return None;
                    }
                    let op = match &x.op {
                        TermOp::In(_) => TermOp::In(kept),
                        TermOp::ContainsAny(_) => TermOp::ContainsAny(kept),
                        _ => TermOp::NotIn(kept),
                    };
                    Some(Filter::Term(Term {
                        field: x.field.clone(),
                        op,
                    }))
                }
                _ => Some(f.clone()),
            }
        }
        Filter::Term(_) => Some(f.clone()),
    }
}

/// The tenant's calendar at the time of the request (relative periods).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Calendar {
    pub now: DateTime<Utc>,
    pub zone: Tz,
    pub week_start: Weekday,
    /// The days `[from, to)` of each span of the agency's own calendar now; none between two terms, say.
    pub spans: [Option<(NaiveDate, NaiveDate)>; CALENDAR_SPANS.len()],
}

impl Calendar {
    pub(crate) fn today(&self) -> NaiveDate {
        self.now.with_timezone(&self.zone).date_naive()
    }
}

/// `[from, to)` in local days.
pub(crate) fn period_days(
    p: Period,
    today: NaiveDate,
    week_start: Weekday,
) -> Option<(NaiveDate, NaiveDate)> {
    let plus = |d: NaiveDate, n: u32| d.checked_add_days(chrono::Days::new(n.into()));
    let minus = |d: NaiveDate, n: u32| d.checked_sub_days(chrono::Days::new(n.into()));
    Some(match p {
        Period::Today => (today, plus(today, 1)?),
        Period::ThisWeek => {
            let start = minus(today, today.weekday().days_since(week_start))?;
            (start, plus(start, 7)?)
        }
        Period::ThisMonth => {
            let start = today.with_day(1)?;
            (start, start.checked_add_months(chrono::Months::new(1))?)
        }
        Period::Last3Months => {
            let start = today
                .with_day(1)?
                .checked_sub_months(chrono::Months::new(2))?;
            (start, start.checked_add_months(chrono::Months::new(3))?)
        }
        Period::ThisYear => {
            let start = NaiveDate::from_ymd_opt(today.year(), 1, 1)?;
            (
                start,
                NaiveDate::from_ymd_opt(today.year().checked_add(1)?, 1, 1)?,
            )
        }
        Period::LastDays(n) => (minus(today, n - 1)?, plus(today, 1)?),
        Period::NextDays(n) => (today, plus(today, n)?),
        // The current span, moved back by whole periods: its length in days for a day or a week, in calendar
        // months otherwise (so a month back from March is February, whatever its length).
        Period::Earlier(c, back) => {
            let (from, to) = period_days(c.current(), today, week_start)?;
            let b = u32::from(back);
            let months = |d: NaiveDate, m: u32| d.checked_sub_months(chrono::Months::new(m));
            match c {
                CalendarSpan::Day => (minus(from, b)?, minus(to, b)?),
                CalendarSpan::Week => (minus(from, 7 * b)?, minus(to, 7 * b)?),
                CalendarSpan::Month => (months(from, b)?, months(to, b)?),
                CalendarSpan::ThreeMonths => (months(from, 3 * b)?, months(to, 3 * b)?),
                CalendarSpan::Year => (months(from, 12 * b)?, months(to, 12 * b)?),
            }
        }
        Period::Calendar(_) => return None,
    })
}

/// The first instant of a local day: local midnight, or the end of a daylight-saving gap that swallows it.
pub(crate) fn local_midnight(zone: Tz, d: NaiveDate) -> Option<DateTime<Utc>> {
    let midnight = d.and_hms_opt(0, 0, 0)?;
    let step = TimeDelta::minutes(15);
    let mut local = midnight;
    // A gap never spans a whole day, so the first valid quarter hour of the day is found within it.
    while local.date() == d {
        if let Some(t) = zone.from_local_datetime(&local).earliest() {
            return Some(t.with_timezone(&Utc));
        }
        local += step;
    }
    None
}

/// A checked filter with what rendering needs: each reference target's view residual and the calendar.
pub(crate) struct Compiled<'a> {
    pub plan: Plan,
    /// The filtered table and its counts under the reader's view (terms on a count render the list's count).
    pub outer: &'a Table,
    pub counts: Vec<crate::query::Count<'a>>,
    /// The filtered table's lookups under the reader's view (terms on a lookup render the list's lookup).
    pub lookups: Vec<crate::query::Lookup<'a>>,
    pub targets: BTreeMap<String, (&'a Table, Residual)>,
    pub calendar: Option<Calendar>,
    /// The caller's `view_internal` on the filtered table, for terms on internal fields.
    pub internal_view: Residual,
    /// The filtered table's `self_view` (owner decision V, ADR 004): its fields and where the caller reads them, the
    /// same mask a read uses (`view_internal`, or the row's own person). A term on one of those fields matches where
    /// that mask holds, and nowhere else. A `guardian_view` field keeps `view_internal` alone: a guardian reads the
    /// rows it widens as a summary, where a filter on it is refused (`list.summary_only`).
    pub self_view: Option<(&'a [&'static str], Residual)>,
    /// The caller's `view` on the child table of each `exists` term (G-PCW-18), by table name.
    pub related: BTreeMap<&'static str, Residual>,
    /// The lookups of those child tables, as the caller reads them, for a search through a related set.
    pub related_lookups: BTreeMap<&'static str, Vec<crate::query::Lookup<'a>>>,
    /// Each term on a linked record, compiled on its target with the caller's view of it.
    pub linked: Vec<(Linked, Residual, Compiled<'a>)>,
}

impl Compiled<'_> {
    /// Whether a term asks about a related set, or a count, of records none of which the caller may see (no policy lets
    /// them, or its module is off): it holds nowhere, whatever is stored. (A share's part takes no linked record.)
    pub(crate) fn unseen(&self) -> bool {
        self.related.values().any(|v| *v == Residual::Never)
            || (self.counts.iter()).any(|c| c.unseen() && self.plan.reads_count(c.name))
    }
}

fn param(v: &Value) -> Result<Param, KernelError> {
    Ok(match v {
        Value::Uuid(u) => Param::Uuid(*u),
        Value::Text(s) => Param::Text(s.clone()),
        Value::Int(i) => Param::Int8(*i),
        Value::Decimal(d) => Param::Numeric(d.clone()),
        Value::Bool(b) => Param::Bool(*b),
        Value::Time(t) => Param::Time(*t),
        Value::Date(d) => Param::Date(*d),
        Value::Null | Value::Json(_) => {
            return Err(KernelError::Config(
                "filter value without a scalar type".into(),
            ));
        }
    })
}

fn array(vs: &[Value]) -> Result<Param, KernelError> {
    let uuids: Option<Vec<_>> = vs
        .iter()
        .map(|v| match v {
            Value::Uuid(u) => Some(*u),
            _ => None,
        })
        .collect();
    if let Some(u) = uuids {
        return Ok(Param::UuidArray(u));
    }
    vs.iter()
        .map(|v| match v {
            Value::Text(s) => Ok(s.clone()),
            _ => Err(KernelError::Config(
                "list values must be text or uuid".into(),
            )),
        })
        .collect::<Result<_, _>>()
        .map(Param::TextArray)
}

impl Compiled<'_> {
    /// The filter as one SQL condition. Names come from the catalog, values are bound.
    pub(crate) fn render(&self, b: &mut Binder) -> Result<String, KernelError> {
        self.node(&self.plan, b)
    }

    fn node(&self, p: &Plan, b: &mut Binder) -> Result<String, KernelError> {
        let (xs, join) = match p {
            Plan::Leaf(l) => return self.leaf(l, b),
            Plan::Linked(l) => return self.through(l, b),
            Plan::Unsettled(x) => {
                return Err(KernelError::Config(format!("{} is not settled", x.field)));
            }
            Plan::All(xs) => (xs, " AND "),
            Plan::Any(xs) => (xs, " OR "),
        };
        let parts = xs
            .iter()
            .map(|x| self.node(x, b))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(format!("({})", parts.join(join)))
    }

    /// Rows whose linked record the caller sees and which matches there: one they cannot see matches no value.
    fn through(&self, l: &Linked, b: &mut Binder) -> Result<String, KernelError> {
        let found = self.linked.iter().find(|(x, ..)| x == l);
        let (_, view, on) = found.ok_or(KernelError::Forbidden)?;
        let cond = on.render(b)?;
        let ids = crate::query::visible_ids_where(on.outer, b, view, cond)?;
        let cond = format!("({} IN ({ids}))", l.by);
        match l.internal {
            true => self.where_internal(l.by, cond, b),
            false => Ok(cond),
        }
    }

    /// `cond` restricted to visible targets for a reference term (a hidden id matches like a missing one).
    fn visible(&self, l: &Leaf, cond: String, b: &mut Binder) -> Result<String, KernelError> {
        let Some(target) = &l.target else {
            return Ok(cond);
        };
        // Fail closed: a reference term renders only with its target's residual.
        let (tt, view) = self.targets.get(target).ok_or(KernelError::Forbidden)?;
        let sub = visible_ids(tt, b, view)?;
        Ok(format!("({cond} AND {} IN ({sub}))", l.operand.sql()))
    }

    fn leaf(&self, l: &Leaf, b: &mut Binder) -> Result<String, KernelError> {
        let cond = self.term(l, b)?;
        if let Some(own) = &l.own {
            let seen = self.any_of(&own.readers, b)?;
            return Ok(format!("({cond} AND {seen})"));
        }
        if !l.internal {
            return Ok(cond);
        }
        self.where_internal(l.operand.sql(), cond, b)
    }

    /// `cond` on the rows where the caller reads `field`, an internal one.
    fn where_internal(
        &self,
        field: &str,
        cond: String,
        b: &mut Binder,
    ) -> Result<String, KernelError> {
        // Fail closed: a term on an internal field renders only with the caller's `view_internal`, widened on a
        // self-viewed field to the rows where the caller reads it unmasked (their own): the term never
        // answers from a value the reader would see as null.
        let mut mask = self.internal_view.clone();
        if let Some((fields, view)) = &self.self_view
            && fields.contains(&field)
        {
            mask = crate::access::either(mask, view.clone());
        }
        Ok(match &mask {
            Residual::Always => cond,
            // The term stays (its values are bound and must keep their types), never true.
            Residual::Never => format!("({cond} AND false)"),
            Residual::Conditional(r) => format!("({cond} AND ({}))", render(r, b)?),
        })
    }

    /// Rows of the filtered table on which one of `rs` holds.
    fn any_of(&self, rs: &[Residual], b: &mut Binder) -> Result<String, KernelError> {
        let mut any = vec!["false".to_string()];
        for r in rs {
            match r {
                Residual::Always => return Ok("true".into()),
                Residual::Never => {}
                Residual::Conditional(r) => any.push(format!("({})", render(r, b)?)),
            }
        }
        Ok(format!("({})", any.join(" OR ")))
    }

    /// `EXISTS (SELECT 1 FROM <child> AS _ex WHERE <tenant> AND _ex.by = outer.on AND <where> AND <view> AND
    /// <inner>)`: the inner terms and the view residual name the child's columns unqualified, which resolve to `_ex`.
    /// Fail closed: without the caller's view of the child the term is never true. A lookup of the child names the
    /// child's table, so the row goes by that name where one is read (never the outer table's, checked at load).
    fn exists(&self, set: usize, inner: &Plan, b: &mut Binder) -> Result<String, KernelError> {
        let r = (self.outer.related.get(set))
            .ok_or_else(|| KernelError::Config("no related set".into()))?;
        let child = r.child.as_deref().ok_or(KernelError::Forbidden)?;
        let access = match self.related.get(child.name).ok_or(KernelError::Forbidden)? {
            Residual::Never => return Ok("false".into()),
            Residual::Always => String::new(),
            Residual::Conditional(v) => {
                child.access.as_ref().ok_or(KernelError::Forbidden)?;
                format!(" AND ({})", render(v, b)?)
            }
        };
        let cfg = |c: &str| KernelError::Config(format!("related {}: no column {c}", r.name));
        let by = child.column(r.by).ok_or_else(|| cfg(r.by))?.name;
        let on = match r.on {
            None => self.outer.id_column,
            Some(f) => self.outer.column(f).ok_or_else(|| cfg(f))?.name,
        };
        let lookups = match inner.reads_lookups() {
            true => {
                (self.related_lookups.get(child.name).cloned()).ok_or(KernelError::Forbidden)?
            }
            false => vec![],
        };
        let row = match lookups.is_empty() {
            true => "_ex",
            false if child.name == self.outer.name => return Err(cfg("of its own")),
            false => child.name,
        };
        let mut narrow = String::new();
        for (f, vals) in &r.where_in {
            let col = child.column(f).ok_or_else(|| cfg(f))?.name;
            let ph = b.bind(Param::TextArray(vals.clone()));
            narrow.push_str(&format!(" AND {row}.{col} = ANY({ph})"));
        }
        let inner = Compiled {
            plan: inner.clone(),
            outer: child,
            counts: vec![],
            lookups,
            targets: BTreeMap::new(),
            calendar: self.calendar,
            internal_view: Residual::Never,
            self_view: None,
            related: BTreeMap::new(),
            related_lookups: BTreeMap::new(),
            linked: vec![],
        }
        .render(b)?;
        Ok(format!(
            "EXISTS (SELECT 1 FROM {rel} AS {row} WHERE {row}.{tc} = {t1} AND {row}.{by} = {o}.{on}{narrow}{access} AND {inner})",
            rel = child.name,
            tc = child.tenant_column,
            t1 = Binder::TENANT,
            o = self.outer.name,
        ))
    }

    fn term(&self, l: &Leaf, b: &mut Binder) -> Result<String, KernelError> {
        if let Operand::Lookup { name, .. } = l.operand
            && let Some(pattern) = match &l.test {
                Test::Contains(s) => Some(like_pattern(s)),
                Test::StartsWith(s) => Some(prefix_pattern(s)),
                _ => None,
            }
            && let Some(c) = self.lookups.iter().find(|c| c.name == name)
            && let Some(sql) = crate::query::lookup_like(c, self.outer, &pattern, b)?
        {
            return Ok(sql);
        }
        let col = match l.operand {
            Operand::Column { name, .. } => name.to_string(),
            Operand::Count { name } => {
                let c = self
                    .counts
                    .iter()
                    .find(|c| c.name == name)
                    .ok_or_else(|| KernelError::Config(format!("count {name} not read")))?;
                crate::query::count_expr(c, self.outer, b)?
            }
            Operand::Lookup { name, ty } => {
                let c = self
                    .lookups
                    .iter()
                    .find(|c| c.name == name)
                    .ok_or_else(|| KernelError::Config(format!("lookup {name} not read")))?;
                let shown = crate::query::lookup_expr(c, self.outer, &[], b)?;
                match ty {
                    SqlType::Timestamptz => format!("({shown})::timestamptz"),
                    _ => shown,
                }
            }
            Operand::Own { ty } => {
                let own = l.own.as_ref().ok_or(KernelError::Forbidden)?;
                crate::query::tenant_value_expr(own, ty, self.outer, b)
            }
            Operand::Related { .. } => {
                let Test::Exists { set, inner } = &l.test else {
                    return Err(KernelError::Config(
                        "a related set takes exists only".into(),
                    ));
                };
                return self.exists(*set, inner, b);
            }
        };
        let col = col.as_str();
        Ok(match &l.test {
            Test::Exists { .. } => {
                return Err(KernelError::Config(
                    "exists renders on a related set only".into(),
                ));
            }
            Test::Eq(v) => {
                let ph = b.bind(param(v)?);
                self.visible(l, format!("{col} = {ph}"), b)?
            }
            Test::In { values, negated } => {
                let ph = b.bind(array(values)?);
                let cond = self.visible(l, format!("{col} = ANY({ph})"), b)?;
                match (negated, l.operand.nullable()) {
                    (false, _) => cond,
                    // "Not in" keeps rows that have no value (NULL is never in the list).
                    (true, true) => format!("({col} IS NULL OR NOT {cond})"),
                    (true, false) => format!("(NOT {cond})"),
                }
            }
            Test::Range(from, to) => {
                let mut parts = vec![];
                if let Some(v) = from {
                    parts.push(format!("{col} >= {}", b.bind(param(v)?)));
                }
                if let Some(v) = to {
                    parts.push(format!("{col} < {}", b.bind(param(v)?)));
                }
                format!("({})", parts.join(" AND "))
            }
            // A list is empty with no value or with none in it, as a source's `or_empty` reads it (ADR 035).
            Test::Empty(true) if l.operand.is_json() => {
                format!("({col} IS NULL OR {col} = '[]'::jsonb)")
            }
            Test::Empty(false) if l.operand.is_json() => {
                format!("({col} IS NOT NULL AND {col} <> '[]'::jsonb)")
            }
            Test::Empty(true) => format!("({col} IS NULL)"),
            Test::Empty(false) => format!("({col} IS NOT NULL)"),
            Test::Contains(s) => {
                format!("({})", like(col, &b.bind(Param::Text(like_pattern(s)))))
            }
            Test::StartsWith(s) => {
                format!("({})", like(col, &b.bind(Param::Text(prefix_pattern(s)))))
            }
            Test::ContainsAny(vs) if l.target.is_some() => {
                // A list of references: one of its ids is among the values AND visible to the reader (fail closed:
                // only with the target's residual), so an id the reader cannot see matches nothing.
                let target = l.target.as_ref().ok_or(KernelError::Forbidden)?;
                let (tt, view) = self.targets.get(target).ok_or(KernelError::Forbidden)?;
                let ph = b.bind(Param::TextArray(vs.clone()));
                let sub = visible_ids(tt, b, view)?;
                format!(
                    "(EXISTS (SELECT 1 FROM jsonb_array_elements_text({col}) AS e(v) \
                     WHERE e.v = ANY({ph}) AND e.v::uuid IN ({sub})))"
                )
            }
            Test::ContainsAny(vs) => {
                let ph = b.bind(Param::TextArray(vs.clone()));
                self.visible(l, format!("jsonb_exists_any({col}, {ph})"), b)?
            }
            Test::Relative(p) => {
                let cal = self.calendar.ok_or_else(|| {
                    KernelError::Config("relative span without a calendar".into())
                })?;
                let days = match p {
                    // No term or year holds today: nothing is in it.
                    Period::Calendar(i) => match cal.spans[*i] {
                        Some(days) => Some(days),
                        None => return Ok("false".into()),
                    },
                    p => period_days(*p, cal.today(), cal.week_start),
                };
                let (from, to) = days.ok_or_else(|| {
                    KernelError::Invalid(Reason::new("filter.bad_value").with("field", col))
                })?;
                let (a, z) = match l.operand.ty() {
                    SqlType::Date => (Param::Date(from), Param::Date(to)),
                    _ => {
                        let at = |d| {
                            local_midnight(cal.zone, d).ok_or_else(|| {
                                KernelError::Invalid(
                                    Reason::new("filter.bad_value").with("field", col),
                                )
                            })
                        };
                        (Param::Time(at(from)?), Param::Time(at(to)?))
                    }
                };
                format!("({col} >= {} AND {col} < {})", b.bind(a), b.bind(z))
            }
        })
    }
}
