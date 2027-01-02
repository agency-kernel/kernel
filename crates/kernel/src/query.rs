//! The tenant-bound query builder. Every statement it builds starts its parameters with the tenant (`$1`) and its
//! `WHERE` (or `VALUES`) with `<tenant_column> = $1`, taken from table metadata. Field names come from the catalog
//! only; values are always bound. There is no way to build a tenant-table statement without the predicate.
use chrono::{DateTime, NaiveDate, Utc};
use kernel_api::{Dir, ListQuery, Op, Reason, Record, TenantId, Value};
use uuid::Uuid;

use crate::KernelError;
use crate::access::{Residual, render};
use crate::catalog::{OverCols, SqlType, Table};
use crate::db::{Param, param_for};
use crate::filter::Compiled;
use crate::integrity::RecordWrite;

/// Row limits of list queries, from the declared keys `kernel.list_limit_default` and `kernel.list_limit_max` (H11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ListLimits {
    pub default: u32,
    pub max: u32,
}

/// SQL text plus its parameters, `$1` always the tenant.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Built {
    pub sql: String,
    pub params: Vec<Param>,
}

/// Collects parameters. Created with the tenant already bound as `$1`.
pub(crate) struct Binder {
    params: Vec<Param>,
}

impl Binder {
    pub(crate) const TENANT: &'static str = "$1";

    pub(crate) fn new(tenant: TenantId) -> Self {
        Self {
            params: vec![Param::Uuid(tenant.0)],
        }
    }
    pub(crate) fn bind(&mut self, p: Param) -> String {
        self.params.push(p);
        format!("${}", self.params.len())
    }
    #[cfg(test)]
    pub(crate) fn into_params(self) -> Vec<Param> {
        self.params
    }
    pub(crate) fn finish(self, sql: String) -> Built {
        Built {
            sql,
            params: self.params,
        }
    }
}

/// A stored reference label as one reader may see it: the label of a target the reader can view, else null
/// (lesson S66: a copy never shows more than its source would). Or an internal field (`access.internal`, ADR 004
/// field masks) as one reader may see it: shown where the reader may `view_internal` the row itself, else null.
pub(crate) struct LabelMask<'a> {
    pub column: &'static str,
    pub of: &'static str,
    pub target: &'a Table,
    /// The reader's view of the target (`view_internal` of the row itself for an internal field).
    pub view: Residual,
    /// An internal field of the row: `view` is rendered on the row itself, not through a target.
    pub internal: bool,
    /// The rows that show the column at all (G41: a field outside `access.summary` shows only where the reader may
    /// `view` the row, not where they may only `view_summary` it), rendered on the row itself; `None`: every row.
    pub row: Option<Residual>,
    /// The rows the reader reads in full (G41), the same on every mask of one read: a count or lookup outside the
    /// summary shows on these only. Never `row`, which a `guardian_view` field widens to the reader's children
    /// (f-guardian-child): a count is no guardian field. `None`: no summary-only reader.
    pub full: Option<Residual>,
}

/// `CASE WHEN EXISTS (target row of `of` under the reader's view) THEN label END`. A label without a mask reads
/// as null, so a read path that forgets the masks shows no label rather than a hidden one. An internal field
/// (`access.internal`) reads `CASE WHEN <the reader's view_internal on this row> THEN field END`, rendered on the
/// row itself (in a `RETURNING` too: on the row as written); without a mask it is a kernel read (the write path's
/// current row, rules, guards) and reads as stored. Every caller-facing read takes [`Kernel::label_masks`].
fn label_expr(
    t: &Table,
    col: &str,
    masks: &[LabelMask],
    b: &mut Binder,
) -> Result<String, KernelError> {
    let mut inner = mask_expr(t, col, masks, b)?;
    // The label of an internal reference takes the row's `view_internal` as well as its target's view.
    if is_label(t, col)
        && let Some(m) = masks.iter().find(|m| m.column == col && m.internal)
    {
        inner = row_only(t, inner, Some(&m.view), b)?;
    }
    let row = masks
        .iter()
        .find(|m| m.column == col)
        .and_then(|m| m.row.as_ref());
    row_only(t, inner, row, b)
}

/// `expr` where the row is one of `row` (G41: a field outside the summary, for a reader who may read some rows as a
/// summary only), null elsewhere; `expr` itself with no row mask.
fn row_only(
    t: &Table,
    expr: String,
    row: Option<&Residual>,
    b: &mut Binder,
) -> Result<String, KernelError> {
    Ok(match row {
        None | Some(Residual::Always) => expr,
        Some(Residual::Never) => format!("(CASE WHEN false THEN {expr} END)"),
        Some(Residual::Conditional(r)) => {
            t.access.as_ref().ok_or(KernelError::Forbidden)?;
            format!("(CASE WHEN ({}) THEN {expr} END)", render(r, b)?)
        }
    })
}

/// The rows a summary-only reader reads in full (G41), from the masks `label_masks` built: a count or lookup outside
/// the table's summary shows on those rows only. `None`: no summary-only reader, every row.
fn full_rows<'a>(masks: &'a [LabelMask]) -> Option<&'a Residual> {
    masks.iter().find_map(|m| m.full.as_ref())
}

/// [`label_expr`] before its row mask.
fn mask_expr(
    t: &Table,
    col: &str,
    masks: &[LabelMask],
    b: &mut Binder,
) -> Result<String, KernelError> {
    let label = is_label(t, col);
    // Hidden: null, typed as the column (an internal field keeps its own type in a write's answer).
    let hidden = if label {
        // A label copying a field (G61) has that field's type; a display label is text.
        let ty = t
            .columns
            .iter()
            .find(|c| c.name == col)
            .map_or("text", |c| c.ty.sql());
        format!("NULL::{ty}")
    } else {
        format!("(CASE WHEN false THEN {}.{col} END)", t.name)
    };
    let of = |m: &&LabelMask| m.column == col && !(label && m.internal);
    let Some(m) = masks.iter().find(of) else {
        return Ok(if label { hidden } else { col.to_string() });
    };
    if m.internal {
        return Ok(match &m.view {
            Residual::Never => hidden,
            Residual::Always => format!("{}.{col}", t.name),
            Residual::Conditional(r) => {
                t.access.as_ref().ok_or(KernelError::Forbidden)?;
                format!("(CASE WHEN ({}) THEN {}.{col} END)", render(r, b)?, t.name)
            }
        });
    }
    let access = match &m.view {
        Residual::Never => return Ok(hidden),
        Residual::Always => String::new(),
        Residual::Conditional(r) => {
            m.target.access.as_ref().ok_or(KernelError::Forbidden)?;
            format!(" AND ({})", render(r, b)?)
        }
    };
    Ok(format!(
        "(CASE WHEN EXISTS (SELECT 1 FROM {tt} AS _lt WHERE _lt.{tc} = {t1} AND _lt.{tid} = {o}.{of}{access}) THEN {o}.{col} END)",
        tt = m.target.name,
        tc = m.target.tenant_column,
        t1 = Binder::TENANT,
        tid = m.target.id_column,
        o = t.name,
        of = m.of,
    ))
}

fn is_label(t: &Table, col: &str) -> bool {
    t.labels.iter().any(|l| l.column == col)
}

/// A column read through a mask: a reference label, an internal field, or a field outside the table's summary (G41).
fn is_masked(t: &Table, col: &str) -> bool {
    is_label(t, col)
        || t.internal.contains(&col)
        || (!t.summary.is_empty()
            && !t.summary.contains(&col)
            && col != t.id_column
            && col != t.tenant_column)
}

/// The output columns, in catalog order, with every reference label and internal field masked for the reader.
fn projection(t: &Table, masks: &[LabelMask], b: &mut Binder) -> Result<String, KernelError> {
    let mut out = vec![];
    for c in &t.columns {
        if is_masked(t, c.name) {
            out.push(format!(
                "{} AS {}",
                label_expr(t, c.name, masks, b)?,
                c.name
            ));
        } else {
            out.push(c.name.to_string());
        }
    }
    Ok(out.join(", "))
}

/// A readable column inside a condition: a label or an internal field is its masked expression.
pub(crate) fn cond_col(
    t: &Table,
    col: &str,
    masks: &[LabelMask],
    b: &mut Binder,
) -> Result<String, KernelError> {
    if is_masked(t, col) {
        label_expr(t, col, masks, b)
    } else {
        Ok(col.to_string())
    }
}

/// `WHERE tenant = $1 [AND (extra)...] [AND (access)]`.
fn where_clause(
    t: &Table,
    b: &mut Binder,
    extra: Vec<String>,
    access: &Residual,
) -> Result<String, KernelError> {
    let mut parts = vec![format!("{} = {}", t.tenant_column, Binder::TENANT)];
    // Each condition in its own parentheses: an `OR` inside one can never reach past the tenant predicate or the
    // access residual, whatever its renderer does (review of rich filters, F1).
    parts.extend(extra.into_iter().map(|e| format!("({e})")));
    match access {
        Residual::Always => {}
        // Callers short-circuit before building; keep the statement correct anyway.
        Residual::Never => parts.push("false".into()),
        Residual::Conditional(c) => {
            // A table without an access map is never exposed with a condition (fail closed).
            t.access.as_ref().ok_or(KernelError::Forbidden)?;
            parts.push(format!("({})", render(c, b)?));
        }
    }
    Ok(format!("WHERE {}", parts.join(" AND ")))
}

fn readable_field<'a>(t: &'a Table, f: &str) -> Result<&'a str, KernelError> {
    let c = t
        .column(f)
        .ok_or_else(|| KernelError::Invalid(Reason::new("field.unknown").with("field", f)))?;
    if c.name == t.tenant_column {
        return Err(KernelError::Invalid(Reason::new("field.tenant_implicit")));
    }
    Ok(c.name)
}

fn writable_field<'a>(t: &'a Table, f: &str) -> Result<&'a str, KernelError> {
    let c = t
        .column(f)
        .ok_or_else(|| KernelError::Invalid(Reason::new("field.unknown").with("field", f)))?;
    if c.kernel_owned {
        return Err(KernelError::Invalid(
            Reason::new("field.kernel_owned").with("field", f),
        ));
    }
    Ok(c.name)
}

/// A count of related rows selected with a list (read model): rows of `table` whose `by` holds the listed row's
/// id, under the caller's `view` of `table`.
#[derive(Clone)]
pub(crate) struct Count<'a> {
    pub name: &'static str,
    pub table: &'a Table,
    pub by: &'static str,
    /// The listed row's column `by` holds (`None`: its id).
    pub on: Option<&'static str>,
    /// Columns of `table` that must hold one of the values (declared options or states, checked at load; `None`:
    /// no value, on a nullable column).
    pub where_in: &'a [(&'static str, Vec<Option<String>>)],
    /// A column of `table` and the first day it may hold, or the first instant of that day.
    pub from: Option<(&'static str, NaiveDate, DateTime<Utc>)>,
    /// A column of `table` and the days, or the instants, it may hold; no days: nothing is counted.
    pub in_span: Option<(&'static str, Option<Days>)>,
    /// Instead of `on`: the listed row's list of units, `by` one of them or below one.
    pub within: Option<&'static str>,
    pub at_least: &'a [(&'static str, i64)],
    pub meets: Option<Meets<'a>>,
    pub view: Residual,
    /// The record each row belongs to, read under the caller's view of its table.
    pub belongs_to: Option<BelongsTo<'a>>,
    /// Counted through a list (G24), read under the caller's view of the list's table.
    pub through: Option<Through<'a>>,
    /// What the column reads (G-PCA2-1).
    pub measure: Measure<'a>,
}

impl Count<'_> {
    /// Whether the caller may see none of the records it counts, or of those it counts them through or by.
    pub(crate) fn unseen(&self) -> bool {
        let never = |v: &Residual| *v == Residual::Never;
        let through = self.through.as_ref().is_some_and(|t| never(&t.view));
        let meets = self.meets.as_ref().is_some_and(|m| {
            never(&m.view) || m.person.as_ref().is_some_and(|(_, view)| never(view))
        });
        never(&self.view)
            || through
            || meets
            || match &self.measure {
                Measure::Ratio(of, over) => of.unseen() || over.unseen(),
                Measure::Fill { of, over, room, .. } => {
                    of.unseen() || over.unseen() || room.as_ref().is_some_and(|r| r.unseen())
                }
                _ => false,
            }
    }
}

/// The days `[from, to)`, with the first instant of each in the tenant's zone.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Days {
    pub from: (chrono::NaiveDate, DateTime<Utc>),
    pub to: (chrono::NaiveDate, DateTime<Utc>),
}

/// See `manifest::CountBelongsTo`.
#[derive(Clone)]
pub(crate) struct BelongsTo<'a> {
    pub table: &'a Table,
    pub on: &'static str,
    pub where_in: &'a [(&'static str, Vec<Option<String>>)],
    pub view: Residual,
}

/// The value of a count column: the rows' number, a sum over them, a ratio or a fill of two counts of the same row
/// (each rendered under its own view, as listed), or whole months since a date of the listed row to the tenant's today.
#[derive(Clone)]
pub(crate) enum Measure<'a> {
    Rows,
    SumMinutes {
        from: &'static str,
        to: &'static str,
    },
    /// The sum of a whole-number column of the counted rows (G-PCW-41).
    SumOf {
        of: &'static str,
    },
    Ratio(Box<Count<'a>>, Box<Count<'a>>),
    /// How far one count fills another, capped by a third (G-PCW-41), each rendered under its own view, as listed:
    /// 0, 1 or 2.
    Fill {
        of: Box<Count<'a>>,
        over: Box<Count<'a>>,
        room: Option<Box<Count<'a>>>,
        over_default: u32,
    },
    /// Whole days from the listed row's `from` to the earliest `to` of the counted rows.
    DaysToFirst {
        from: &'static str,
        to: &'static str,
    },
    MonthsSince {
        of: &'static str,
        today: chrono::NaiveDate,
    },
    /// The distinct values of `of` on the counted rows and of the listed row's own `with` columns (G-PCB-19).
    Distinct {
        of: &'static str,
        with: &'a [&'static str],
    },
}

/// The hop of a count through a uuid list (G24): the items of `list` on the rows of `table` whose `by` holds the
/// listed row's `on`, among the rows of the caller's `view` of `table`.
#[derive(Clone)]
pub(crate) struct Through<'a> {
    pub table: &'a Table,
    pub by: &'static str,
    pub list: &'static str,
    pub view: Residual,
}

/// The windows a count compares, among the rows of the caller's `view` of `table`, from `today` on; `person`: the table
/// of `of.person` and the caller's view of it.
#[derive(Clone)]
pub(crate) struct Meets<'a> {
    pub table: &'a Table,
    pub of: &'a crate::catalog::MeetsCol,
    pub view: Residual,
    pub person: Option<(&'a Table, Residual)>,
    pub today: chrono::NaiveDate,
}

