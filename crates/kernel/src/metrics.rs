//! Measures (ADR 025): figures declared once, computed under the reader's own list access. A measure adds nothing to
//! what a list reads: its records are the list's own (the reader's view, the tenant, the module switch, the typed
//! filters), and a field it measures is read through the reader's masks, so a record or a value the reader cannot see
//! never counts. Only the expression over those rows is new here.
use std::collections::BTreeMap;

use kernel_api::{ConfigKey, PortResult, Reason, RequestCtx, Value};
use manifest::{Goal, MeasureField, MeasureKind, MetricDecl};

use crate::access::Residual;
use crate::browse::Browse;
use crate::catalog::{SqlType, Table};
use crate::filter::{self, Compiled, Filter};
use crate::query::{Binder, Count, LabelMask, cond_col, count_expr};
use crate::session::Session;
use crate::{Kernel, KernelError};

/// Decimals of an average, a median or a span; of a share.
const PLACES: u8 = 2;
const SHARE_PLACES: u8 = 4;
/// The columns [`Measure::join`] adds.
const OF: &str = "_of";
const OVER: &str = "_over";
/// The agency's own measures.
const OWN_METRICS: ConfigKey = ConfigKey("metrics.own");
/// What the agency wants the pack's measures to reach.
const GOALS: ConfigKey = ConfigKey("metrics.goals");

/// A checked measure: what [`Browse::measure`] computes over the listed rows.
#[derive(Debug, Clone)]
pub struct Measure {
    kind: MeasureKind,
    of: Option<Of>,
    /// A ratio's divisor.
    over: Option<Of>,
    once_per: Option<&'static str>,
    /// Which records it covers, ANDed with the request's own filters.
    pub(crate) filter: Option<Filter>,
    /// A share's part.
    pub(crate) part: Option<Filter>,
}

/// The number read from one row.
#[derive(Debug, Clone, Copy)]
enum Of {
    Column(&'static str, SqlType),
    /// A count column of the read model, as the list shows it: each related row under the reader's own view.
    Count(&'static str),
    Span {
        from: &'static str,
        to: &'static str,
        step: Step,
    },
}

/// What one of a span is.
#[derive(Debug, Clone, Copy)]
enum Step {
    /// This many seconds between two instants.
    Seconds(i64),
    /// A day between two dates.
    Day,
    /// One, between two whole numbers.
    One,
}

/// One figure. `value` is an integer for a count or a sum of whole numbers, else an exact decimal; null when there is
/// nothing to average or to divide by. A share keeps both its counts, a ratio both its sums (none past an integer's
/// reach: its value stays exact); an average or a median says in `whole` how many records it is taken over.
#[derive(Debug, Clone, PartialEq)]
pub struct Figure {
    pub value: Value,
    pub part: Option<i64>,
    pub whole: Option<i64>,
}

/// A measure's figure over all its records, and per value of each field it is cut by.
#[derive(Debug, Clone, PartialEq)]
pub struct Measured {
    pub total: Figure,
    pub groups: BTreeMap<String, BTreeMap<String, Figure>>,
}

/// A measure of the reader's whole catalogue ([`Kernel::all_metrics`]).
#[derive(Debug, Clone, PartialEq)]
pub struct ListedMetric {
    pub decl: MetricDecl,
    /// Its goal is the agency's (`metrics.goals`), not the pack's.
    pub goal_own: bool,
}

fn bad(d: &MetricDecl, at: &str) -> KernelError {
    KernelError::Invalid(
        Reason::new("metric.invalid")
            .with("metric", d.id.as_str())
            .with("at", at),
    )
}

/// A filterable field of `t` of one of the types `ok` takes.
fn filterable(t: &Table, f: &str, ok: impl Fn(SqlType) -> bool) -> Option<&'static str> {
    t.column(f)
        .filter(|c| t.list.filter.iter().any(|x| x == f) && ok(c.ty))
        .map(|c| c.name)
}

fn id_or_text(ty: SqlType) -> bool {
    matches!(ty, SqlType::Uuid | SqlType::Text)
}

/// A field a count may be cut by: a text, or a reference (its id is the category).
pub(crate) fn groupable(t: &Table, f: &str) -> bool {
    filterable(t, f, id_or_text).is_some_and(|c| {
        t.column(c).is_some_and(|c| c.ty == SqlType::Text) || t.refs.contains_key(c)
    })
}

impl Measure {
    /// The declaration checked against its table: each part is there exactly when its kind takes it, and names a field
    /// the list contract offers for it.
    fn of_decl(t: &Table, d: &MetricDecl) -> Result<Measure, KernelError> {
        use MeasureKind::*;
        if let Some(at) = d.misfit() {
            return Err(bad(d, at));
        }
        let of = match (d.measure, d.of.as_deref()) {
            (_, None) | (Count | Share, _) => None,
            (Distinct, Some(f)) => {
                let c = filterable(t, f, id_or_text).ok_or_else(|| bad(d, "of"))?;
                Some(Of::Column(c, SqlType::Text))
            }
            // Percentages have an average; their sum says nothing.
            (Sum, Some(f)) if percent(t, f) => return Err(bad(d, "of")),
            (Sum | Average | Median, Some(f)) => Some(measured(t, f).ok_or_else(|| bad(d, "of"))?),
            (Ratio, Some(f)) => Some(whole(t, f).ok_or_else(|| bad(d, "of"))?),
        };
        let over = match d.over.as_deref() {
            None => None,
            Some(f) => Some(whole(t, f).ok_or_else(|| bad(d, "over"))?),
        };
        let once_per = match d.once_per.as_deref() {
            None => None,
            Some(f) => Some(filterable(t, f, id_or_text).ok_or_else(|| bad(d, "once_per"))?),
        };
        let time = |ty| matches!(ty, SqlType::Timestamptz | SqlType::Date);
        if d.time
            .as_deref()
            .is_some_and(|f| filterable(t, f, time).is_none())
        {
            return Err(bad(d, "time"));
        }
        if !d.by.iter().all(|f| groupable(t, f)) {
            return Err(bad(d, "by"));
        }
        Ok(Measure {
            kind: d.measure,
            of,
            over,
            once_per,
            filter: d.filter.as_ref().map(filter::parse).transpose()?,
            part: d.part.as_ref().map(filter::parse).transpose()?,
        })
    }