/// The rows of `t`, as `alias`, that hold the values of `where_in` and pass the caller's `view`: the conditions after
/// the tenant's. The view has unqualified columns, which resolve to the rows' own `FROM`.
fn held_rows(
    t: &Table,
    alias: &str,
    where_in: &[(&'static str, Vec<String>)],
    view: &Residual,
    b: &mut Binder,
) -> Result<String, KernelError> {
    let mut w = format!("{alias}.{} = {}", t.tenant_column, Binder::TENANT);
    for (f, vals) in where_in {
        let col = named(t, f)?;
        let ph = b.bind(Param::TextArray(vals.clone()));
        w.push_str(&format!(" AND {alias}.{col} = ANY({ph})"));
    }
    match view {
        Residual::Never => w.push_str(" AND false"),
        Residual::Always => {}
        Residual::Conditional(r) => {
            t.access.as_ref().ok_or(KernelError::Forbidden)?;
            w.push_str(&format!(" AND ({})", render(r, b)?));
        }
    }
    Ok(w)
}

fn named(t: &Table, column: &str) -> Result<&'static str, KernelError> {
    t.column(column)
        .map(|c| c.name)
        .ok_or_else(|| KernelError::Config(format!("{}: no column {column}", t.name)))
}

/// The people of the rows of `c` (`rows`: its conditions, over `_rel`), but the listed person, `mine`, who have a window
/// that holds one of theirs. The answer for everybody is worked out once a query (a subquery that names no listed row)
/// and read by person: asked person by person, a list of 4,000 people with five windows each took 7 s, and this 0.1 s.
///
/// `_who`: the counted people, numbered. `_w`: every window, a past first day as today, so that equal windows are one.
/// `_free`: for each different window, who has it, one bit a person. `_met`: the same for those that hold a window.
/// `_all`: for each person, the bits of all their windows together, so that nobody counts twice.
fn meets_expr(
    c: &Count,
    m: &Meets,
    mut rows: String,
    mine: &str,
    b: &mut Binder,
) -> Result<String, KernelError> {
    let (t, by) = (m.table, named(c.table, c.by)?);
    if let (Some((table, view)), Some(of)) = (&m.person, &m.of.person) {
        rows.push_str(&format!(
            " AND EXISTS (SELECT 1 FROM {} AS _is WHERE _is.{} = _rel.{by} AND {})",
            table.name,
            named(table, of.by)?,
            held_rows(table, "_is", &of.where_in, view, b)?
        ));
    }
    let person = named(t, m.of.by)?;
    let [from, to] = [named(t, m.of.holds[0])?, named(t, m.of.holds[1])?];
    let [start, end] = [named(t, m.of.days[0])?, named(t, m.of.days[1])?];
    let same: Result<Vec<&str>, KernelError> = m.of.same.iter().map(|f| named(t, f)).collect();
    let same = same?;
    let windows = held_rows(t, "_v", &m.of.where_in, &m.view, b)?;
    let today = b.bind(Param::Date(m.today));
    let same_v: String = same.iter().map(|f| format!("_v.{f}, ")).collect();
    // What makes two windows one, of `a`.
    let slot = |a: &str| -> String {
        let same: String = same.iter().map(|f| format!("{a}.{f}, ")).collect();
        format!("{same}{a}._from, {a}._to, {a}._start, {a}._end")
    };
    let both: String = same
        .iter()
        .map(|f| format!("_free.{f} = _m.{f} AND "))
        .collect();
    let equal: String = same
        .iter()
        .map(|f| format!("_w.{f} = _met.{f} AND "))
        .collect();
    Ok(format!(
        "coalesce(((WITH \
         _who AS MATERIALIZED (SELECT _p._id, (row_number() OVER ())::int4 - 1 AS _n FROM \
           (SELECT DISTINCT _rel.{by} AS _id FROM {rel} AS _rel WHERE {rows}) AS _p), \
         _none AS (SELECT repeat('0', count(*)::int4)::varbit AS _bits FROM _who), \
         _w AS MATERIALIZED (SELECT DISTINCT _v.{person} AS _id, {same_v}_v.{from} AS _from, _v.{to} AS _to, \
           greatest(_v.{start}, {today}) AS _start, _v.{end} AS _end FROM {rel_w} AS _v \
           WHERE {windows} AND _v.{person} IS NOT NULL AND (_v.{end} IS NULL OR _v.{end} >= {today})), \
         _free AS (SELECT {slot_w}, bit_or(set_bit(_none._bits, _who._n, 1)) AS _bits \
           FROM _none, _who JOIN _w ON _w._id = _who._id GROUP BY {slot_w}), \
         _met AS (SELECT {slot_m}, bit_or(_free._bits) AS _bits FROM (SELECT DISTINCT {slot_w} FROM _w) AS _m \
           JOIN _free ON {both}_free._from <= _m._from AND _free._to >= _m._to \
           AND (_free._end IS NULL OR _free._end >= _m._start) \
           AND (_m._end IS NULL OR _m._end >= _free._start) GROUP BY {slot_m}), \
         _all AS (SELECT _w._id, bit_or(_met._bits) AS _bits FROM _w JOIN _met ON {equal}_w._from = _met._from \
           AND _w._to = _met._to AND _w._start = _met._start AND _w._end IS NOT DISTINCT FROM _met._end \
           GROUP BY _w._id) \
         SELECT jsonb_object_agg(_all._id, bit_count(CASE WHEN _who._n IS NULL THEN _all._bits \
           ELSE set_bit(_all._bits, _who._n, 0) END)) FROM _all LEFT JOIN _who ON _who._id = _all._id) \
         ->> {mine}::text)::int8, 0)",
        rel = c.table.name,
        rel_w = t.name,
        slot_w = slot("_w"),
        slot_m = slot("_m"),
    ))
}

/// The start of a day as a column holds it: the day itself, or the moment it starts in the agency's zone.
fn day_start(ty: SqlType, day: chrono::NaiveDate, start: chrono::DateTime<chrono::Utc>) -> Param {
    match ty {
        SqlType::Date => Param::Date(day),
        _ => Param::Time(start),
    }
}

/// `(SELECT count(*) FROM rel AS _rel WHERE _rel.tenant_id = $1 AND _rel.by = outer.id AND (view))`. The view's
/// columns are unqualified and resolve to `_rel` (they are the related table's own columns).
pub(crate) fn count_expr(c: &Count, outer: &Table, b: &mut Binder) -> Result<String, KernelError> {
    match &c.measure {
        // Both counts as listed (each under its own view), so the ratio shows nothing they do not.
        Measure::Ratio(of, over) => {
            let n = count_expr(of, outer, b)?;
            let d = count_expr(over, outer, b)?;
            return Ok(format!(
                "(SELECT CASE WHEN _r._d = 0 THEN NULL ELSE round(100.0 * _r._n / _r._d)::int8 END \
                 FROM (SELECT {n} AS _n, {d} AS _d) AS _r)"
            ));
        }
        // The counts as listed, so the level shows nothing they do not. As the matching module grades (ADR 022):
        // places are `over`, or the default when it is 0 (then uncapped); what is left is places less `of`, capped
        // by `room`; full when nothing is left, none when nothing is held and every place is left.
        Measure::Fill {
            of,
            over,
            room,
            over_default,
        } => {
            let n = count_expr(of, outer, b)?;
            let d = count_expr(over, outer, b)?;
            let r = match room {
                Some(r) => count_expr(r, outer, b)?,
                None => "NULL::int8".to_string(),
            };
            return Ok(format!(
                "(SELECT CASE WHEN _l._left = 0 THEN 2 WHEN _l._n = 0 AND _l._left = _l._p THEN 0 ELSE 1 END::int8 \
                 FROM (SELECT _f._n, _f._p, CASE WHEN _f._d = 0 OR _f._r IS NULL THEN greatest(_f._p - _f._n, 0) \
                 ELSE least(greatest(_f._p - _f._n, 0), greatest(_f._r, 0)) END AS _left \
                 FROM (SELECT _c._n, _c._d, _c._r, CASE WHEN _c._d = 0 THEN {over_default} ELSE _c._d END AS _p \
                 FROM (SELECT {n} AS _n, {d} AS _d, {r} AS _r) AS _c) AS _f) AS _l)"
            ));
        }
        Measure::MonthsSince { of, today } => {
            let col = outer
                .column(of)
                .ok_or_else(|| KernelError::Config(format!("count {}: no column {of}", c.name)))?
                .name;
            let ph = b.bind(Param::Date(*today));
            return Ok(format!(
                "(SELECT (extract(year FROM _a) * 12 + extract(month FROM _a))::int8 \
                 FROM (SELECT age({ph}::date, {o}.{col}) AS _a) AS _g)",
                o = outer.name
            ));
        }
        Measure::Rows
        | Measure::SumMinutes { .. }
        | Measure::SumOf { .. }
        | Measure::DaysToFirst { .. }
        | Measure::Distinct { .. } => {}
    }
    let access = match &c.view {
        // A distinct count still counts the listed row's own people (they are read with it), none of the rows.
        Residual::Never => return distinct_of(c, outer, None),
        Residual::Always => String::new(),
        Residual::Conditional(r) => {
            c.table.access.as_ref().ok_or(KernelError::Forbidden)?;
            format!(" AND ({})", render(r, b)?)
        }
    };
    let by = c
        .table
        .column(c.by)
        .ok_or_else(|| KernelError::Config(format!("count {}: no column {}", c.name, c.by)))?
        .name;
    let on = match c.on {
        None => outer.id_column,
        Some(f) => {
            outer
                .column(f)
                .ok_or_else(|| KernelError::Config(format!("count {}: no column {f}", c.name)))?
                .name
        }
    };
    let mut narrow = String::new();
    for (f, vals) in c.where_in {
        let column = c
            .table
            .column(f)
            .ok_or_else(|| KernelError::Config(format!("count {}: no column {f}", c.name)))?;
        let col = column.name;
        let ph = b.bind(Param::TextArray(vals.iter().flatten().cloned().collect()));
        if column.ty == SqlType::Jsonb {
            // A field of several: the rows that hold one of them (never `null`, refused at load).
            narrow.push_str(&format!(" AND jsonb_exists_any(_rel.{col}, {ph})"));
            continue;
        }
        if vals.contains(&None) {
            // `null`: the rows where the column holds no value, too (a nullable field, checked at load).
            narrow.push_str(&format!(
                " AND (_rel.{col} = ANY({ph}) OR _rel.{col} IS NULL)"
            ));
            continue;
        }
        narrow.push_str(&format!(" AND _rel.{col} = ANY({ph})"));
    }
    if let Some((f, day, start)) = c.from {
        let col = c
            .table
            .column(f)
            .ok_or_else(|| KernelError::Config(format!("count {}: no column {f}", c.name)))?;
        let ph = b.bind(day_start(col.ty, day, start));
        narrow.push_str(&format!(" AND _rel.{} >= {ph}", col.name));
    }
    if let Some((f, days)) = c.in_span {
        let col = c
            .table
            .column(f)
            .ok_or_else(|| KernelError::Config(format!("count {}: no column {f}", c.name)))?;
        match days {
            None => narrow.push_str(" AND false"),
            Some(d) => {
                let mut at = |(day, start)| b.bind(day_start(col.ty, day, start));
                let (from, to) = (at(d.from), at(d.to));
                let x = col.name;
                narrow.push_str(&format!(" AND _rel.{x} >= {from} AND _rel.{x} < {to}"));
            }
        }
    }
    for (f, n) in c.at_least {
        let col = c
            .table
            .column(f)
            .ok_or_else(|| KernelError::Config(format!("count {}: no column {f}", c.name)))?;
        narrow.push_str(&format!(
            " AND _rel.{} >= {}",
            col.name,
            b.bind(Param::Int8(*n))
        ));
    }
    if let Some(m) = &c.meets {
        let rows = format!(
            "_rel.{} = {}{narrow}{access}",
            c.table.tenant_column,
            Binder::TENANT
        );
        return meets_expr(c, m, rows, &format!("{}.{on}", outer.name), b);
    }
    let held = match c.within {
        None => format!("_rel.{by} = {}.{on}", outer.name),
        Some(f) => {
            let list = outer
                .column(f)
                .ok_or_else(|| KernelError::Config(format!("count {}: no column {f}", c.name)))?
                .name;
            format!(
                "_rel.{by} IN (SELECT _in.descendant FROM org_closure AS _in, \
                 jsonb_array_elements_text({o}.{list}) AS _unit \
                 WHERE _in.tenant_id = {t1} AND _in.ancestor = _unit::uuid)",
                o = outer.name,
                t1 = Binder::TENANT,
            )
        }
    };
    if let Some(w) = &c.belongs_to {
        // The view's columns are unqualified and resolve to `_in`, the innermost table.
        let mut holds = String::new();
        for (f, vals) in w.where_in {
            let col = (w.table.column(f))
                .ok_or_else(|| KernelError::Config(format!("count {}: no column {f}", c.name)))?
                .name;
            let ph = b.bind(Param::TextArray(vals.iter().flatten().cloned().collect()));
            let none = if vals.contains(&None) {
                format!(" OR _in.{col} IS NULL")
            } else {
                String::new()
            };
            holds.push_str(&format!(" AND (_in.{col} = ANY({ph}){none})"));
        }
        match &w.view {
            Residual::Never => holds.push_str(" AND false"),
            Residual::Always => {}
            Residual::Conditional(r) => {
                w.table.access.as_ref().ok_or(KernelError::Forbidden)?;
                holds.push_str(&format!(" AND ({})", render(r, b)?));
            }
        }
        let on = (c.table.column(w.on))
            .ok_or_else(|| KernelError::Config(format!("count {}: no column {}", c.name, w.on)))?
            .name;
        narrow.push_str(&format!(
            " AND EXISTS (SELECT 1 FROM {of} AS _in WHERE _in.{tc} = {t1} AND _in.{id} = _rel.{on}{holds})",
            of = w.table.name,
            tc = w.table.tenant_column,
            t1 = Binder::TENANT,
            id = w.table.id_column,
        ));
    }
    if let Some(th) = &c.through {
        // `_rel.by` among the items of the list on the caller's visible `_th` rows that hold the listed row's `on`,
        // each distinct `by` once. The list's view columns are unqualified and resolve to `_th` (its own columns).
        let th_access = match &th.view {
            // No early answer: what is bound above must be used, or Postgres refuses the statement.
            Residual::Never => " AND false".to_string(),
            Residual::Always => String::new(),
            Residual::Conditional(r) => {
                th.table.access.as_ref().ok_or(KernelError::Forbidden)?;
                format!(" AND ({})", render(r, b)?)
            }
        };
        let cfg = |what: &str| {
            KernelError::Config(format!("count {}: through: no column {what}", c.name))
        };
        let th_by = th.table.column(th.by).ok_or_else(|| cfg(th.by))?.name;
        let list = th.table.column(th.list).ok_or_else(|| cfg(th.list))?.name;
        return Ok(format!(
            "(SELECT count(DISTINCT _rel.{by}) FROM {rel} AS _rel WHERE _rel.{tc} = {t1} AND _rel.{by} IN \
             (SELECT _item::uuid FROM {via} AS _th, jsonb_array_elements_text(_th.{list}) AS _item WHERE _th.{thtc} = {t1} \
             AND _th.{th_by} = {o}.{on}{th_access}){narrow}{access})",
            rel = c.table.name,
            tc = c.table.tenant_column,
            t1 = Binder::TENANT,
            via = th.table.name,
            thtc = th.table.tenant_column,
            o = outer.name,
        ));
    }
    if let Measure::Distinct { of, .. } = c.measure {
        let of = c
            .table
            .column(of)
            .ok_or_else(|| KernelError::Config(format!("count {}: no column {of}", c.name)))?
            .name;
        let rows = format!(
            "SELECT _rel.{of} FROM {rel} AS _rel WHERE _rel.{tc} = {t1} AND _rel.{by} = {o}.{on}{narrow}{access}",
            rel = c.table.name,
            tc = c.table.tenant_column,
            t1 = Binder::TENANT,
            o = outer.name,
        );
        return distinct_of(c, outer, Some(rows));
    }
    let value = match c.measure {
        Measure::SumMinutes { from, to } => {
            let col = |n: &str| {
                c.table
                    .column(n)
                    .map(|x| x.name)
                    .ok_or_else(|| KernelError::Config(format!("count {}: no column {n}", c.name)))
            };
            format!(
                "coalesce(sum(floor(extract(epoch FROM (_rel.{} - _rel.{})) / 60)), 0)::int8",
                col(to)?,
                col(from)?
            )
        }
        Measure::SumOf { of } => {
            let col = c
                .table
                .column(of)
                .ok_or_else(|| KernelError::Config(format!("count {}: no column {of}", c.name)))?
                .name;
            format!("coalesce(sum(_rel.{col}), 0)::int8")
        }
        Measure::DaysToFirst { from, to } => {
            let col = |t: &Table, n: &str| {
                t.column(n)
                    .map(|x| x.name)
                    .ok_or_else(|| KernelError::Config(format!("count {}: no column {n}", c.name)))
            };
            let first = format!("min(_rel.{})", col(c.table, to)?);
            let from = format!("{}.{}", outer.name, col(outer, from)?);
            // `greatest` leaves a null out: without either date it would read 0.
            format!(
                "CASE WHEN {first} IS NOT NULL AND {from} IS NOT NULL THEN greatest({first} - {from}, 0) END::int8"
            )
        }
        _ => "count(*)".to_string(),
    };
    Ok(format!(
        "(SELECT {value} FROM {rel} AS _rel WHERE _rel.{tc} = {t1} AND {held}{narrow}{access})",
        rel = c.table.name,
        tc = c.table.tenant_column,
        t1 = Binder::TENANT,
    ))
}

/// A distinct count (G-PCB-19): `(SELECT count(DISTINCT _p) FROM (<rows> UNION ALL SELECT outer.w1 UNION ALL ...)
/// AS _u(_p))`, nulls left out by `count`. `rows` is the counted rows' select (`None`: the reader sees none of them);
/// 0 for any other measure without rows, as a plain count.
fn distinct_of(c: &Count, outer: &Table, rows: Option<String>) -> Result<String, KernelError> {
    let with = match c.measure {
        Measure::Distinct { with, .. } => with,
        // Of rows nobody shows the reader there is no first: no wait, and not one of 0 days.
        Measure::DaysToFirst { .. } => return Ok("NULL::int8".into()),
        _ => return Ok("0::int8".into()),
    };
    let mut parts: Vec<String> = rows.into_iter().collect();
    for w in with {
        let col = outer
            .column(w)
            .ok_or_else(|| KernelError::Config(format!("count {}: no column {w}", c.name)))?
            .name;
        parts.push(format!("SELECT {}.{col}", outer.name));
    }
    if parts.is_empty() {
        return Ok("0::int8".into());
    }
    Ok(format!(
        "(SELECT count(DISTINCT _p) FROM ({}) AS _u(_p))",
        parts.join(" UNION ALL ")
    ))
}

/// A lookup selected with a list (read model, G73): the display of the first row of `table` (in id order) whose `by`
/// holds the listed row's `on` (its id by default), among the rows of the caller's `view` of `table`.
#[derive(Clone)]
pub(crate) struct Lookup<'a> {
    pub name: &'static str,
    pub table: &'a Table,
    pub by: &'static str,
    pub on: Option<&'static str>,
    /// The target's field shown instead of its display (G130); an instant as RFC 3339 text in UTC.
    pub field: Option<&'static str>,
    /// The value's type (`LookupCol::ty`): the field's own, or text for the display and an instant.
    pub ty: SqlType,
    pub view: Residual,
    /// Shown whatever the view on the listed rows that name the reader (`shown_to`).
    pub named: Vec<Named>,
    /// Only with the consent of the person the row is about (`shared_by`), on top of `named`.
    pub shared: Option<&'a crate::catalog::SharedCol>,
    /// List labels (G-PCA-6): `by` is a ref list of the listed row, read by `list_labels_expr`.
    pub list: bool,
    /// An internal `field` (G-PCW-8): where the reader reads it on the looked-up row as staff (`view_internal`, or
    /// `view_contact` for a contact field), which it shows under; `None` for a field that is not internal, or a display.
    pub internal: Option<Residual>,
}

/// The listed rows whose `column` holds one of `ids`, at or before the instant of `from` and after that of `until` (a
/// null time is after every instant).
#[derive(Clone)]
pub(crate) struct Named {
    pub column: &'static str,
    pub ids: Vec<Uuid>,
    pub from: Option<(&'static str, DateTime<Utc>)>,
    pub until: Option<(&'static str, DateTime<Utc>)>,
    pub over: Option<OverCols>,
}

impl Count<'_> {
    /// Does the caller read any record it is made of?
    pub(crate) fn read(&self) -> bool {
        let through = self.through.as_ref();
        let made_of = match &self.measure {
            Measure::Ratio(of, over) => of.read() && over.read(),
            _ => true,
        };
        let met = self.meets.as_ref().is_none_or(|m| {
            let people = m.person.as_ref();
            m.view != Residual::Never && people.is_none_or(|(_, view)| *view != Residual::Never)
        });
        if !met {
            return false;
        }
        if self
            .belongs_to
            .as_ref()
            .is_some_and(|w| w.view == Residual::Never)
        {
            return false;
        }
        through.is_none_or(|t| t.view != Residual::Never) && made_of && self.view != Residual::Never
    }
}

impl Lookup<'_> {
    /// Is it shown to the caller on any row: by their view of its table, or because rows may name them?
    pub(crate) fn read(&self) -> bool {
        self.view != Residual::Never || !self.named.is_empty()
    }
}

impl Named {
    fn sql(&self, t: &Table, b: &mut Binder) -> Result<String, KernelError> {
        let col = |c: &str| match t.column(c) {
            Some(x) => Ok(format!("{}.{}", t.name, x.name)),
            None => Err(KernelError::Config(format!("shown_to: {}.{c}", t.name))),
        };
        let ids = b.bind(Param::UuidArray(self.ids.clone()));
        let mut all = vec![format!("{} = ANY({ids})", col(self.column)?)];
        if let Some((c, at)) = &self.from {
            all.push(format!("{} <= {}", col(c)?, b.bind(Param::Time(*at))));
        }
        if let Some((c, at)) = &self.until {
            let (c, at) = (col(c)?, b.bind(Param::Time(*at)));
            all.push(format!("({c} IS NULL OR {c} > {at})"));
            if let Some(o) = &self.over {
                let (day, zone) = (col(o.last_day)?, col(o.zone)?);
                all.push(format!(
                    "({day} IS NULL OR (({day} + 1)::timestamp AT TIME ZONE {zone}) > {at})"
                ));
                let state = b.bind(Param::Text(o.state.clone()));
                all.push(format!("{} <> {state}", col(o.status)?));
            }
        }
        Ok(format!("({})", all.join(" AND ")))
    }
}

/// `(SELECT <display> FROM rel AS _lk WHERE _lk.tenant_id = $1 AND _lk.by = outer.on AND (view) ORDER BY _lk.id
/// LIMIT 1)`: null when the reader sees no such row. The view's columns are unqualified and resolve to `_lk`.
pub(crate) fn lookup_expr(
    c: &Lookup,
    outer: &Table,
    masks: &[LabelMask],
    b: &mut Binder,
) -> Result<String, KernelError> {
    if c.list {
        return list_labels_expr(c, outer, masks, b);
    }
    let cfg = |what: &str| KernelError::Config(format!("lookup {}: {what}", c.name));
    let access = match &(c.view) {
        Residual::Never if c.named.is_empty() => return Ok(format!("NULL::{}", c.ty.sql())),
        Residual::Always => String::new(),
        view => {
            let mut any = vec![];
            if let Residual::Conditional(r) = view {
                c.table.access.as_ref().ok_or(KernelError::Forbidden)?;
                any.push(format!("({})", render(r, b)?));
            }
            for n in &c.named {
                any.push(n.sql(outer, b)?);
            }
            format!(" AND ({})", any.join(" OR "))
        }
    };
    let consent = match c.shared {
        None => String::new(),
        Some(sh) => {
            let share = c.table.column(sh.by).ok_or_else(|| cfg(sh.by))?.name;
            let state = outer.column(sh.state).ok_or_else(|| cfg(sh.state))?.name;
            let live = b.bind(Param::TextArray(sh.states.clone()));
            let mut sql = format!(" AND _lk.{share} AND {}.{state} = ANY({live})", outer.name);
            for (f, values) in &sh.where_in {
                let col = c.table.column(f).ok_or_else(|| cfg(f))?.name;
                let values = b.bind(Param::TextArray(values.clone()));
                sql.push_str(&format!(" AND _lk.{col} = ANY({values})"));
            }
            sql
        }
    };
    let by = c.table.column(c.by).ok_or_else(|| cfg(c.by))?.name;
    let on = match c.on {
        None => outer.id_column,
        Some(f) => outer.column(f).ok_or_else(|| cfg(f))?.name,
    };
    let display = shown_sql(c, b)?;
    Ok(format!(
        "(SELECT {display} FROM {rel} AS _lk WHERE _lk.{tc} = {t1} AND _lk.{by} = {o}.{on}{access}{consent} \
         ORDER BY _lk.{id} LIMIT 1)",
        rel = c.table.name,
        tc = c.table.tenant_column,
        t1 = Binder::TENANT,
        o = outer.name,
        id = c.table.id_column,
    ))
}

/// What a lookup shows of a row `_lk` of its table: its display, or the field it names. Read, searched and offered as a
/// value through here alone, so nothing is found by what is not shown.
fn shown_sql(c: &Lookup, b: &mut Binder) -> Result<String, KernelError> {
    let cfg = |what: &str| KernelError::Config(format!("lookup {}: {what}", c.name));
    let display = match c.field {
        None => display_sql(c.table, "_lk", b)?,
        Some(f) => {
            let col = c.table.column(f).ok_or_else(|| cfg(f))?;
            match col.ty {
                crate::catalog::SqlType::Timestamptz => format!(
                    "to_char(_lk.{n} AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')",
                    n = col.name
                ),
                // G-PCC-PW1: a field read as its own type (a number sorts as one); text as text.
                _ if c.ty == SqlType::Text => format!("_lk.{}::text", col.name),
                _ => format!("_lk.{}", col.name),
            }
        }
    };
    // G-PCW-8: an internal field shows on the rows where staff read it on the record itself (`view_internal`, or
    // `view_contact` for a contact field: `InternalViews::as_staff`); never the person's own view or a guardian's.
    Ok(match &c.internal {
        None | Some(Residual::Always) => display,
        Some(Residual::Never) => format!("NULL::{}", c.ty.sql()),
        Some(Residual::Conditional(r)) => {
            format!("CASE WHEN ({}) THEN {display} END", render(r, b)?)
        }
    })
}

/// [`folded::like`](crate::folded::like) of `<lookup_expr>`, asked of the looked-up table once and not once a row: the
/// ids whose first row (in id order, among those the reader may see) shows a match, then the listed rows that point at
/// one. A row that names the reader is held to every row of the table instead, as its value is. `None` for a value its
/// person shares, which depends on the listed row.
pub(crate) fn lookup_like(
    c: &Lookup,
    outer: &Table,
    pattern: &str,
    b: &mut Binder,
) -> Result<Option<String>, KernelError> {
    if c.shared.is_some() || c.list {
        return Ok(None);
    }
    let cfg = |what: &str| KernelError::Config(format!("lookup {}: {what}", c.name));
    let by = c.table.column(c.by).ok_or_else(|| cfg(c.by))?.name;
    let on = match c.on {
        None => outer.id_column,
        Some(f) => outer.column(f).ok_or_else(|| cfg(f))?.name,
    };
    let among = |access: String, b: &mut Binder| -> Result<String, KernelError> {
        Ok(format!(
            "{o}.{on} IN (SELECT _by FROM (SELECT DISTINCT ON (_lk.{by}) _lk.{by} AS _by, {display} AS _shown \
             FROM {rel} AS _lk WHERE _lk.{tc} = {t1}{access} ORDER BY _lk.{by}, _lk.{id}) AS _first \
             WHERE {shown})",
            o = outer.name,
            display = shown_sql(c, b)?,
            rel = c.table.name,
            tc = c.table.tenant_column,
            t1 = Binder::TENANT,
            id = c.table.id_column,
            shown = crate::folded::like("_shown", &b.bind(Param::Text(pattern.to_string()))),
        ))
    };
    let seen = match &c.view {
        Residual::Always => return Ok(Some(format!("({})", among(String::new(), b)?))),
        Residual::Never => "false".to_string(),
        Residual::Conditional(r) => {
            c.table.access.as_ref().ok_or(KernelError::Forbidden)?;
            let access = format!(" AND ({})", render(r, b)?);
            among(access, b)?
        }
    };
    if c.named.is_empty() {
        return Ok(Some(format!("({seen})")));
    }
    let named: Result<Vec<_>, _> = c.named.iter().map(|n| n.sql(outer, b)).collect();
    let any = among(String::new(), b)?;
    Ok(Some(format!(
        "(CASE WHEN {} THEN {any} ELSE {seen} END)",
        named?.join(" OR ")
    )))
}

/// `[{id, label}, ...]` for the ids of the listed row's ref list `by`, in its order, each label the display of that row
/// of `table` among the rows the reader sees: null for one the reader may not see, its id still listed. Null when the
/// list is. Every write parses the ids (G79); one not in the hyphenated form is never cast, so it reads a null label
/// rather than failing the read. The names of an internal list show where the reader may see the list, and without a
/// mask nowhere.
fn list_labels_expr(
    c: &Lookup,
    outer: &Table,
    masks: &[LabelMask],
    b: &mut Binder,
) -> Result<String, KernelError> {
    let of = outer
        .column(c.by)
        .filter(|x| x.ty == crate::catalog::SqlType::Jsonb)
        .ok_or_else(|| KernelError::Config(format!("list_labels {}: {}", c.name, c.by)))?
        .name;
    let access = match &(c.view) {
        // The reader sees no row of the target (view Never): every label is null.
        Residual::Never => None,
        Residual::Always => Some(String::new()),
        Residual::Conditional(r) => {
            c.table.access.as_ref().ok_or(KernelError::Forbidden)?;
            Some(format!(" AND ({})", render(r, b)?))
        }
    };
    let label = match access {
        None => "NULL::text".to_string(),
        Some(access) => {
            let hex = |n: usize| format!("[0-9a-fA-F]{{{n}}}");
            let form = format!("^{}-{}-{}-{}-{}$", hex(8), hex(4), hex(4), hex(4), hex(12));
            format!(
                "(SELECT {display} FROM {rel} AS _lk WHERE _lk.{tc} = {t1} AND _lk.{id} = \
                 (CASE WHEN _it._ref ~ {form} THEN _it._ref::uuid END){access})",
                display = display_sql(c.table, "_lk", b)?,
                rel = c.table.name,
                tc = c.table.tenant_column,
                t1 = Binder::TENANT,
                id = c.table.id_column,
                form = b.bind(Param::Text(form)),
            )
        }
    };
    let seen = match masks.iter().any(|m| m.internal && m.column == of) {
        true => label_expr(outer, of, masks, b)?,
        false if outer.internal.contains(&of) => "NULL".to_string(),
        false => format!("{}.{of}", outer.name),
    };
    Ok(format!(
        "(CASE WHEN {seen} IS NULL THEN NULL ELSE (SELECT COALESCE(jsonb_agg(jsonb_build_object('id', _it._ref, \
         'label', {label}) ORDER BY _it._ord), '[]'::jsonb) FROM jsonb_array_elements_text({o}.{of}) WITH ORDINALITY \
         AS _it(_ref, _ord)) END)",
        o = outer.name,
    ))
}

/// A table's display template as SQL text over the row `alias` (as `refs::display_of` renders it: a null field is
/// empty, runs of whitespace are one space, trimmed; empty is null). Literal parts are bound, never inlined.
fn display_sql(t: &Table, alias: &str, b: &mut Binder) -> Result<String, KernelError> {
    let tpl = t
        .display
        .as_deref()
        .ok_or_else(|| KernelError::Config(format!("{} declares no display", t.name)))?;
    let mut parts = vec![];
    let mut rest = tpl;
    while let Some(i) = rest.find('{') {
        let after = &rest[i + 1..];
        let Some(j) = after.find('}') else { break };
        if i > 0 {
            parts.push(format!(
                "{}::text",
                b.bind(Param::Text(rest[..i].to_string()))
            ));
        }
        let col = t
            .column(&after[..j])
            .ok_or_else(|| {
                KernelError::Config(format!("{}: display field {}", t.name, &after[..j]))
            })?
            .name;
        parts.push(format!("coalesce({alias}.{col}::text, '')"));
        rest = &after[j + 1..];
    }
    if !rest.is_empty() {
        parts.push(format!("{}::text", b.bind(Param::Text(rest.to_string()))));
    }
    Ok(format!(
        "NULLIF(btrim(regexp_replace(concat({}), '\\s+', ' ', 'g')), '')",
        parts.join(", ")
    ))
}

/// The words of a list search, refused past the most terms one filter may hold (`records.filter_max_terms`): each
/// word is one condition over the search fields.
pub(crate) fn search_words(text: &str, max_terms: u32) -> Result<(), KernelError> {
    if text.split_whitespace().count() > max_terms as usize {
        return Err(KernelError::Invalid(
            Reason::new("filter.too_many_terms").with("max", max_terms),
        ));
    }
    Ok(())
}

/// The searches a text holds, one a line; an empty line is none.
pub(crate) fn search_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().filter(|l| !l.trim().is_empty())
}

/// The pattern of [`folded::like`](crate::folded::like) for the values that hold `text`, each character matched literally.
pub(crate) fn like_pattern(text: &str) -> String {
    crate::folded::pattern(text.trim(), false)
}

/// ... and for the values that begin with `text`.
pub(crate) fn prefix_pattern(text: &str) -> String {
    crate::folded::pattern(text.trim(), true)
}

/// `SELECT <id> FROM <t> WHERE tenant = $1 AND (access)`: the ids of `t` the caller can see (reference filters).
pub(crate) fn visible_ids(
    t: &Table,
    b: &mut Binder,
    access: &Residual,
) -> Result<String, KernelError> {
    let w = where_clause(t, b, vec![], access)?;
    Ok(format!("SELECT {} FROM {} {w}", t.id_column, t.name))
}

/// [`visible_ids`] of the rows where `cond` holds too.
pub(crate) fn visible_ids_where(
    t: &Table,
    b: &mut Binder,
    access: &Residual,
    cond: String,
) -> Result<String, KernelError> {
    let w = where_clause(t, b, vec![cond], access)?;
    Ok(format!("SELECT {} FROM {} {w}", t.id_column, t.name))
}