    /// The fields it reads besides its filters: a reader of summaries needs each of them in the summary.
    pub(crate) fn fields(&self) -> impl Iterator<Item = &str> {
        let read = [self.of, self.over].into_iter().flatten();
        read.flat_map(|x| match x {
            Of::Column(c, _) | Of::Count(c) => [Some(c), None],
            Of::Span { from, to, .. } => [Some(from), Some(to)],
        })
        .chain([self.once_per])
        .flatten()
    }

    /// The figure of no record at all.
    pub(crate) fn nothing(&self) -> Figure {
        use MeasureKind::*;
        let share = matches!(self.kind, Share | Ratio).then_some(0);
        Figure {
            value: match self.kind {
                Count | Distinct => Value::Int(0),
                Sum if self.of.is_some_and(Of::is_whole) => Value::Int(0),
                Sum => Value::Decimal(format!("{:.*}", usize::from(self.places()), 0.0)),
                Average | Median | Share | Ratio => Value::Null,
            },
            part: share,
            whole: share.or(matches!(self.kind, Average | Median).then_some(0)),
        }
    }

    fn places(&self) -> u8 {
        match (self.kind, self.of) {
            (MeasureKind::Sum, Some(Of::Column(_, SqlType::Numeric(s)))) => s,
            _ => PLACES,
        }
    }

    /// A sum of whole numbers is an integer (a decimal past its reach); every other computed number is a decimal.
    fn number(&self, s: String) -> Value {
        match self.of {
            Some(of) if self.kind == MeasureKind::Sum && of.is_whole() => {
                s.parse().map_or(Value::Decimal(s), Value::Int)
            }
            _ => Value::Decimal(s),
        }
    }

    /// What the counts it measures are read from, after the table: each worked out once per listed row (`OFFSET 0` keeps
    /// the planner from writing it into every place [`Measure::select`] names it).
    pub(crate) fn join(
        &self,
        t: &Table,
        counts: &[Count],
        b: &mut Binder,
    ) -> Result<String, KernelError> {
        let mut columns = vec![];
        for (of, name) in [(self.of, OF), (self.over, OVER)] {
            if let Some(Of::Count(n)) = of {
                let c = (counts.iter().find(|c| c.name == n))
                    .ok_or_else(|| KernelError::Config(format!("{}: no count {n}", t.name)))?;
                columns.push(format!("{} AS {name}", count_expr(c, t, b)?));
            }
        }
        Ok(match columns.is_empty() {
            true => String::new(),
            false => format!(
                " CROSS JOIN LATERAL (SELECT {} OFFSET 0) AS _m",
                columns.join(", ")
            ),
        })
    }

    /// The select list over the rows of `t`: the number as text (null: nothing to compute), the part and the whole.
    /// Every column is read as the reader may (`cond_col`): a value masked from them reads null and adds nothing.
    pub(crate) fn select(
        &self,
        t: &Table,
        masks: &[LabelMask],
        part: Option<&Compiled>,
        b: &mut Binder,
    ) -> Result<String, KernelError> {
        use MeasureKind::*;
        const NO_SHARE: &str = "NULL::int8, NULL::int8";
        let rows = match self.once_per {
            None => "count(*)".to_string(),
            Some(f) => format!(
                "count(DISTINCT coalesce(({})::text, {}::text))",
                cond_col(t, f, masks, b)?,
                t.id_column
            ),
        };
        let x = match self.of {
            None => String::new(),
            Some(of) => of.sql(OF, t, masks, b)?,
        };
        let p = self.places();
        Ok(match self.kind {
            Count => format!("({rows})::text, {NO_SHARE}"),
            Distinct => format!("count(DISTINCT {x})::text, {NO_SHARE}"),
            Sum if self.of.is_some_and(Of::is_whole) => {
                format!("coalesce(sum({x}), 0)::text, {NO_SHARE}")
            }
            Sum => format!("round(coalesce(sum({x}), 0)::numeric, {p})::text, {NO_SHARE}"),
            Average => format!("round(avg({x})::numeric, {p})::text, NULL::int8, count({x})"),
            Median => format!(
                "round((percentile_cont(0.5) WITHIN GROUP (ORDER BY ({x})::float8))::numeric, {p})::text, NULL::int8, count({x})"
            ),
            Share => {
                let of = part
                    .ok_or_else(|| KernelError::Config("share without its part".into()))?
                    .render(b)?;
                let part = format!("({rows} FILTER (WHERE {of}))");
                format!(
                    "round({part}::numeric / nullif({rows}, 0), {SHARE_PLACES})::text, {part}, ({rows})"
                )
            }
            // A record missing one of the two adds to neither: half of it would bend the ratio.
            Ratio => {
                let y = self
                    .over
                    .ok_or_else(|| KernelError::Config("ratio without its divisor".into()))?
                    .sql(OVER, t, masks, b)?;
                let sum = |a: &str| {
                    format!(
                        "coalesce(sum({a}) FILTER (WHERE {x} IS NOT NULL AND {y} IS NOT NULL), 0)"
                    )
                };
                let (part, all) = (sum(&x), sum(&y));
                let int =
                    |s: &str| format!("CASE WHEN abs({s}) <= {} THEN ({s})::int8 END", i64::MAX);
                format!(
                    "round({part}::numeric / nullif({all}, 0), {SHARE_PLACES})::text, {}, {}",
                    int(&part),
                    int(&all)
                )
            }
        })
    }

    /// Reads what [`Measure::select`] selected, from column `at` on.
    pub(crate) fn figure(&self, row: &tokio_postgres::Row, at: usize) -> Figure {
        let v = row.get::<_, Option<String>>(at);
        let value = match (self.kind, v) {
            (MeasureKind::Count | MeasureKind::Distinct, Some(n)) => {
                n.parse().map_or(Value::Null, Value::Int)
            }
            (_, Some(n)) => self.number(n),
            (_, None) => Value::Null,
        };
        Figure {
            value,
            part: row.get(at + 1),
            whole: row.get(at + 2),
        }
    }
}

impl Of {
    /// A whole number in every row: an integer field, or a difference of two.
    fn is_whole(self) -> bool {
        matches!(
            self,
            Of::Column(_, SqlType::Int8)
                | Of::Count(_)
                | Of::Span {
                    step: Step::One,
                    ..
                }
        )
    }