/// Filter and search conditions of a list (shared by the page query and its count).
fn list_conditions(
    t: &Table,
    b: &mut Binder,
    q: &ListQuery,
    counts: &[Count],
    masks: &[LabelMask],
    filter: Option<&Compiled>,
) -> Result<Vec<String>, KernelError> {
    let mut extra = vec![];
    if let Some((fields, text)) = &q.search
        && !text.trim().is_empty()
    {
        let mut cols = vec![];
        for f in fields {
            let col = readable_field(t, f)?;
            if t.column(col).map(|c| c.ty) != Some(crate::catalog::SqlType::Text) {
                return Err(KernelError::Invalid(
                    Reason::new("list.no_search").with("entity", t.name),
                ));
            }
            cols.push(cond_col(t, col, masks, b)?);
        }
        if cols.is_empty() {
            return Err(KernelError::Invalid(
                Reason::new("list.no_search").with("entity", t.name),
            ));
        }
        // G-PCW-22: each word of the search matches one of the search fields, in any order ("Chloé Laurent" finds
        // first name Chloé, last name Laurent); the caller bounds the words (`search_words`).
        // Each line is a search of its own, and a row that matches one of them is found (RULE-LST-004).
        let mut any = vec![];
        for text in search_lines(text) {
            let mut all = vec![];
            for word in text.split_whitespace() {
                let ph = b.bind(Param::Text(like_pattern(word)));
                let ors: Vec<String> = cols.iter().map(|c| crate::folded::like(c, &ph)).collect();
                all.push(format!("({})", ors.join(" OR ")));
            }
            any.push(format!("({})", all.join(" AND ")));
        }
        // one condition: `where_clause` puts each in its own brackets, beside the tenant and the reader's view
        extra.push(any.join(" OR "));
    }
    for f in &q.filters {
        if f.value == Value::Null {
            return Err(KernelError::Invalid(Reason::new("filter.null_value")));
        }
        let op = match f.op {
            Op::Eq => "=",
            Op::Lt => "<",
            Op::Le => "<=",
            Op::Gt => ">",
            Op::Ge => ">=",
            Op::Has => "@>",
        };
        if let Some(c) = counts.iter().find(|c| c.name == f.field) {
            let (Value::Int(n), true) = (&f.value, f.op != Op::Has) else {
                return Err(KernelError::Invalid(
                    Reason::new("field.wrong_type").with("field", c.name),
                ));
            };
            let e = count_expr(c, t, b)?;
            let ph = b.bind(Param::Int8(*n));
            extra.push(format!("{e} {op} {ph}"));
            continue;
        }
        let col = readable_field(t, &f.field)?;
        let param = match (f.op, &f.value) {
            // On any other column than a list, `param_for` refuses the JSON value.
            (Op::Has, Value::Uuid(u)) => param_for(t, col, &Value::Json(serde_json::json!([u])))?,
            (Op::Has, Value::Text(x)) => param_for(t, col, &Value::Json(serde_json::json!([x])))?,
            (Op::Has, _) => {
                return Err(KernelError::Invalid(
                    Reason::new("field.wrong_type").with("field", col),
                ));
            }
            _ => param_for(t, col, &f.value)?,
        };
        let ph = b.bind(param);
        extra.push(format!("{} {op} {ph}", cond_col(t, col, masks, b)?));
    }
    if let Some(f) = filter {
        extra.push(f.render(b)?);
    }
    Ok(extra)
}

pub(crate) fn select_list(
    t: &Table,
    tenant: TenantId,
    q: &ListQuery,
    access: &Residual,
    limits: ListLimits,
) -> Result<Built, KernelError> {
    select_list_with(t, tenant, q, None, access, limits, &[], &[], &[])
}

/// `select_list` of the rows live at `now`: `col` null, or after `now` (k-access-end: a membership that has not
/// ended). The condition sits inside the page, so a live row is never crowded out of it by ended ones.
pub(crate) fn select_live(
    t: &Table,
    tenant: TenantId,
    q: &ListQuery,
    access: &Residual,
    limits: ListLimits,
    live: (&str, chrono::DateTime<chrono::Utc>),
) -> Result<Built, KernelError> {
    page(
        t,
        tenant,
        q,
        None,
        access,
        limits,
        &[],
        &[],
        &[],
        Some(live),
    )
}

/// A person's records of `t` by kind (`access.person_status`, k-access-end): each kind they hold a record of, and how
/// many of those hold no closed status. Read as the kernel, inside the tenant.
pub(crate) fn person_status_counts(
    t: &Table,
    tenant: TenantId,
    actor: Uuid,
) -> Result<Built, KernelError> {
    let Some(ps) = &t.person_status else {
        return Err(KernelError::Config(format!("{}: no person_status", t.name)));
    };
    let (by, field, kind) = (ps.by, ps.field, ps.kind);
    let mut b = Binder::new(tenant);
    let who = b.bind(Param::Uuid(actor));
    let shut = b.bind(Param::TextArray(ps.closed.clone()));
    let w = where_clause(t, &mut b, vec![format!("{by} = {who}")], &Residual::Always)?;
    Ok(b.finish(format!(
        "SELECT {kind}, count(*) FILTER (WHERE {field} IS NULL OR NOT ({field} = ANY({shut}))) FROM {} {w} \
         GROUP BY {kind}",
        t.name
    )))
}

/// The rights a person's live records of `t` give (`access.person_rights`, k-tutor-creates-pupil): per kind they hold
/// a record of with no closed status, whether any of those sets each right's field, in the order of
/// `person_status.rights`. Read as the kernel, inside the tenant.
pub(crate) fn person_rights_held(
    t: &Table,
    tenant: TenantId,
    actor: Uuid,
) -> Result<Built, KernelError> {
    let Some(ps) = t.person_status.as_ref().filter(|ps| !ps.rights.is_empty()) else {
        return Err(KernelError::Config(format!("{}: no person_rights", t.name)));
    };
    let (by, field, kind) = (ps.by, ps.field, ps.kind);
    let mut b = Binder::new(tenant);
    let who = b.bind(Param::Uuid(actor));
    let shut = b.bind(Param::TextArray(ps.closed.clone()));
    let live = format!("({field} IS NULL OR NOT ({field} = ANY({shut})))");
    let w = where_clause(
        t,
        &mut b,
        vec![format!("{by} = {who}"), live],
        &Residual::Always,
    )?;
    let held: Vec<String> = ps
        .rights
        .iter()
        .map(|r| format!("coalesce(bool_or({}), false)", r.field))
        .collect();
    Ok(b.finish(format!(
        "SELECT {kind}, {} FROM {} {w} GROUP BY {kind}",
        held.join(", "),
        t.name
    )))
}

/// Links a record the kernel just created to the person it minted (`Write::Person`): its `by` column.
pub(crate) fn set_person(t: &Table, tenant: TenantId, id: Uuid, by: &str, person: Uuid) -> Built {
    let mut b = Binder::new(tenant);
    let (who, row) = (b.bind(Param::Uuid(person)), b.bind(Param::Uuid(id)));
    b.finish(format!(
        "UPDATE {} SET {by} = {who}, version = version + 1, updated_at = now() WHERE {} = {} AND {} = {row}",
        t.name,
        t.tenant_column,
        Binder::TENANT,
        t.id_column
    ))
}

/// The ids of the rows of `kind` whose `values` columns hold the same text, trimmed and without case
/// (`access.same_person`), among the rows `sight` lets the caller read (a record read's: `view`, or its summary), and
/// with `here` those of one unit alone, less the row it names: (the unit's column, the unit, the row).
pub(crate) fn same_person(
    t: &Table,
    tenant: TenantId,
    (kind_col, kind): (&str, &str),
    values: &[(&str, String)],
    here: Option<(&str, Uuid, Uuid)>,
    sight: &Residual,
) -> Result<Built, KernelError> {
    let mut b = Binder::new(tenant);
    let k = b.bind(Param::Text(kind.to_string()));
    let mut conds = vec![format!("{kind_col} = {k}")];
    if let Some((at, unit, but)) = here {
        let (unit, but) = (b.bind(Param::Uuid(unit)), b.bind(Param::Uuid(but)));
        conds.push(format!("{at} = {unit}"));
        conds.push(format!("{} <> {but}", t.id_column));
    }
    // The columns are the blueprint's (`same_person`, checked at load), never a caller's.
    for (c, v) in values {
        let v = b.bind(Param::Text(v.clone()));
        conds.push(format!("lower(btrim({c}::text)) = lower({v}::text)"));
    }
    let w = where_clause(t, &mut b, conds, sight)?;
    Ok(b.finish(format!(
        "SELECT {} FROM {} {w} LIMIT 1",
        t.id_column, t.name
    )))
}

/// The ids of the person's other rows of one kind (`access.person_status`): `by` is `person`, `kind` is `kind`, the id
/// is not `except`.
pub(crate) fn person_kind_others(
    t: &Table,
    tenant: TenantId,
    person: Uuid,
    kind: &str,
    except: Uuid,
) -> Result<Built, KernelError> {
    let Some(ps) = &t.person_status else {
        return Err(KernelError::Config(format!("{}: no person_status", t.name)));
    };
    let mut b = Binder::new(tenant);
    let who = b.bind(Param::Uuid(person));
    let k = b.bind(Param::Text(kind.to_string()));
    let not = b.bind(Param::Uuid(except));
    let w = where_clause(
        t,
        &mut b,
        vec![
            format!("{} = {who}", ps.by),
            format!("{} = {k}", ps.kind),
            format!("{} <> {not}", t.id_column),
        ],
        &Residual::Always,
    )?;
    Ok(b.finish(format!("SELECT {} FROM {} {w}", t.id_column, t.name)))
}

/// A list page with a typed filter inside the access residual (browse uses `select_list_with`).
#[cfg(test)]
pub(crate) fn select_filtered(
    t: &Table,
    tenant: TenantId,
    q: &ListQuery,
    filter: Option<&Compiled>,
    access: &Residual,
    limits: ListLimits,
) -> Result<Built, KernelError> {
    select_list_with(t, tenant, q, filter, access, limits, &[], &[], &[])
}

/// `select_filtered` plus the given counts, then lookups, as extra output columns, after the table's own (in their
/// order); a count or a lookup may be sorted by. Labels are masked for the reader; sorting on a label sorts the masked output column
/// (an output name wins over an input column in `ORDER BY`), so the order leaks nothing.
#[allow(clippy::too_many_arguments)]
pub(crate) fn select_list_with(
    t: &Table,
    tenant: TenantId,
    q: &ListQuery,
    filter: Option<&Compiled>,
    access: &Residual,
    limits: ListLimits,
    counts: &[Count],
    masks: &[LabelMask],
    lookups: &[Lookup],
) -> Result<Built, KernelError> {
    page(
        t, tenant, q, filter, access, limits, counts, masks, lookups, None,
    )
}

#[allow(clippy::too_many_arguments)]
fn page(
    t: &Table,
    tenant: TenantId,
    q: &ListQuery,
    filter: Option<&Compiled>,
    access: &Residual,
    limits: ListLimits,
    counts: &[Count],
    masks: &[LabelMask],
    lookups: &[Lookup],
    live: Option<(&str, chrono::DateTime<chrono::Utc>)>,
) -> Result<Built, KernelError> {
    let mut b = Binder::new(tenant);
    let mut cols = projection(t, masks, &mut b)?;
    // G41: outside the summary, a count or lookup shows on the rows the reader reads in full only.
    let full = full_rows(masks);
    let row = |name: &str| full.filter(|_| !t.summary.contains(&name));
    for c in counts {
        let e = count_expr(c, t, &mut b)?;
        cols.push_str(&format!(
            ", {} AS {}",
            row_only(t, e, row(c.name), &mut b)?,
            c.name
        ));
    }
    // Lookups after the counts (in `lookups` order); sorting on one sorts its output column, read under the
    // reader's view, so the order leaks nothing.
    for c in lookups {
        let e = lookup_expr(c, t, masks, &mut b)?;
        cols.push_str(&format!(
            ", {} AS {}",
            row_only(t, e, row(c.name), &mut b)?,
            c.name
        ));
    }
    let mut extra = list_conditions(t, &mut b, q, counts, masks, filter)?;
    if let Some((c, now)) = live {
        let col = readable_field(t, c)?;
        let ph = b.bind(Param::Time(now));
        extra.push(format!("({col} IS NULL OR {col} > {ph})"));
    }
    let w = where_clause(t, &mut b, extra, access)?;
    let order = match &q.order_by {
        Some((f, d)) => format!(
            "{} {}",
            match counts.iter().find(|c| c.name == f) {
                Some(c) => c.name,
                None if lookups.iter().any(|k| k.name == f) => f.as_str(),
                None => readable_field(t, f)?,
            },
            if *d == Dir::Desc { "DESC" } else { "ASC" }
        ),
        None => t.id_column.to_string(),
    };
    let limit = q.limit.unwrap_or(limits.default).clamp(1, limits.max);
    let lim = b.bind(Param::Int8(limit as i64));
    let off = match q.offset {
        Some(o) if o > 0 => format!(" OFFSET {}", b.bind(Param::Int8(o as i64))),
        _ => String::new(),
    };
    // The id breaks ties so offset pages never overlap.
    let tie = if order == t.id_column {
        String::new()
    } else {
        format!(", {}", t.id_column)
    };
    let sql = format!(
        "SELECT {cols} FROM {} {w} ORDER BY {order}{tie} LIMIT {lim}{off}",
        t.name
    );
    Ok(b.finish(sql))
}

/// `SELECT count(*)` over the same conditions as `select_list` (paging totals, counters).
#[cfg(test)]
pub(crate) fn count_list(
    t: &Table,
    tenant: TenantId,
    q: &ListQuery,
    filter: Option<&Compiled>,
    access: &Residual,
    counts: &[Count],
    masks: &[LabelMask],
) -> Result<Built, KernelError> {
    count_list_of(t, tenant, q, filter, access, counts, masks, None)
}

/// `count_list`, counting the distinct values of the column `distinct` among those rows instead of the rows
/// (G-PCA2-7: the people met in a period's sessions); `None`: the rows. A row whose value is null, or masked from the
/// reader, adds nothing.
#[allow(clippy::too_many_arguments)]
pub(crate) fn count_list_of(
    t: &Table,
    tenant: TenantId,
    q: &ListQuery,
    filter: Option<&Compiled>,
    access: &Residual,
    counts: &[Count],
    masks: &[LabelMask],
    distinct: Option<&str>,
) -> Result<Built, KernelError> {
    let mut b = Binder::new(tenant);
    let n = counted(t, distinct, masks, &mut b)?;
    let extra = list_conditions(t, &mut b, q, counts, masks, filter)?;
    let w = where_clause(t, &mut b, extra, access)?;
    Ok(b.finish(format!("SELECT {n} FROM {} {w}", t.name)))
}

/// What a count counts: `count(*)`, or `count(DISTINCT <column>)` of a column of the table, read as the reader may
/// (a masked column through its mask, so a hidden value is never told apart).
fn counted(
    t: &Table,
    distinct: Option<&str>,
    masks: &[LabelMask],
    b: &mut Binder,
) -> Result<String, KernelError> {
    let Some(f) = distinct else {
        return Ok("count(*)".to_string());
    };
    let c = t
        .column(f)
        .ok_or_else(|| KernelError::Invalid(Reason::new("field.unknown").with("field", f)))?;
    Ok(format!(
        "count(DISTINCT {})",
        cond_col(t, c.name, masks, b)?
    ))
}

/// Visible rows per value of one text or reference column, under the same conditions as `count_list`.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn count_grouped(
    t: &Table,
    tenant: TenantId,
    q: &ListQuery,
    filter: Option<&Compiled>,
    access: &Residual,
    field: &str,
    counts: &[Count],
    masks: &[LabelMask],
) -> Result<Built, KernelError> {
    count_grouped_of(t, tenant, q, filter, access, field, counts, masks, None)
}

/// `count_grouped`, each group counting the distinct values of `distinct` (G-PCA2-7, see `count_list_of`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn count_grouped_of(
    t: &Table,
    tenant: TenantId,
    q: &ListQuery,
    filter: Option<&Compiled>,
    access: &Residual,
    field: &str,
    counts: &[Count],
    masks: &[LabelMask],
    distinct: Option<&str>,
) -> Result<Built, KernelError> {
    let c = t
        .column(field)
        .ok_or_else(|| KernelError::Invalid(Reason::new("field.unknown").with("field", field)))?;
    let mut b = Binder::new(tenant);
    let g = cond_col(t, c.name, masks, &mut b)?;
    // A reference groups by the referenced id, read back as text like every other category.
    let g = if c.ty == crate::catalog::SqlType::Uuid {
        format!("({g})::text")
    } else {
        g
    };
    let n = counted(t, distinct, masks, &mut b)?;
    let extra = list_conditions(t, &mut b, q, counts, masks, filter)?;
    let w = where_clause(t, &mut b, extra, access)?;
    Ok(b.finish(format!("SELECT {g}, {n} FROM {} {w} GROUP BY 1", t.name)))
}

/// A measure over the rows `count_list_of` counts, one row per value of `by` (its text first; null without `by`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn measured(
    t: &Table,
    tenant: TenantId,
    q: &ListQuery,
    filter: Option<&Compiled>,
    access: &Residual,
    by: Option<&str>,
    counts: &[Count],
    masks: &[LabelMask],
    m: &crate::metrics::Measure,
    part: Option<&Compiled>,
) -> Result<Built, KernelError> {
    let mut b = Binder::new(tenant);
    let (g, group) = match by {
        Some(f) => {
            let col = readable_field(t, f)?;
            (
                format!("({})::text", cond_col(t, col, masks, &mut b)?),
                " GROUP BY 1",
            )
        }
        None => ("NULL::text".to_string(), ""),
    };
    let n = m.select(t, masks, part, &mut b)?;
    let of = m.join(t, counts, &mut b)?;
    let extra = list_conditions(t, &mut b, q, counts, masks, filter)?;
    let w = where_clause(t, &mut b, extra, access)?;
    Ok(b.finish(format!("SELECT {g}, {n} FROM {}{of} {w}{group}", t.name)))
}

/// The values the visible rows hold in `field`, each with its rows and, for a reference, its target's display: the most
/// used first. `target` is the referenced table under the reader's view of it: a value whose record they cannot see is
/// absent. One more than `limit` is read, to tell that there are more.
#[allow(clippy::too_many_arguments)]
pub(crate) fn values_in_use(
    t: &Table,
    tenant: TenantId,
    filter: Option<&Compiled>,
    q: &ListQuery,
    access: &Residual,
    field: &str,
    target: Option<(&Table, &Residual)>,
    find: Option<&str>,
    (limit, offset): (u32, u32),
    (counts, lookups, masks): (&[Count], &[Lookup], &[LabelMask]),
) -> Result<Built, KernelError> {
    let mut b = Binder::new(tenant);
    // What is looked up is read as the list shows it to this reader.
    let (col, ty) = match lookups.iter().find(|k| k.name == field) {
        Some(k) => (lookup_expr(k, t, masks, &mut b)?, k.ty),
        None => {
            let c = t.column(field).ok_or_else(|| {
                KernelError::Invalid(Reason::new("field.unknown").with("field", field))
            })?;
            (cond_col(t, c.name, masks, &mut b)?, c.ty)
        }
    };
    let (value, each) = if ty == crate::catalog::SqlType::Jsonb {
        let list =
            format!("CASE WHEN jsonb_typeof({col}) = 'array' THEN {col} ELSE '[]'::jsonb END");
        (
            "_each._v".to_string(),
            format!(" CROSS JOIN LATERAL jsonb_array_elements_text({list}) AS _each(_v)"),
        )
    } else {
        (format!("({col})::text"), String::new())
    };
    let extra = list_conditions(t, &mut b, q, counts, masks, filter)?;
    let w = where_clause(t, &mut b, extra, access)?;
    let used = format!(
        "SELECT {value} AS _v, count(*) AS _n FROM {}{each} {w} GROUP BY 1",
        t.name
    );
    let (label, join) = match target {
        None => ("NULL::text".to_string(), String::new()),
        Some((far, view)) => {
            let seen = visible_ids(far, &mut b, view)?;
            let label = match far.display {
                Some(_) => display_sql(far, "_far", &mut b)?,
                None => "NULL::text".into(),
            };
            let id = far.id_column;
            (
                label,
                format!(
                    " JOIN {} _far ON _far.{} = {} AND _far.{id}::text = _used._v AND _far.{id} IN ({seen})",
                    far.name,
                    far.tenant_column,
                    Binder::TENANT
                ),
            )
        }
    };
    let mut conds = vec!["_used._v <> ''".to_string()];
    if let Some(x) = find {
        let ph = b.bind(Param::Text(like_pattern(x)));
        let on = if target.is_some() { &label } else { "_used._v" };
        conds.push(crate::folded::like(on, &ph));
    }
    let limit = b.bind(Param::Int8(i64::from(limit) + 1));
    let offset = b.bind(Param::Int8(offset.into()));
    Ok(b.finish(format!(
        "SELECT _used._v, {label}, _used._n FROM ({used}) _used{join} WHERE {} \
         ORDER BY _used._n DESC, _used._v LIMIT {limit} OFFSET {offset}",
        conds.join(" AND ")
    )))
}

/// How long the next statements of this transaction of `tenant` may run.
pub(crate) fn time_limit(tenant: TenantId, ms: u32) -> Built {
    let mut b = Binder::new(tenant);
    let ms = b.bind(Param::Text(ms.to_string()));
    b.finish(format!(
        "SELECT set_config('statement_timeout', {ms}, true) WHERE {}::uuid IS NOT NULL",
        Binder::TENANT
    ))
}

/// What a filter would read on every row of its list.
pub(crate) enum Probed<'a> {
    Column(&'a str),
    /// `field` of the record that `by` names, where the reader's `view` of it shows it.
    Linked {
        by: &'a str,
        far: &'a Table,
        field: &'a str,
        view: &'a Residual,
    },
    Count(&'a Count<'a>),
    Lookup(&'a Lookup<'a>),
}

/// Reads `what` on every row of `t` the reader sees, as a filter on it would. It counts the values it read: compared
/// with one nobody holds, a join would find its other side empty and read no row at all.
pub(crate) fn filter_probe(
    t: &Table,
    tenant: TenantId,
    what: &Probed,
    access: &Residual,
) -> Result<Built, KernelError> {
    let mut b = Binder::new(tenant);
    let mut join = String::new();
    let value = match what {
        Probed::Column(f) => format!("{}.{}", t.name, readable_field(t, f)?),
        Probed::Linked {
            by,
            far,
            field,
            view,
        } => {
            let w = where_clause(far, &mut b, vec![], view)?;
            join = format!(
                " LEFT JOIN (SELECT {} AS _id, {} AS _value FROM {} {w}) _far ON _far._id = {}.{}",
                far.id_column,
                readable_field(far, field)?,
                far.name,
                t.name,
                readable_field(t, by)?,
            );
            "_far._value".into()
        }
        Probed::Count(c) => count_expr(c, t, &mut b)?,
        Probed::Lookup(k) => lookup_expr(k, t, &[], &mut b)?,
    };
    let w = where_clause(t, &mut b, vec![], access)?;
    Ok(b.finish(format!("SELECT count({value}) FROM {}{join} {w}", t.name)))
}

/// Ids among `ids` that satisfy an access condition (per-row action flags).
pub(crate) fn ids_matching(
    t: &Table,
    tenant: TenantId,
    ids: &[Uuid],
    access: &Residual,
) -> Result<Built, KernelError> {
    let mut b = Binder::new(tenant);
    let ph = b.bind(Param::UuidArray(ids.to_vec()));
    let w = where_clause(
        t,
        &mut b,
        vec![format!("{} = ANY({ph})", t.id_column)],
        access,
    )?;
    Ok(b.finish(format!("SELECT {} FROM {} {w}", t.id_column, t.name)))
}

/// `ids_matching` as it would be if nobody stood in `column` (an optional reference): the rows a caller still reaches
/// once they hand them to somebody else.
pub(crate) fn ids_matching_without(
    t: &Table,
    tenant: TenantId,
    ids: &[Uuid],
    access: &Residual,
    column: &str,
) -> Result<Built, KernelError> {
    let mut b = Binder::new(tenant);
    let ph = b.bind(Param::UuidArray(ids.to_vec()));
    let own = vec![format!("{} = ANY({ph})", t.id_column)];
    let inner = where_clause(t, &mut b, own, &Residual::Always)?;
    let columns = t.columns.iter().map(|c| match c.name == column {
        true => format!("NULL::uuid AS {}", c.name),
        false => c.name.to_string(),
    });
    let columns = columns.collect::<Vec<_>>().join(", ");
    let w = where_clause(t, &mut b, vec![], access)?;
    Ok(b.finish(format!(
        "SELECT {id} FROM (SELECT {columns} FROM {name} {inner}) AS {name} {w}",
        id = t.id_column,
        name = t.name
    )))
}

/// `ids_matching` narrowed to the rows whose text columns hold the given values (a `refs` list's `ref_where`). The
/// columns are the target's own (validated at load); an unknown one fails closed.
pub(crate) fn ids_matching_where(
    t: &Table,
    tenant: TenantId,
    ids: &[Uuid],
    access: &Residual,
    eq: &[(&str, String)],
) -> Result<Built, KernelError> {
    let mut b = Binder::new(tenant);
    let ph = b.bind(Param::UuidArray(ids.to_vec()));
    let mut extra = vec![format!("{} = ANY({ph})", t.id_column)];
    for (c, v) in eq {
        let Some(col) = t.columns.iter().find(|x| x.name == *c) else {
            return Err(KernelError::Config(format!("{}: no column {c}", t.name)));
        };
        extra.push(format!("{} = {}", col.name, b.bind(Param::Text(v.clone()))));
    }
    let w = where_clause(t, &mut b, extra, access)?;
    Ok(b.finish(format!("SELECT {} FROM {} {w}", t.id_column, t.name)))
}

/// A table of people, its uuid column that names a party, and what a row must hold ([`related_parties`]).
pub(crate) type OwnRecord<'a> = (&'a Table, &'a str, &'a [(String, Vec<String>)]);

/// Which parties [`related_parties`] keeps: of rows whose text columns hold one of the listed values, not those in
/// `except`, and with `person` only those with a row there that holds every value list.
pub(crate) struct Kept<'a> {
    pub where_in: &'a [(String, Vec<String>)],
    pub except: Vec<Uuid>,
    pub person: Option<OwnRecord<'a>>,
}

/// What a column of a row must hold.
pub(crate) enum Asked<'a> {
    OneOf(&'a [String]),
    /// Any value, or none.
    Set(bool),
}

/// One row, if there is any, whose `by` is the given record, whose `party` is that person when one is asked for, and
/// whose fields hold what is asked (a message step's `still`). An unknown column fails closed.
pub(crate) fn row_there<'a>(
    t: &Table,
    tenant: TenantId,
    (by, record): (&str, Uuid),
    party: Option<(&str, Uuid)>,
    fields: impl Iterator<Item = (&'a str, Asked<'a>)>,
) -> Result<Built, KernelError> {
    let mut b = Binder::new(tenant);
    let mut extra = vec![];
    for (c, id) in std::iter::once((by, record)).chain(party) {
        let ph = b.bind(Param::Uuid(id));
        extra.push(format!("{} = {ph}", readable_field(t, c)?));
    }
    for (c, asked) in fields {
        let c = readable_field(t, c)?;
        extra.push(match asked {
            Asked::OneOf(v) => format!("{c} = ANY({})", b.bind(Param::TextArray(v.to_vec()))),
            Asked::Set(true) => format!("{c} IS NOT NULL"),
            Asked::Set(false) => format!("{c} IS NULL"),
        });
    }
    let w = where_clause(t, &mut b, extra, &Residual::Always)?;
    Ok(b.finish(format!("SELECT 1 FROM {} {w} LIMIT 1", t.name)))
}

/// The distinct values of the uuid column `party` in the rows whose `by` is the given record, those `kept`, at most
/// `limit` (a message step's `related` recipients). The columns were checked at load; an unknown one fails closed.
pub(crate) fn related_parties(
    t: &Table,
    tenant: TenantId,
    (by, record): (&str, Uuid),
    party: &str,
    kept: Kept<'_>,
    limit: i64,
) -> Result<Built, KernelError> {
    let mut b = Binder::new(tenant);
    let party = readable_field(t, party)?;
    let mut extra = vec![
        format!(
            "{} = {}",
            readable_field(t, by)?,
            b.bind(Param::Uuid(record))
        ),
        format!("{party} IS NOT NULL"),
    ];
    if !kept.except.is_empty() {
        let ph = b.bind(Param::UuidArray(kept.except));
        extra.push(format!("{party} <> ALL({ph})"));
    }
    for (c, values) in kept.where_in {
        let ph = b.bind(Param::TextArray(values.clone()));
        extra.push(format!("{} = ANY({ph})", readable_field(t, c)?));
    }
    if let Some((of, by, holds)) = kept.person {
        let mut own = format!(
            "SELECT 1 FROM {} own WHERE own.{} = {} AND own.{} = {}.{party}",
            of.name,
            of.tenant_column,
            Binder::TENANT,
            readable_field(of, by)?,
            t.name
        );
        for (c, values) in holds {
            let ph = b.bind(Param::TextArray(values.clone()));
            let name = readable_field(of, c)?;
            let list = of
                .column(c)
                .is_some_and(|c| c.ty == crate::catalog::SqlType::Jsonb);
            own += &match list {
                true => format!(" AND jsonb_exists_any(own.{name}, {ph})"),
                false => format!(" AND own.{name} = ANY({ph})"),
            };
        }
        extra.push(format!("EXISTS ({own})"));
    }
    let w = where_clause(t, &mut b, extra, &Residual::Always)?;
    let limit = b.bind(Param::Int8(limit));
    Ok(b.finish(format!(
        "SELECT {party} FROM {} {w} GROUP BY {party} ORDER BY {party} LIMIT {limit}",
        t.name
    )))
}

/// Of `parties`, those who turned a message off (`manifest::Honours`): a row of `t` whose `party` names them holds false
/// in the bool `field`, or they have no row and `default` is false. The columns were checked at load.
pub(crate) fn turned_off(
    t: &Table,
    tenant: TenantId,
    (party, field): (&str, &str),
    parties: Vec<Uuid>,
    default: bool,
) -> Result<Built, KernelError> {
    let mut b = Binder::new(tenant);
    let (party, field) = (readable_field(t, party)?, readable_field(t, field)?);
    let ids = b.bind(Param::UuidArray(parties));
    let default = b.bind(Param::Bool(default));
    Ok(b.finish(format!(
        "SELECT p FROM unnest({ids}::uuid[]) AS p WHERE NOT COALESCE((SELECT bool_and(s.{field}) FROM {} s \
         WHERE s.{} = {} AND s.{party} = p), {default}::bool)",
        t.name,
        t.tenant_column,
        Binder::TENANT,
    )))
}

/// What [`count_holding`] looks for in a column.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Holds {
    /// This reference, as the value or in a list of references.
    Ref(Uuid),
    /// Any value.
    Any,
}

/// The rows of `t` under `access` whose column `field` holds something (k-value-usage).
pub(crate) fn count_holding(
    t: &Table,
    tenant: TenantId,
    field: &str,
    what: Holds,
    access: &Residual,
) -> Result<Built, KernelError> {
    let col = t
        .column(field)
        .ok_or_else(|| KernelError::Config(format!("{}: no column {field}", t.name)))?;
    let mut b = Binder::new(tenant);
    let cond = match what {
        Holds::Any => format!("{} IS NOT NULL", col.name),
        Holds::Ref(id) if col.ty == crate::catalog::SqlType::Jsonb => {
            let v = b.bind(Param::TextArray(vec![id.to_string()]));
            format!("jsonb_exists_any({}, {v})", col.name)
        }
        Holds::Ref(id) => format!("{} = {}", col.name, b.bind(Param::Uuid(id))),
    };
    let w = where_clause(t, &mut b, vec![cond], access)?;
    Ok(b.finish(format!("SELECT count(*) FROM {} {w}", t.name)))
}

/// The tenant's saved views (`views`: their table), of one entity's list or all, that name `what`: a field, or a
/// record's id. Each name and value of a definition is one JSON string, so the quotes keep a part from matching.
pub(crate) fn count_views_naming(
    views: &Table,
    tenant: TenantId,
    entity: Option<&str>,
    what: &str,
) -> Result<Built, KernelError> {
    let mut b = Binder::new(tenant);
    let named = b.bind(Param::Text(format!("\"{what}\"")));
    let mut extra = vec![format!("strpos(definition::text, {named}) > 0")];
    if let Some(e) = entity {
        extra.push(format!("entity = {}", b.bind(Param::Text(e.into()))));
    }
    let w = where_clause(views, &mut b, extra, &Residual::Always)?;
    Ok(b.finish(format!("SELECT count(*) FROM {} {w}", views.name)))
}