    /// The number of one row, each column read as the reader may; a count's is `at`, in what [`Measure::join`] adds.
    fn sql(
        self,
        at: &str,
        t: &Table,
        masks: &[LabelMask],
        b: &mut Binder,
    ) -> Result<String, KernelError> {
        Ok(match self {
            Of::Count(_) => format!("_m.{at}"),
            Of::Column(c, _) => cond_col(t, c, masks, b)?,
            Of::Span { from, to, step } => {
                let (to, from) = (cond_col(t, to, masks, b)?, cond_col(t, from, masks, b)?);
                match step {
                    Step::Seconds(s) => format!("(extract(epoch FROM ({to} - {from})) / {s})"),
                    Step::Day => format!("({to} - {from})"),
                    // Two integers may be further apart than an integer reaches.
                    Step::One => format!("({to}::numeric - {from})"),
                }
            }
        })
    }
}

/// A [`measured`] whole number.
fn whole(t: &Table, f: &str) -> Option<Of> {
    measured(t, f).filter(|x| x.is_whole() && !percent(t, f))
}

/// The ratio column `f`: a percentage.
fn percent(t: &Table, f: &str) -> bool {
    (t.counts.iter())
        .any(|c| c.name == f && matches!(c.measure, crate::catalog::Measure::Ratio { .. }))
}

/// The number `list.measure` offers under the name `f`.
fn measured(t: &Table, f: &str) -> Option<Of> {
    match t.list.measure.iter().find(|m| m.name() == f)? {
        MeasureField::Field(n) => match t.counts.iter().find(|c| c.name == n) {
            Some(c) => Some(Of::Count(c.name)),
            None => t.column(n).map(|c| Of::Column(c.name, c.ty)),
        },
        MeasureField::Span(s) => {
            let (from, to) = (t.column(&s.from)?, t.column(&s.to)?);
            Some(Of::Span {
                from: from.name,
                to: to.name,
                step: match (from.ty, s.unit.seconds()) {
                    (SqlType::Timestamptz, Some(n)) => Step::Seconds(n),
                    (SqlType::Date, _) => Step::Day,
                    (SqlType::Int8, None) => Step::One,
                    _ => return None,
                },
            })
        }
    }
}

impl Kernel {
    /// The pack's measures, each with its entity's table.
    fn pack_metrics(&self) -> &[(String, MetricDecl)] {
        self.config.as_ref().map_or(&[], |c| &c.metrics)
    }

    fn check_metric(&self, t: &Table, d: &MetricDecl) -> Result<Measure, KernelError> {
        let m = Measure::of_decl(t, d)?;
        let parts: Vec<Filter> = m.filter.iter().chain(&m.part).cloned().collect();
        filter::check_all(t, &parts, &self.limits.filter)?;
        Ok(m)
    }

    /// An agency's own measures (`metrics.own`) fit: none takes the id of a pack's measure, each counts an entity the
    /// lists serve and reads only what that entity's list offers, and its names are no longer than a screen's label
    /// (`screens.label_max_length`). The refusal names the measure and the part at fault.
    pub(crate) fn check_own_metrics(&self, value: &serde_json::Value) -> Result<(), KernelError> {
        let longest = self.limits.overlay.label_chars;
        let set = MetricDecl::own_set(value).ok_or_else(|| {
            KernelError::Invalid(Reason::new("config.bad_value").with("key", OWN_METRICS.0))
        })?;
        for d in set {
            if d.labels.values().any(|n| n.chars().count() > longest) {
                return Err(bad(&d, "labels"));
            }
            self.own_metric(&d)?;
        }
        Ok(())
    }

    /// An agency's goals (`metrics.goals`) each name a measure of the pack: a goal for its own one goes in that one.
    pub(crate) fn check_metric_goals(&self, value: &serde_json::Value) -> Result<(), KernelError> {
        let set = Goal::set(value).ok_or_else(|| {
            KernelError::Invalid(Reason::new("config.bad_value").with("key", GOALS.0))
        })?;
        match set
            .keys()
            .find(|id| !self.pack_metrics().iter().any(|(_, d)| d.id == **id))
        {
            Some(id) => Err(KernelError::Invalid(
                Reason::new("metric.unknown").with("metric", id.as_str()),
            )),
            None => Ok(()),
        }
    }

    /// The table an agency's own measure counts, once it is checked against it.
    fn own_metric(&self, d: &MetricDecl) -> Result<&str, KernelError> {
        if self.pack_metrics().iter().any(|(_, p)| p.id == d.id) {
            return Err(bad(d, "id"));
        }
        let table = self
            .config
            .as_ref()
            .and_then(|c| c.listed.get(&d.entity))
            .ok_or_else(|| bad(d, "entity"))?;
        self.check_metric(self.exposed(table)?, d)?;
        Ok(table)
    }