/// `ids_matching` narrowed to the rows whose columns fit every condition of a field's source (ADR 035): a scalar
/// column holds one of the values, a json list at least one of them. No value: no row. An unknown column fails closed.
pub(crate) fn ids_fitting(
    t: &Table,
    tenant: TenantId,
    ids: &[Uuid],
    access: &Residual,
    conds: &[crate::sources::Cond],
) -> Result<Built, KernelError> {
    let mut b = Binder::new(tenant);
    let ph = b.bind(Param::UuidArray(ids.to_vec()));
    let mut extra = vec![format!("{} = ANY({ph})", t.id_column)];
    for c in conds {
        let col = t
            .column(c.column)
            .ok_or_else(|| KernelError::Config(format!("{}: no column {}", t.name, c.column)))?;
        let vs = b.bind(Param::TextArray(c.any.clone()));
        let json = col.ty == crate::catalog::SqlType::Jsonb;
        let mut sql = if json {
            format!("jsonb_exists_any({}, {vs})", col.name)
        } else {
            format!("({})::text = ANY({vs})", col.name)
        };
        if c.or_empty {
            sql = format!("({sql} OR {} IS NULL)", col.name);
            if json {
                sql = format!("({sql} OR {} = '[]'::jsonb)", col.name);
            }
        }
        extra.push(sql);
    }
    let w = where_clause(t, &mut b, extra, access)?;
    Ok(b.finish(format!("SELECT {} FROM {} {w}", t.id_column, t.name)))
}

/// Saved views of `entity` the caller may read: their own, and those shared with one of their roles.
/// `id` narrows to one view (for a change, locked `FOR UPDATE`).
pub(crate) fn select_views(
    t: &Table,
    tenant: TenantId,
    entity: &str,
    owner: Uuid,
    roles: &[String],
    id: Option<Uuid>,
    limit: u32,
) -> Result<Built, KernelError> {
    let mut b = Binder::new(tenant);
    let mut extra = vec![format!("entity = {}", b.bind(Param::Text(entity.into())))];
    let own = b.bind(Param::Uuid(owner));
    let shared = b.bind(Param::TextArray(roles.to_vec()));
    extra.push(format!("(owner_id = {own} OR role = ANY({shared}))"));
    if let Some(id) = id {
        extra.push(format!("{} = {}", t.id_column, b.bind(Param::Uuid(id))));
    }
    let w = where_clause(t, &mut b, extra, &Residual::Always)?;
    let lim = b.bind(Param::Int8(limit.into()));
    let lock = if id.is_some() { " FOR UPDATE" } else { "" };
    let cols = projection(t, &[], &mut b)?;
    Ok(b.finish(format!(
        "SELECT {cols} FROM {} {w} ORDER BY name, {} LIMIT {lim}{lock}",
        t.name, t.id_column
    )))
}

/// A person's own preferences row (`crate::user_prefs`): the one whose owner is `owner`, locked `FOR UPDATE` when
/// `lock` (a write). Bound to the owner: no other person's row can be read or written through it.
pub(crate) fn select_prefs(
    t: &Table,
    tenant: TenantId,
    owner: Uuid,
    lock: bool,
) -> Result<Built, KernelError> {
    let mut b = Binder::new(tenant);
    let own = format!("owner_id = {}", b.bind(Param::Uuid(owner)));
    let w = where_clause(t, &mut b, vec![own], &Residual::Always)?;
    let cols = projection(t, &[], &mut b)?;
    let lock = if lock { " FOR UPDATE" } else { "" };
    Ok(b.finish(format!("SELECT {cols} FROM {} {w} LIMIT 1{lock}", t.name)))
}

/// The reader's own inbox rows (`crate::inbox`): sent on one of the inbox `channels` to the Party `reader`, newest
/// first (`sent_at`, then id, both descending), none sent before `since` (`messaging.inbox_keep_days`). `unread` keeps rows without a read mark; `id` narrows to one row,
/// locked `FOR UPDATE` for its mark; `after` (the last row of the previous page: its sent time and id) reads the
/// next page, so the caller can keep reading until enough rows pass its view filter.
#[allow(clippy::too_many_arguments)]
pub(crate) fn select_inbox(
    t: &Table,
    tenant: TenantId,
    reader: Uuid,
    channels: &[String],
    since: chrono::DateTime<chrono::Utc>,
    unread: bool,
    id: Option<Uuid>,
    after: Option<(chrono::DateTime<chrono::Utc>, Uuid)>,
    limit: u32,
) -> Result<Built, KernelError> {
    let mut b = Binder::new(tenant);
    let mut extra = vec![
        format!("reached_id = {}", b.bind(Param::Uuid(reader))),
        format!(
            "channel = ANY({})",
            b.bind(Param::TextArray(channels.to_vec()))
        ),
        "state = 'sent'".to_string(),
        format!("sent_at >= {}", b.bind(Param::Time(since))),
    ];
    if unread {
        extra.push("read_at IS NULL".into());
    }
    if let Some(id) = id {
        extra.push(format!("{} = {}", t.id_column, b.bind(Param::Uuid(id))));
    }
    if let Some((at, last)) = after {
        let (at, last) = (b.bind(Param::Time(at)), b.bind(Param::Uuid(last)));
        extra.push(format!("(sent_at, {}) < ({at}, {last})", t.id_column));
    }
    let w = where_clause(t, &mut b, extra, &Residual::Always)?;
    let lim = b.bind(Param::Int8(limit.into()));
    let lock = if id.is_some() { " FOR UPDATE" } else { "" };
    let cols = projection(t, &[], &mut b)?;
    Ok(b.finish(format!(
        "SELECT {cols} FROM {} {w} ORDER BY sent_at DESC, {id} DESC LIMIT {lim}{lock}",
        t.name,
        id = t.id_column
    )))
}

/// Which outbox rows staff read, newest first.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Outbox<'a> {
    /// The messages that will not be sent (`messaging::failed`): `next_at` is when the row was settled. One the same
    /// message already reached is not a failure, nor one the agency switched off.
    Failed,
    /// Every message of one channel (`connections::log`).
    Channel(&'a str),
}

impl Outbox<'_> {
    /// The column its rows are read by.
    pub(crate) fn at(self) -> &'static str {
        match self {
            Self::Failed => "next_at",
            Self::Channel(_) => "created_at",
        }
    }
}

/// The rows of `which`; `after` as for [`select_inbox`].
pub(crate) fn select_outbox(
    t: &Table,
    tenant: TenantId,
    which: Outbox<'_>,
    after: Option<(chrono::DateTime<chrono::Utc>, Uuid)>,
    limit: u32,
) -> Result<Built, KernelError> {
    let mut b = Binder::new(tenant);
    let mut extra = match which {
        Outbox::Failed => vec![
            "state IN ('refused', 'dead')".to_string(),
            "reason->>'code' IS DISTINCT FROM 'messaging.already_reached'".to_string(),
            "reason->>'code' IS DISTINCT FROM 'messaging.switched_off'".to_string(),
            "reason->>'code' IS DISTINCT FROM 'messaging.no_longer_due'".to_string(),
        ],
        Outbox::Channel(c) => vec![format!("channel = {}", b.bind(Param::Text(c.to_string())))],
    };
    let by = which.at();
    if let Some((at, last)) = after {
        let (at, last) = (b.bind(Param::Time(at)), b.bind(Param::Uuid(last)));
        extra.push(format!("({by}, {}) < ({at}, {last})", t.id_column));
    }
    let w = where_clause(t, &mut b, extra, &Residual::Always)?;
    let lim = b.bind(Param::Int8(limit.into()));
    let cols = projection(t, &[], &mut b)?;
    Ok(b.finish(format!(
        "SELECT {cols} FROM {} {w} ORDER BY {by} DESC, {id} DESC LIMIT {lim}",
        t.name,
        id = t.id_column
    )))
}

/// The owner's read mark on these inbox rows (`None` clears it): only rows reached to `reader` change.
pub(crate) fn set_read_at(
    t: &Table,
    tenant: TenantId,
    reader: Uuid,
    ids: &[Uuid],
    at: Option<chrono::DateTime<chrono::Utc>>,
) -> Result<Built, KernelError> {
    kernel_table(t)?;
    let mut b = Binder::new(tenant);
    let v = b.bind(at.map_or(Param::Null, Param::Time));
    let rows = b.bind(Param::UuidArray(ids.to_vec()));
    let owner = b.bind(Param::Uuid(reader));
    let extra = vec![
        format!("{} = ANY({rows})", t.id_column),
        format!("reached_id = {owner}"),
    ];
    let w = where_clause(t, &mut b, extra, &Residual::Always)?;
    Ok(b.finish(format!("UPDATE {} SET read_at = {v} {w}", t.name)))
}

/// A person's own marks on `popups` (ADR 036); one of them, locked, when `revision` is given. The unique index bounds
/// the rows: one per popup and revision.
pub(crate) fn select_popup_marks(
    t: &Table,
    tenant: TenantId,
    actor: Uuid,
    popups: &[String],
    revision: Option<u32>,
) -> Result<Built, KernelError> {
    kernel_table(t)?;
    let mut b = Binder::new(tenant);
    let mut extra = vec![
        format!("actor_id = {}", b.bind(Param::Uuid(actor))),
        format!("popup = ANY({})", b.bind(Param::TextArray(popups.to_vec()))),
    ];
    if let Some(r) = revision {
        extra.push(format!("revision = {}", b.bind(Param::Int8(r.into()))));
    }
    let w = where_clause(t, &mut b, extra, &Residual::Always)?;
    let cols = projection(t, &[], &mut b)?;
    let lock = if revision.is_some() {
        " FOR UPDATE"
    } else {
        ""
    };
    Ok(b.finish(format!("SELECT {cols} FROM {} {w}{lock}", t.name)))
}

/// Trail rows of one record of `entity`, newest first, at most `limit` (the kernel checked that the caller sees the
/// record first: `history`).
pub(crate) fn select_trail(
    t: &Table,
    tenant: TenantId,
    entity: &str,
    record: Uuid,
    limit: u32,
) -> Result<Built, KernelError> {
    let mut b = Binder::new(tenant);
    let extra = vec![
        format!("entity = {}", b.bind(Param::Text(entity.into()))),
        format!("record_id = {}", b.bind(Param::Uuid(record))),
    ];
    let w = where_clause(t, &mut b, extra, &Residual::Always)?;
    let lim = b.bind(Param::Int8(limit.into()));
    let cols = projection(t, &[], &mut b)?;
    Ok(b.finish(format!(
        "SELECT {cols} FROM {} {w} ORDER BY at DESC, {} DESC LIMIT {lim}",
        t.name, t.id_column
    )))
}

/// Trail rows of every record of `of` the caller reaches (`access`), newest first, at most `limit`.
pub(crate) fn select_trails(
    t: &Table,
    tenant: TenantId,
    of: &Table,
    access: &Residual,
    asked: &crate::history::Asked,
    limit: u32,
) -> Result<Built, KernelError> {
    let mut b = Binder::new(tenant);
    let mut extra = vec![
        format!("entity = {}", b.bind(Param::Text(of.name.into()))),
        format!("record_id IN ({})", visible_ids(of, &mut b, access)?),
    ];
    for (at, op) in [(asked.before, "<"), (asked.from, ">=")] {
        if let Some(at) = at {
            extra.push(format!("at {op} {}", b.bind(Param::Time(at))));
        }
    }
    let w = where_clause(t, &mut b, extra, &Residual::Always)?;
    let lim = b.bind(Param::Int8(limit.into()));
    let cols = projection(t, &[], &mut b)?;
    Ok(b.finish(format!(
        "SELECT {cols} FROM {} {w} ORDER BY at DESC, {} DESC LIMIT {lim}",
        t.name, t.id_column
    )))
}

/// The rows of a tenant's fields of the records `ids` of `table` (`tenant_fields`, which applies the reader rule).
pub(crate) fn select_tenant_values(
    t: &Table,
    tenant: TenantId,
    table: &str,
    ids: &[Uuid],
) -> Result<Built, KernelError> {
    kernel_table(t)?;
    let mut b = Binder::new(tenant);
    let extra = vec![
        format!("table_name = {}", b.bind(Param::Text(table.into()))),
        format!(
            "record_id = ANY({})",
            b.bind(Param::UuidArray(ids.to_vec()))
        ),
    ];
    let w = where_clause(t, &mut b, extra, &Residual::Always)?;
    let cols = projection(t, &[], &mut b)?;
    Ok(b.finish(format!("SELECT {cols} FROM {} {w}", t.name)))
}

/// Every row of `t` whose `column` is one of `ids`.
pub(crate) fn select_where_in(
    t: &Table,
    tenant: TenantId,
    column: &str,
    ids: &[Uuid],
) -> Result<Built, KernelError> {
    let mut b = Binder::new(tenant);
    let one = b.bind(Param::UuidArray(ids.to_vec()));
    let w = where_clause(
        t,
        &mut b,
        vec![format!("{column} = ANY({one})")],
        &Residual::Always,
    )?;
    let cols = projection(t, &[], &mut b)?;
    Ok(b.finish(format!("SELECT {cols} FROM {} {w}", t.name)))
}

/// The value a row of `outer` has in a field its tenant added, typed `ty` (a stored value has its definition's type,
/// which never changes); null without one.
pub(crate) fn tenant_value_expr(
    own: &crate::filter::Own,
    ty: SqlType,
    outer: &Table,
    b: &mut Binder,
) -> String {
    let code = b.bind(Param::Text(own.code.clone()));
    let value = match ty {
        SqlType::Jsonb => format!("NULLIF(_v.vals -> {code}::text, 'null'::jsonb)"),
        SqlType::Int8 => format!("(_v.vals ->> {code}::text)::int8"),
        SqlType::Numeric(_) => format!("(_v.vals ->> {code}::text)::numeric"),
        SqlType::Date => format!("(_v.vals ->> {code}::text)::date"),
        SqlType::Bool => format!("(_v.vals ->> {code}::text)::boolean"),
        SqlType::Uuid => format!("(_v.vals ->> {code}::text)::uuid"),
        SqlType::Text | SqlType::Timestamptz | SqlType::Bytea => {
            format!("(_v.vals ->> {code}::text)")
        }
    };
    let table = b.bind(Param::Text(outer.name.into()));
    format!(
        "(SELECT {value} FROM {} AS _v WHERE _v.tenant_id = {} AND _v.table_name = {table} AND _v.record_id = {}.{})",
        own.values,
        Binder::TENANT,
        outer.name,
        outer.id_column
    )
}

/// Deletes one row by id (kernel-internal tables whose rights the kernel checked first).
pub(crate) fn delete_by_id(t: &Table, tenant: TenantId, id: Uuid) -> Result<Built, KernelError> {
    kernel_table(t)?;
    let mut b = Binder::new(tenant);
    let ph = b.bind(Param::Uuid(id));
    let w = where_clause(
        t,
        &mut b,
        vec![format!("{} = {ph}", t.id_column)],
        &Residual::Always,
    )?;
    Ok(b.finish(format!("DELETE FROM {} {w}", t.name)))
}

/// Every refusal the write builders would give the caller's `fields`, all at once (planning step 5): unknown and
/// kernel-owned fields, wrong types and nulls, field rules, and on a create the fields that must be given. The
/// builders still check the same (fail fast); this is what lets a write answer every field refusal together.
pub(crate) fn field_refusals(t: &Table, fields: &Record, create: bool) -> Vec<Reason> {
    // Its rules are those of the text it stores.
    let fields = &*crate::trim::trimmed(t, fields);
    let mut out = vec![];
    let mut push = |r: Result<(), KernelError>| {
        if let Err(KernelError::Invalid(r)) = r {
            out.push(r);
        }
    };
    for (f, v) in fields {
        if f == t.id_column {
            if create && !matches!(v, Value::Uuid(_)) {
                push(Err(KernelError::Invalid(
                    Reason::new("field.wrong_type")
                        .with("field", t.id_column)
                        .with("expected", "uuid"),
                )));
            }
            continue;
        }
        match writable_field(t, f) {
            Err(e) => push(Err(e)),
            Ok(col) => match param_for(t, col, v) {
                Err(e) => push(Err(e)),
                Ok(_) => push(check_rules(t, col, v)),
            },
        }
    }
    if create {
        for c in missing_fields(t, fields) {
            push(Err(KernelError::Invalid(
                Reason::new("field.missing").with("field", c),
            )));
        }
    }
    out
}

/// Non-null fields without a default that a create must give and `fields` does not.
fn missing_fields<'a>(t: &'a Table, fields: &'a Record) -> impl Iterator<Item = &'a str> + 'a {
    t.columns
        .iter()
        .filter(move |c| {
            t.exposed
                && !c.nullable
                && c.default.is_none()
                && !c.kernel_owned
                && c.name != t.id_column
                && !fields.contains_key(c.name)
                // Copied from the parent the create names (G30): that ref is required instead.
                && !t.create_copy.iter().any(|x| x.field == c.name)
        })
        .map(|c| c.name)
}

/// Checks a value against the field's blueprint rules (length, options, format; an int's range; a multi-select's
/// options, each once).
pub(crate) fn check_rules(t: &Table, col: &str, v: &Value) -> Result<(), KernelError> {
    if let Value::Uuid(u) = v
        && crate::automations::reserved_actor(*u)
        && t.access.as_ref().is_some_and(|m| {
            m.attrs
                .values()
                .any(|a| a.column == col && a.ent_type == Some("User"))
        })
    {
        return Err(KernelError::Invalid(
            Reason::new("field.reserved_actor").with("field", col),
        ));
    }
    match t.rules.get(col) {
        Some(r) => check_against(r, col, v),
        None => Ok(()),
    }
}

/// Checks a value of the field named `col` against rules, the blueprint's or a tenant's definition's (ADR 038).
pub(crate) fn check_against(
    r: &manifest::FieldRules,
    col: &str,
    v: &Value,
) -> Result<(), KernelError> {
    let s = match v {
        Value::Text(s) => s,
        Value::Int(i) => return check_range(r, col, *i),
        Value::Decimal(d) => return check_decimal_range(r, col, d),
        // a list of references (no options) is checked against its target (`refs::check_ref_lists`)
        Value::Json(j) if r.multiple && !r.options.is_empty() => return check_multiple(r, col, j),
        _ => return Ok(()),
    };
    let n = s.chars().count() as u32;
    if let Some(m) = r.min_len
        && n < m
    {
        return Err(KernelError::Invalid(
            Reason::new("field.too_short")
                .with("field", col)
                .with("min", m),
        ));
    }
    if let Some(m) = r.max_len
        && n > m
    {
        return Err(KernelError::Invalid(
            Reason::new("field.too_long")
                .with("field", col)
                .with("max", m),
        ));
    }
    if !r.options.is_empty() && !r.options.iter().any(|o| o == s) {
        return Err(KernelError::Invalid(
            Reason::new("field.not_an_option")
                .with("field", col)
                .with("options", r.options.clone()),
        ));
    }
    if let Some(f) = &r.format
        && !format_ok(f, s)
    {
        return Err(KernelError::Invalid(
            Reason::new("field.bad_format")
                .with("field", col)
                .with("format", f.as_str()),
        ));
    }
    Ok(())
}

/// An int field's declared range (`min`, `max`).
fn check_range(r: &manifest::FieldRules, col: &str, i: i64) -> Result<(), KernelError> {
    if let Some(m) = r.min
        && i < m
    {
        return Err(KernelError::Invalid(
            Reason::new("field.too_small")
                .with("field", col)
                .with("min", m),
        ));
    }
    if let Some(m) = r.max
        && i > m
    {
        return Err(KernelError::Invalid(
            Reason::new("field.too_large")
                .with("field", col)
                .with("max", m),
        ));
    }
    Ok(())
}

/// A decimal's range (x-decimal-field): `min` and `max` are whole units, compared exactly on the digits (18 at most,
/// so an i128 holds the value and the bound at the value's scale).
fn check_decimal_range(r: &manifest::FieldRules, col: &str, d: &str) -> Result<(), KernelError> {
    let (int, frac) = d.split_once('.').unwrap_or((d, ""));
    let unit = 10i128.pow(frac.len() as u32);
    let scaled: i128 = format!("{int}{frac}").parse().map_err(|_| {
        KernelError::Invalid(Reason::new("field.decimal_invalid").with("field", col))
    })?;
    if let Some(m) = r.min
        && scaled < i128::from(m) * unit
    {
        return Err(KernelError::Invalid(
            Reason::new("field.too_small")
                .with("field", col)
                .with("min", m),
        ));
    }
    if let Some(m) = r.max
        && scaled > i128::from(m) * unit
    {
        return Err(KernelError::Invalid(
            Reason::new("field.too_large")
                .with("field", col)
                .with("max", m),
        ));
    }
    Ok(())
}

/// The most values a list holds (`max_count`), options and references alike.
pub(crate) fn check_count(
    r: &manifest::FieldRules,
    col: &str,
    n: usize,
) -> Result<(), KernelError> {
    match r.max_count {
        Some(max) if n > max as usize => Err(KernelError::Invalid(
            Reason::new("field.too_many")
                .with("field", col)
                .with("max", max),
        )),
        _ => Ok(()),
    }
}

/// A multi-select (`multiple`): a list of the declared options, each at most once.
fn check_multiple(
    r: &manifest::FieldRules,
    col: &str,
    j: &serde_json::Value,
) -> Result<(), KernelError> {
    let wrong = || KernelError::Invalid(Reason::new("field.wrong_type").with("field", col));
    let items = j.as_array().ok_or_else(wrong)?;
    check_count(r, col, items.len())?;
    let mut seen = std::collections::BTreeSet::new();
    for x in items {
        let o = x.as_str().ok_or_else(wrong)?;
        if !r.options.iter().any(|v| v == o) {
            return Err(KernelError::Invalid(
                Reason::new("field.not_an_option")
                    .with("field", col)
                    .with("options", r.options.clone()),
            ));
        }
        if !seen.insert(o) {
            return Err(KernelError::Invalid(
                Reason::new("field.repeated_option")
                    .with("field", col)
                    .with("value", o),
            ));
        }
    }
    Ok(())
}

/// A value matches its declared format (patterns come from the manifest, the same ones clients use).
pub(crate) fn format_ok(format: &str, s: &str) -> bool {
    static RES: std::sync::OnceLock<std::collections::BTreeMap<&'static str, regex::Regex>> =
        std::sync::OnceLock::new();
    let res = RES.get_or_init(|| {
        manifest::FORMATS
            .iter()
            .filter_map(|(n, p)| regex::Regex::new(p).ok().map(|r| (*n, r)))
            .collect()
    });
    res.get(format).is_some_and(|r| r.is_match(s))
        && (format != "time_zone" || s.parse::<chrono_tz::Tz>().is_ok())
        && !manifest::kept_word(format, s)
}

/// The rows of a relation's hop through a list (G78, `Kernel::relation_lookups`), under `access`: forward, those
/// whose `by` is `on`; `reverse`, those whose `list` holds `on`; each matching the hop's `where`. In id order, at
/// most `limit`.
pub(crate) fn select_hop(
    t: &Table,
    tenant: TenantId,
    th: &crate::catalog::RelThrough,
    on: Uuid,
    access: &Residual,
    limit: u32,
) -> Result<Built, KernelError> {
    let mut b = Binder::new(tenant);
    let cols = projection(t, &[], &mut b)?;
    let mut extra = vec![if th.reverse {
        let ph = b.bind(Param::Json(serde_json::json!([on.to_string()])));
        format!("{} @> {ph}", th.list)
    } else {
        let ph = b.bind(Param::Uuid(on));
        format!("{} = {ph}", th.by)
    }];
    for (c, lit) in &th.where_eq {
        let ph = b.bind(Param::Text(lit.clone()));
        extra.push(format!("{c} = {ph}"));
    }
    let w = where_clause(t, &mut b, extra, access)?;
    let lim = b.bind(Param::Int8(i64::from(limit)));
    let sql = format!(
        "SELECT {cols} FROM {} {w} ORDER BY {} LIMIT {lim}",
        t.name, t.id_column
    );
    Ok(b.finish(sql))
}

pub(crate) fn select_by_id(
    t: &Table,
    tenant: TenantId,
    id: Uuid,
    access: &Residual,
) -> Result<Built, KernelError> {
    select_by_id_masked(t, tenant, id, access, &[])
}

/// `select_by_id` with the reader's label masks (records returned to a caller).
pub(crate) fn select_by_id_masked(
    t: &Table,
    tenant: TenantId,
    id: Uuid,
    access: &Residual,
    masks: &[LabelMask],
) -> Result<Built, KernelError> {
    let mut b = Binder::new(tenant);
    let cols = projection(t, masks, &mut b)?;
    let ph = b.bind(Param::Uuid(id));
    let w = where_clause(t, &mut b, vec![format!("{} = {ph}", t.id_column)], access)?;
    Ok(b.finish(format!("SELECT {cols} FROM {} {w}", t.name)))
}

/// `select_by_id_masked` for several ids at once (`id = ANY(...)`): the rows of `ids` the access lets through, in
/// no particular order.
pub(crate) fn select_by_ids_masked(
    t: &Table,
    tenant: TenantId,
    ids: &[Uuid],
    access: &Residual,
    masks: &[LabelMask],
) -> Result<Built, KernelError> {
    let mut b = Binder::new(tenant);
    let cols = projection(t, masks, &mut b)?;
    let ph = b.bind(Param::UuidArray(ids.to_vec()));
    let w = where_clause(
        t,
        &mut b,
        vec![format!("{} = ANY({ph})", t.id_column)],
        access,
    )?;
    Ok(b.finish(format!("SELECT {cols} FROM {} {w}", t.name)))
}

/// Current row, locked for this transaction (lifecycle checks before a change).
pub(crate) fn select_by_id_for_update(
    t: &Table,
    tenant: TenantId,
    id: Uuid,
    access: &Residual,
) -> Result<Built, KernelError> {
    let mut b = select_by_id(t, tenant, id, access)?;
    b.sql.push_str(" FOR UPDATE");
    Ok(b)
}

/// The same rows, share-locked until the transaction ends (rows a guard or lock reads).
pub(crate) fn for_share(mut b: Built) -> Built {
    b.sql.push_str(" FOR SHARE");
    b
}

/// `SELECT 1 ...`: does the record satisfy an access condition (create and post-update checks)?
pub(crate) fn exists_by_id(
    t: &Table,
    tenant: TenantId,
    id: Uuid,
    access: &Residual,
) -> Result<Built, KernelError> {
    let mut b = Binder::new(tenant);
    let ph = b.bind(Param::Uuid(id));
    let w = where_clause(t, &mut b, vec![format!("{} = {ph}", t.id_column)], access)?;
    Ok(b.finish(format!("SELECT 1 FROM {} {w}", t.name)))
}

/// A blueprint record is written by the kernel's record paths only (`Kernel::s_create` and `Kernel::apply`, which
/// check the record rules and the version), never by the plain builders, which are for kernel tables (trail,
/// views, config, outbox, policies). Fitness `write_paths` holds the rest of the wall.
fn kernel_table(t: &Table) -> Result<(), KernelError> {
    if t.exposed {
        return Err(KernelError::Config(format!(
            "{}: a blueprint record is written through the record paths, not a plain builder",
            t.name
        )));
    }
    Ok(())
}

/// Insert into a kernel table, with the tenant column bound to `$1`. The id is generated (UUIDv7) when not given.
pub(crate) fn insert(
    t: &Table,
    tenant: TenantId,
    fields: &Record,
) -> Result<(Built, Uuid), KernelError> {
    kernel_table(t)?;
    insert_sql(t, tenant, fields, &Record::new(), &[])
}

/// A value the kernel itself sets (a read-model label, a `default: now` timestamp stamped with the request's
/// clock, a file's metadata the files port writes and its upload time, or a contact's proof): a stored kernel-owned column, never a generated one.
fn derived_field<'a>(t: &'a Table, f: &str) -> Result<&'a str, KernelError> {
    match t.column(f) {
        Some(c)
            if c.kernel_owned
                && c.generated.is_none()
                && (c.stamped_now()
                    || t.labels.iter().any(|l| l.column == c.name)
                    || crate::contacts::is_proof(t, c.name)
                    || crate::files::is_stamp(t, c.name)
                    || t.files.contains_key(c.name)) =>
        {
            Ok(c.name)
        }
        _ => Err(KernelError::Config(format!(
            "{f} is not a read-model label or a stamped time of {}",
            t.name
        ))),
    }
}

/// `insert` plus kernel-set read-model values (`derived`), which callers can never name in `fields`; the
/// returned row's labels are masked for the writer.
pub(crate) fn insert_with(
    t: &Table,
    tenant: TenantId,
    fields: &Record,
    derived: &Record,
    masks: &[LabelMask],
    _: &RecordWrite,
) -> Result<(Built, Uuid), KernelError> {
    insert_sql(t, tenant, fields, derived, masks)
}

fn insert_sql(
    t: &Table,
    tenant: TenantId,
    fields: &Record,
    derived: &Record,
    masks: &[LabelMask],
) -> Result<(Built, Uuid), KernelError> {
    let mut b = Binder::new(tenant);
    let mut cols = vec![t.tenant_column.to_string()];
    let mut vals = vec![Binder::TENANT.to_string()];
    let id = match fields.get(t.id_column) {
        Some(Value::Uuid(u)) => *u,
        None => Uuid::now_v7(),
        Some(v) => {
            let _ = v;
            return Err(KernelError::Invalid(
                Reason::new("field.wrong_type")
                    .with("field", t.id_column)
                    .with("expected", "uuid"),
            ));
        }
    };
    cols.push(t.id_column.to_string());
    vals.push(b.bind(Param::Uuid(id)));
    for (f, v) in fields {
        if f == t.id_column {
            continue;
        }
        let col = writable_field(t, f)?;
        check_rules(t, col, v)?;
        cols.push(col.to_string());
        vals.push(b.bind(param_for(t, col, v)?));
    }
    for (f, v) in derived {
        let col = derived_field(t, f)?;
        cols.push(col.to_string());
        vals.push(b.bind(param_for(t, col, v)?));
    }
    // A non-null field without a default must be given (a named refusal, not a constraint error).
    if let Some(c) = missing_fields(t, fields).next() {
        return Err(KernelError::Invalid(
            Reason::new("field.missing").with("field", c),
        ));
    }
    let ret = projection(t, masks, &mut b)?;
    let sql = format!(
        "INSERT INTO {} ({}) VALUES ({}) RETURNING {ret}",
        t.name,
        cols.join(", "),
        vals.join(", "),
    );
    Ok((b.finish(sql), id))
}

/// An insert that adds nothing when a unique index already holds the key (no row is returned then). The database
/// decides what a duplicate is, never kernel code (outbox, GM2).
pub(crate) fn ignoring_duplicates(mut b: Built) -> Built {
    b.sql = b
        .sql
        .replacen(" RETURNING ", " ON CONFLICT DO NOTHING RETURNING ", 1);
    b
}

/// Update of the given fields of one kernel-table row, only if it satisfies `access` before the change.
pub(crate) fn update(
    t: &Table,
    tenant: TenantId,
    id: Uuid,
    fields: &Record,
    access: &Residual,
) -> Result<Built, KernelError> {
    kernel_table(t)?;
    update_sql(t, tenant, id, fields, &Record::new(), access, &[])
}

/// `update` plus kernel-set read-model values (`derived`); the returned row's labels are masked for the writer.
#[allow(clippy::too_many_arguments)]
pub(crate) fn update_with(
    t: &Table,
    tenant: TenantId,
    id: Uuid,
    fields: &Record,
    derived: &Record,
    access: &Residual,
    masks: &[LabelMask],
    _: &RecordWrite,
) -> Result<Built, KernelError> {
    update_sql(t, tenant, id, fields, derived, access, masks)
}

fn update_sql(
    t: &Table,
    tenant: TenantId,
    id: Uuid,
    fields: &Record,
    derived: &Record,
    access: &Residual,
    masks: &[LabelMask],
) -> Result<Built, KernelError> {
    let mut b = Binder::new(tenant);
    let mut sets = vec![];
    for (f, v) in fields {
        if f == t.id_column {
            return Err(KernelError::Invalid(Reason::new("record.id_immutable")));
        }
        let col = writable_field(t, f)?;
        check_rules(t, col, v)?;
        sets.push(format!("{col} = {}", b.bind(param_for(t, col, v)?)));
    }
    for (f, v) in derived {
        let col = derived_field(t, f)?;
        sets.push(format!("{col} = {}", b.bind(param_for(t, col, v)?)));
    }
    // A blueprint record's write stamps `updated_at` itself, with the tenant's clock (`derived`).
    if t.column("updated_at").is_some() && !derived.contains_key("updated_at") {
        sets.push("updated_at = now()".into());
    }
    // Every change of a record is a new version (GT13); a read-model copy (`set_label`) is not.
    if let Some(v) = t.column(manifest::VERSION).filter(|c| c.kernel_owned) {
        sets.push(format!("{0} = {0} + 1", v.name));
    }
    let ph = b.bind(Param::Uuid(id));
    let w = where_clause(t, &mut b, vec![format!("{} = {ph}", t.id_column)], access)?;
    let ret = projection(t, masks, &mut b)?;
    let sql = format!(
        "UPDATE {} SET {} {w} RETURNING {ret}",
        t.name,
        sets.join(", ")
    );
    Ok(b.finish(sql))
}