    /// Every measure of the pack checks against its table (run once when the host starts, like the fan-out filters).
    pub fn check_metrics(&self) -> Result<(), KernelError> {
        for (table, d) in self.pack_metrics() {
            self.check_metric(self.exposed(table)?, d)
                .map_err(|e| KernelError::Config(format!("metric {}: {e}", d.id)))?;
        }
        Ok(())
    }

    /// The measures over `table` the caller may read, the pack's then their agency's own: none when they may see none of
    /// its records. An own measure that no longer fits (a field or an id an update of the pack took) is left out.
    pub async fn metrics(&self, ctx: &RequestCtx, table: &str) -> PortResult<Vec<MetricDecl>> {
        let s = self.open(ctx, false).await?;
        let r = async {
            let t = self.exposed(table)?;
            self.module_gate(&s.tx, ctx.tenant, t).await?;
            if !self.lists_some(&s, ctx, t)? {
                return Ok(vec![]);
            }
            let all = self.tenant_metrics(&s, ctx).await?;
            let of = all.into_iter().filter(|(of, _)| of == table);
            Ok(of.map(|(_, m)| m.decl).collect())
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// Every measure the caller may read, whatever its entity, as [`Kernel::metrics`] answers entity by entity: nothing
    /// of an entity whose module is off, or whose records they may not see.
    pub async fn all_metrics(&self, ctx: &RequestCtx) -> PortResult<Vec<ListedMetric>> {
        let s = self.open(ctx, false).await?;
        let r = async {
            let mut seen: BTreeMap<String, bool> = BTreeMap::new();
            let mut out = vec![];
            for (of, m) in self.tenant_metrics(&s, ctx).await? {
                let sees = match seen.get(&of) {
                    Some(sees) => *sees,
                    None => {
                        let t = self.exposed(&of)?;
                        let sees = self.module_on(&s.tx, ctx.tenant, t).await?
                            && self.lists_some(&s, ctx, t)?;
                        seen.insert(of, sees);
                        sees
                    }
                };
                if sees {
                    out.push(m);
                }
            }
            Ok(out)
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// Whether the caller may see any record of `t`, in full or in summary.
    fn lists_some(&self, s: &Session, ctx: &RequestCtx, t: &Table) -> Result<bool, KernelError> {
        let v = self.read_view(s, ctx, t)?;
        Ok(v.full != Residual::Never || v.summary_only)
    }

    /// The pack's measures with the agency's goals, then its own that still fit, each with its entity's table. Not yet
    /// narrowed to what the caller may read.
    async fn tenant_metrics(
        &self,
        s: &Session,
        ctx: &RequestCtx,
    ) -> Result<Vec<(String, ListedMetric)>, KernelError> {
        let own = self.setting_in(&s.tx, ctx.tenant, OWN_METRICS).await?;
        let own = MetricDecl::own_set(&own).unwrap_or_default();
        let goals = self.setting_in(&s.tx, ctx.tenant, GOALS).await?;
        let goals = Goal::set(&goals).unwrap_or_default();
        let pack = self.pack_metrics().iter().map(|(of, d)| {
            let goal = goals.get(&d.id).copied();
            let decl = MetricDecl {
                goal: goal.or(d.goal),
                ..d.clone()
            };
            let goal_own = goal.is_some();
            (of.clone(), ListedMetric { decl, goal_own })
        });
        let own = own.into_iter().filter_map(|decl| {
            let of = self.own_metric(&decl).ok()?.to_string();
            let goal_own = false;
            Some((of, ListedMetric { decl, goal_own }))
        });
        Ok(pack.chain(own).collect())
    }

    /// The figure of measure `id` over the records `b` asks for, cut by `b.group_by`. An unknown measure, one of
    /// another entity and one whose records the caller may not see answer the same (`metric.unknown`).
    pub async fn metric(
        &self,
        ctx: &RequestCtx,
        table: &str,
        id: &str,
        mut b: Browse,
    ) -> PortResult<Measured> {
        let d = self
            .metrics(ctx, table)
            .await?
            .into_iter()
            .find(|d| d.id == id)
            .ok_or_else(|| {
                KernelError::Invalid(Reason::new("metric.unknown").with("metric", id))
            })?;
        if let Some(f) = b.group_by.iter().find(|f| !d.by.contains(f)) {
            return Err(KernelError::Invalid(
                Reason::new("metric.not_a_dimension")
                    .with("metric", id)
                    .with("field", f.as_str()),
            )
            .into());
        }
        let m = self.check_metric(self.exposed(table)?, &d)?;
        let nothing = m.nothing();
        b.count_only = true;
        b.measure = Some(m);
        let page = self.browse(ctx, table, b).await?;
        Ok(page.measured.unwrap_or(Measured {
            total: nothing,
            groups: BTreeMap::new(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Catalog;

    fn decl(over: serde_json::Value) -> MetricDecl {
        let mut d = serde_json::json!({ "id": "m", "label": "l", "entity": "occurrence", "measure": "count" });
        for (k, v) in over.as_object().unwrap() {
            d[k] = v.clone();
        }
        serde_json::from_value(d).unwrap()
    }

    /// Each part of a declaration goes with its kind and names a field the list contract offers for it; anything else
    /// names the part at fault.
    #[test]
    fn a_measure_names_only_fields_its_list_offers() {
        let cat = Catalog::builtin();
        let part = serde_json::json!({ "field": "status", "op": "eq", "value": "done" });
        for (over, at) in [
            // a number field the blueprint does not offer to measure, and one that is not a number
            (
                serde_json::json!({ "measure": "sum", "of": "budget_other" }),
                "of",
            ),
            (
                serde_json::json!({ "measure": "average", "of": "status" }),
                "of",
            ),
            (serde_json::json!({ "measure": "median" }), "of"),
            (serde_json::json!({ "of": "duration_hours" }), "of"),
            (
                serde_json::json!({ "measure": "distinct", "of": "title" }),
                "of",
            ),
            (serde_json::json!({ "once_per": "title" }), "once_per"),
            (
                serde_json::json!({ "measure": "sum", "of": "duration_hours", "once_per": "series_id" }),
                "once_per",
            ),
            (serde_json::json!({ "measure": "share" }), "part"),
            (serde_json::json!({ "part": part }), "part"),
            (serde_json::json!({ "time": "ends_at" }), "time"),
            (serde_json::json!({ "time": "status" }), "time"),
            (serde_json::json!({ "by": ["title"] }), "by"),
            (serde_json::json!({ "by": ["starts_at"] }), "by"),
            // a ratio of anything but two whole numbers, or half of one
            (
                serde_json::json!({ "measure": "ratio", "of": "duration_hours", "over": "duration_hours" }),
                "of",
            ),
            (
                serde_json::json!({ "measure": "ratio", "of": "duration_hours" }),
                "over",
            ),
            (
                serde_json::json!({ "measure": "sum", "of": "duration_hours", "over": "duration_hours" }),
                "over",
            ),
            (
                serde_json::json!({ "entity": "capacity", "measure": "ratio", "of": "slots", "over": "status" }),
                "over",
            ),
            (
                serde_json::json!({ "goal": { "value": 5, "warn": 9, "better": "more" } }),
                "goal",
            ),
        ] {
            let table = match over["entity"].as_str() {
                Some(_) => "capacities",
                None => "occurrences",
            };
            let t = cat.table(table).unwrap();
            match Measure::of_decl(t, &decl(over.clone())) {
                Err(KernelError::Invalid(r)) => assert_eq!(
                    (r.code.as_str(), r.params["at"].as_str()),
                    ("metric.invalid", Some(at)),
                    "{over}"
                ),
                other => panic!("{over} was accepted or failed otherwise: {other:?}"),
            }
        }
    }

    /// The pack's own measures all fit their tables (what `Kernel::check_metrics` refuses at start-up).
    #[test]
    fn the_packs_measures_fit_their_tables() {
        let m = manifest::tutoring();
        let cat = Catalog::from_manifest(m);
        assert!(!m.metrics.is_empty());
        for d in &m.metrics {
            let t = cat.table(&m.blueprint(&d.entity).unwrap().table).unwrap();
            let x = Measure::of_decl(t, d).unwrap_or_else(|e| panic!("{}: {e}", d.id));
            let parts: Vec<Filter> = x.filter.iter().chain(&x.part).cloned().collect();
            filter::check_all(t, &parts, &crate::Limits::declared().filter)
                .unwrap_or_else(|e| panic!("{}: {e}", d.id));
        }
    }
}