/// Rewrites a stored reference label wherever `of` points at `target_id` (the target's display changed). A
/// read-model copy maintained by the kernel (H8), not a change of the referencing records: `updated_at` stays.
pub(crate) fn set_label(
    t: &Table,
    tenant: TenantId,
    column: &str,
    of: &str,
    target_id: Uuid,
    label: &Value,
) -> Result<Built, KernelError> {
    let col = derived_field(t, column)?;
    let of = readable_field(t, of)?;
    let mut b = Binder::new(tenant);
    let v = b.bind(param_for(t, col, label)?);
    let id = b.bind(Param::Uuid(target_id));
    let sql = format!(
        "UPDATE {} SET {col} = {v} WHERE {} = {} AND {of} = {id} AND {col} IS DISTINCT FROM {v}",
        t.name,
        t.tenant_column,
        Binder::TENANT
    );
    Ok(b.finish(sql))
}

#[cfg(test)]
mod where_tests {
    use super::*;

    /// Every extra condition is parenthesised by `where_clause` itself, so a condition with a top-level `OR` stays
    /// inside the tenant predicate and the access residual.
    #[test]
    fn where_clause_parenthesises_every_condition() {
        let cat = crate::catalog::Catalog::builtin();
        let t = cat.table("learners").unwrap();
        let mut b = Binder::new(TenantId(Uuid::nil()));
        let w = where_clause(
            t,
            &mut b,
            vec!["a = 1 OR b = 2".into(), "c = 3".into()],
            &Residual::Never,
        )
        .unwrap();
        assert_eq!(
            w,
            "WHERE tenant_id = $1 AND (a = 1 OR b = 2) AND (c = 3) AND false"
        );
    }
}

#[cfg(test)]
mod has_tests {
    use super::*;

    /// `Op::Has` asks a list field whether it contains a value, and is refused on any other field.
    #[test]
    fn has_reads_list_fields_only() {
        let cat = crate::catalog::Catalog::builtin();
        let t = cat.table("memberships").unwrap();
        let list = |field: &str, v: Value| {
            let q = ListQuery::default().filter(field, Op::Has, v);
            let limits = ListLimits { default: 5, max: 5 };
            select_list(t, TenantId(Uuid::nil()), &q, &Residual::Always, limits)
        };
        let who = Uuid::new_v4();
        let built = list("children", Value::Uuid(who)).unwrap();
        assert!(built.sql.contains("(children @> $2)"), "{}", built.sql);
        for (field, v) in [
            ("actor_id", Value::Uuid(who)),
            ("role", Value::Text("parent".into())),
            ("children", Value::Int(1)),
        ] {
            let e = list(field, v).err().map(|e| e.to_string());
            assert!(
                e.as_ref().is_some_and(|e| e.contains("field.wrong_type")),
                "a field that is no list is asked what it contains: {field} {e:?}"
            );
        }
        // Nor of a count, which holds no list.
        let number = Count {
            name: "children_count",
            table: t,
            by: "actor_id",
            on: None,
            where_in: &[],
            from: None,
            view: Residual::Always,
            through: None,
            in_span: None,
            within: None,
            at_least: &[],
            meets: None,
            measure: Measure::Rows,
            belongs_to: None,
        };
        let asked = |op| {
            let q = ListQuery::default().filter("children_count", op, Value::Int(1));
            let mut b = Binder::new(TenantId(Uuid::nil()));
            list_conditions(t, &mut b, &q, std::slice::from_ref(&number), &[], None)
        };
        assert!(asked(Op::Eq).is_ok());
        let e = asked(Op::Has).err().map(|e| e.to_string());
        assert!(
            e.as_ref().is_some_and(|e| e.contains("field.wrong_type")),
            "a count is asked what it contains: {e:?}"
        );
    }
}

#[cfg(test)]
mod full_rows_tests {
    use super::*;

    /// f-guardian-child (review rev7 #1): a count or lookup outside the summary shows on the rows read in full only,
    /// whatever field comes first. A guardian field's own row condition is wider (the reader's children) and is never
    /// the rows read in full, even as the first masked column.
    #[test]
    fn a_lookup_outside_the_summary_ignores_a_guardian_fields_wider_rows() {
        let cat = crate::catalog::Catalog::builtin();
        let t = cat.table("report_sections").unwrap();
        let mask = |column, row, full| LabelMask {
            column,
            of: t.id_column,
            target: t,
            view: Residual::Always,
            internal: true,
            row,
            full,
        };
        let lookup = Lookup {
            name: "probe",
            table: t,
            by: t.id_column,
            on: None,
            field: Some(t.id_column),
            ty: SqlType::Text,
            view: Residual::Always,
            named: vec![],
            shared: None,
            list: false,
            internal: None,
        };
        let sql = |masks: &[LabelMask]| {
            select_list_with(
                t,
                TenantId(Uuid::nil()),
                &ListQuery::default(),
                None,
                &Residual::Always,
                ListLimits {
                    default: 10,
                    max: 10,
                },
                &[],
                masks,
                std::slice::from_ref(&lookup),
            )
            .unwrap()
            .sql
        };
        // The guardian field first: its rows are every row here, the rows read in full none.
        let first_is_guardian = [
            mask("author_id", Some(Residual::Always), Some(Residual::Never)),
            mask(t.id_column, Some(Residual::Never), Some(Residual::Never)),
        ];
        let got = sql(&first_is_guardian);
        assert!(
            got.contains("(CASE WHEN false THEN (SELECT _lk.id::text"),
            "a guardian field's wider rows never show a lookup outside the summary: {got}"
        );
        let reader_reads_in_full = [mask("author_id", None, None)];
        assert!(!sql(&reader_reads_in_full).contains("CASE WHEN false THEN (SELECT"));
    }
}

#[cfg(test)]
mod internal_name_tests {
    use super::*;

    /// The names of an internal reference or ref list show under both walls: the row's `view_internal` and the
    /// reader's view of the target. A read that forgets the masks shows none.
    #[test]
    fn the_names_of_an_internal_reference_pass_both_masks() {
        let cat = crate::catalog::Catalog::builtin();
        let t = cat.table("report_sections").unwrap();
        let values = cat.table("option_values").unwrap();
        let mask = |column, view, internal| LabelMask {
            column,
            of: "feeling_id",
            target: if internal { t } else { values },
            view,
            internal,
            row: None,
            full: None,
        };
        let label = |target, own| {
            let masks = [
                mask("feeling_label", target, false),
                mask("feeling_label", own, true),
            ];
            let mut b = Binder::new(TenantId(Uuid::nil()));
            label_expr(t, "feeling_label", &masks, &mut b).unwrap()
        };
        let seen = label(Residual::Always, Residual::Always);
        assert!(
            seen.starts_with("(CASE WHEN EXISTS (SELECT 1 FROM option_values"),
            "the target's view: {seen}"
        );
        assert_eq!(
            label(Residual::Never, Residual::Always),
            "NULL::text",
            "a reader who sees no value reads its name"
        );
        let hidden = label(Residual::Always, Residual::Never);
        assert!(
            hidden.starts_with("(CASE WHEN false THEN (CASE WHEN EXISTS"),
            "a reader without view_internal reads the name: {hidden}"
        );

        let names = Lookup {
            name: "activity_labels",
            table: values,
            by: "activity_ids",
            on: None,
            field: None,
            ty: SqlType::Jsonb,
            view: Residual::Always,
            named: vec![],
            shared: None,
            list: true,
            internal: None,
        };
        let list = |masks: &[LabelMask]| {
            let mut b = Binder::new(TenantId(Uuid::nil()));
            lookup_expr(&names, t, masks, &mut b).unwrap()
        };
        let open = list(&[mask("activity_ids", Residual::Always, true)]);
        assert!(
            open.starts_with("(CASE WHEN report_sections.activity_ids IS NULL"),
            "{open}"
        );
        let shut = list(&[mask("activity_ids", Residual::Never, true)]);
        assert!(
            shut.starts_with("(CASE WHEN (CASE WHEN false THEN"),
            "a reader without view_internal reads the names: {shut}"
        );
        assert!(
            list(&[]).starts_with("(CASE WHEN NULL IS NULL THEN NULL"),
            "a read without masks shows the names of an internal list"
        );
    }
}

#[cfg(test)]
mod distinct_tests {
    use super::*;

    /// G-PCA2-7: a count of the distinct values of an internal field reads the field through the reader's mask, as a
    /// list reads it: a reader without `view_internal` counts it as null (nothing), never the stored values; a reader
    /// with it counts them. The total and the grouped counts alike.
    #[test]
    fn a_distinct_count_reads_an_internal_field_through_its_mask() {
        let cat = crate::catalog::Catalog::builtin();
        let t = cat.table("report_sections").unwrap();
        assert!(
            t.internal.contains(&"author_id"),
            "the probe needs an internal field"
        );
        let mask = |view| LabelMask {
            column: "author_id",
            of: "author_id",
            target: t,
            view,
            internal: true,
            row: None,
            full: None,
        };
        let q = ListQuery::default();
        let tenant = TenantId(Uuid::nil());
        let total = |m: &[LabelMask]| {
            count_list_of(
                t,
                tenant,
                &q,
                None,
                &Residual::Always,
                &[],
                m,
                Some("author_id"),
            )
            .unwrap()
            .sql
        };
        let grouped = |m: &[LabelMask]| {
            count_grouped_of(
                t,
                tenant,
                &q,
                None,
                &Residual::Always,
                "site_id",
                &[],
                m,
                Some("author_id"),
            )
            .unwrap()
            .sql
        };
        for sql in [
            total(&[mask(Residual::Never)]),
            grouped(&[mask(Residual::Never)]),
        ] {
            assert!(
                sql.contains(
                    "count(DISTINCT (CASE WHEN false THEN report_sections.author_id END))"
                ),
                "G-PCA2-7: a hidden internal field is counted through its mask: {sql}"
            );
        }
        for sql in [
            total(&[mask(Residual::Always)]),
            grouped(&[mask(Residual::Always)]),
        ] {
            assert!(
                sql.contains("count(DISTINCT report_sections.author_id)"),
                "{sql}"
            );
        }
        // without masks (a kernel read): as stored; and without `distinct`, rows
        assert!(
            total(&[]).contains("count(DISTINCT author_id)"),
            "{}",
            total(&[])
        );
        let rows = count_list_of(t, tenant, &q, None, &Residual::Always, &[], &[], None)
            .unwrap()
            .sql;
        assert!(
            rows.starts_with("SELECT count(*) FROM report_sections WHERE tenant_id = $1"),
            "{rows}"
        );
    }

    /// G-PCA2-7: a distinct field the table does not have is refused, never put into SQL.
    #[test]
    fn a_distinct_count_of_an_unknown_column_is_refused() {
        let cat = crate::catalog::Catalog::builtin();
        let t = cat.table("occurrences").unwrap();
        let q = ListQuery::default();
        let e = count_list_of(
            t,
            TenantId(Uuid::nil()),
            &q,
            None,
            &Residual::Always,
            &[],
            &[],
            Some("x; drop"),
        )
        .unwrap_err();
        assert!(
            matches!(e, KernelError::Invalid(ref r) if r.code == "field.unknown"),
            "{e:?}"
        );
    }
}

/// The record of the agency's calendar (blueprint `calendar`) that holds `today` among those matching `of`: its first
/// and last day. Of several, the one whose unit is highest in the org tree, then the latest to start. A record in a
/// read-only state (archived) is out of the calendar.
pub(crate) fn calendar_span(
    t: &Table,
    tenant: TenantId,
    d: &manifest::CalendarDecl,
    of: &std::collections::BTreeMap<String, String>,
    today: chrono::NaiveDate,
) -> Result<Built, KernelError> {
    let col = |f: &str| {
        t.column(f)
            .map(|c| c.name)
            .ok_or_else(|| KernelError::Config(format!("{}: no column {f}", t.name)))
    };
    let mut b = Binder::new(tenant);
    let (from, to, unit) = (col(&d.from)?, col(&d.to)?, col(&d.unit)?);
    let day = b.bind(Param::Date(today));
    let mut w = format!(
        "p.tenant_id = {} AND p.{from} <= {day} AND p.{to} >= {day}",
        Binder::TENANT
    );
    for (f, v) in of {
        w.push_str(&format!(
            " AND p.{} = {}",
            col(f)?,
            b.bind(Param::Text(v.clone()))
        ));
    }
    if let Some(lc) = &t.lifecycle {
        let gone = b.bind(Param::TextArray(lc.read_only.clone()));
        w.push_str(&format!(" AND NOT p.{} = ANY({gone})", col(&lc.field)?));
    }
    let sql = format!(
        "SELECT p.{from}, p.{to} FROM {} p WHERE {w} ORDER BY (SELECT count(*) FROM org_closure c \
         WHERE c.tenant_id = p.tenant_id AND c.descendant = p.{unit}), p.{from} DESC, p.{} LIMIT 1",
        t.name, t.id_column
    );
    Ok(b.finish(sql))
}

#[cfg(test)]
mod read_tests {
    use super::*;

    /// A count is read where its records are, and where all it is made of is: the list it goes through, what its
    /// records belong to, both parts of a ratio. A lookup, also where a row may name the reader.
    #[test]
    fn a_figure_is_read_where_all_it_is_made_of_is() {
        let cat = crate::catalog::Catalog::builtin();
        let t = cat.table("report_sections").unwrap();
        let count = |view, through: Option<Residual>, measure| Count {
            name: "probe",
            table: t,
            by: t.id_column,
            on: None,
            where_in: &[],
            from: None,
            view,
            through: through.map(|view| Through {
                table: t,
                by: t.id_column,
                list: t.id_column,
                view,
            }),
            measure,
            in_span: None,
            within: None,
            at_least: &[],
            meets: None,
            belongs_to: None,
        };
        let (yes, no) = (Residual::Always, Residual::Never);
        let rows = |view: &Residual| Box::new(count(view.clone(), None, Measure::Rows));
        let ratio = |a, b| count(yes.clone(), None, Measure::Ratio(rows(a), rows(b)));
        assert!(count(yes.clone(), Some(yes.clone()), Measure::Rows).read());
        assert!(!rows(&no).read(), "RECORDS NEVER READ");
        let through = count(yes.clone(), Some(no.clone()), Measure::Rows);
        assert!(!through.read(), "A LIST NEVER READ");
        let inside = |view| Count {
            belongs_to: Some(BelongsTo {
                table: t,
                on: t.id_column,
                where_in: &[],
                view,
            }),
            ..count(yes.clone(), None, Measure::Rows)
        };
        assert!(inside(yes.clone()).read());
        assert!(!inside(no.clone()).read(), "WHAT ITS RECORDS BELONG TO");
        // Asked all the same, it counts nothing.
        let sql = |view| {
            let b = &mut Binder::new(TenantId(Uuid::nil()));
            count_expr(&inside(view), t, b).unwrap()
        };
        assert!(!sql(yes.clone()).contains("false"));
        assert!(sql(no.clone()).contains(" AND false)"), "COUNTED UNREAD");
        assert!(ratio(&yes, &yes).read());
        assert!(!ratio(&no, &yes).read(), "THE UPPER PART OF A RATIO");
        assert!(!ratio(&yes, &no).read(), "THE LOWER PART OF A RATIO");

        let of = crate::catalog::MeetsCol {
            table: t.name,
            by: t.id_column,
            where_in: vec![],
            same: vec![],
            holds: [t.id_column; 2],
            days: [t.id_column; 2],
            person: None,
        };
        let meets = |view: &Residual, person: Option<&Residual>| {
            let mut c = count(yes.clone(), None, Measure::Rows);
            c.meets = Some(Meets {
                table: t,
                of: &of,
                view: view.clone(),
                person: person.map(|r| (t, r.clone())),
                today: chrono::NaiveDate::MIN,
            });
            c.read()
        };
        assert!(meets(&yes, None) && meets(&yes, Some(&yes)));
        assert!(!meets(&no, Some(&yes)), "WINDOWS NEVER READ");
        assert!(!meets(&yes, Some(&no)), "PEOPLE NEVER READ");

        let lookup = |view, named| Lookup {
            name: "probe",
            table: t,
            by: t.id_column,
            on: None,
            field: None,
            ty: SqlType::Text,
            view,
            named,
            shared: None,
            list: false,
            internal: None,
        };
        let me = || Named {
            column: t.id_column,
            ids: vec![Uuid::nil()],
            from: None,
            until: None,
            over: None,
        };
        assert!(lookup(yes, vec![]).read());
        assert!(lookup(no.clone(), vec![me()]).read(), "NAMED BY A ROW");
        assert!(!lookup(no, vec![]).read(), "A RECORD NEVER READ");
    }
}
