//! One compiler, two targets (ADR 025 §2). Both are emitted from the same IR by the same functions; only the
//! tenant source, the zone source and the access wall differ:
//!
//! - **App:** a parameterised query run in a kernel tenant transaction as the app role: `$1` tenant (bound
//!   `tenant_id = $1` on every tenant table, RLS as second wall), `$2` grain, `$3` zone resolved by the config
//!   overlays, then the caller's Cedar residual as more parameters.
//! - **View:** analytics views over all tenants of one database, one UNION ALL branch per placement schema
//!   (ADR 003), owned by a read-only owner without BYPASSRLS; BI roles see them only through a tenant (and
//!   optional org-unit) mapping, checked twice: in the view and by row security on every tenant table.
//!
//! Every leaf condition is rendered two-valued where a side can be NULL (`IS [NOT] DISTINCT FROM`, `IS [NOT]
//! NULL`, `coalesce(.. = ANY .., false)`), so that SQL's NULL logic gives the same answer as CEL's; plain
//! (indexable) operators where no side can be NULL.
//!
//! The caller's Cedar residual is not compiled here: the kernel's own renderer writes it (`Residual::to_sql`),
//! through the metric's attribute map, after the query's fixed parameters.
use kernel::KernelError;
use kernel::access::{Residual, SqlColumn, SqlParam, SqlTarget};
use kernel::catalog::Attr;
use uuid::Uuid;

use crate::catalogue::{Catalogue, Metric, Refusal, Ty, refuse};
use crate::ir::{Field, Op, Pred, Scope, Val};
use crate::model::{Grain, Measure};

/// Deliberate faults for the mutation checks. Each one changes one target only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mutation {
    None,
    /// The view forgets the synthetic exclusion (the app keeps it).
    ViewKeepsSynthetic,
    /// The view buckets in UTC instead of the tenant's zone.
    ViewUtcBuckets,
    /// The view forgets a lifecycle-state exclusion.
    ViewKeepsExcludedStates,
    /// The BI views forget the tenant mapping (org-unit scope kept).
    ViewNoTenantFilter,
    /// The BI views forget the org-unit scope (tenant mapping kept).
    ViewNoScopeFilter,
    /// The view's `exists` sub-selects forget the synthetic exclusion.
    ViewExistsKeepsSynthetic,
    /// The tables' BI row policies are replaced by an allow-all one for the owner (database side, `db.rs`).
    NoBiRls,
    /// The app query forgets the caller's access residual.
    AppNoResidual,
    /// Both targets render `!=` with SQL's three-valued `<>` (NULL on a nullable side means "not true").
    ThreeValuedNe,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    App,
    View,
}

/// A value bound to an app query parameter.
#[derive(Debug, Clone, PartialEq)]
pub enum Param {
    Uuid(Uuid),
    Text(String),
    Int8(i64),
    Uuids(Vec<Uuid>),
}

pub const BASE: &str = "b";

struct Gen<'a> {
    cat: &'a Catalogue,
    t: Target,
    mutations: &'a [Mutation],
    /// View target: the placement schema this branch reads (validated identifier).
    schema: &'a str,
    /// Parameters before the residual's (`$1..$3` in the app query).
    fixed: usize,
    params: Vec<Param>,
}

/// Valid placement schema name (the kernel's own rule for `tenants.schema_name`).
fn schema_ok(s: &str) -> Result<(), Refusal> {
    if crate::catalogue::is_ident(s) {
        Ok(())
    } else {
        Err(refuse("metric.bad_schema", s.escape_debug().to_string()))
    }
}

/// Rows of `alias` whose tenant lives in placement schema `schema` of this database.
fn placed(alias: &str, schema: &str) -> String {
    format!(
        "{alias}.tenant_id IN (SELECT t.id FROM public.tenants t WHERE t.placement <> 'own_database' AND coalesce(t.schema_name, 'public') = {})",
        quote(schema)
    )
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

impl Gen<'_> {
    fn has(&self, m: Mutation) -> bool {
        self.mutations.contains(&m)
    }

    /// A tenant table: unqualified in the app (the kernel's `tenant_ctx` sets search_path to the tenant's
    /// placement), schema-qualified in a view branch.
    fn tbl(&self, name: &str) -> String {
        match self.t {
            Target::App => name.to_string(),
            Target::View => format!("{}.{name}", self.schema),
        }
    }

    /// The tenant a sub-select must carry: `$1` in the app (what the kernel lint requires), the outer row's in
    /// a view.
    fn tenant(&self) -> String {
        match self.t {
            Target::App => "$1".into(),
            Target::View => format!("{BASE}.tenant_id"),
        }
    }

    fn alias(scope: &Scope) -> String {
        match scope {
            Scope::Base => BASE.into(),
            Scope::Ref(r) => format!("r_{r}"),
            Scope::Var(v) => format!("x_{v}"),
        }
    }

    fn field(f: &Field) -> String {
        format!("{}.{}", Self::alias(&f.scope), f.column)
    }

    fn val(&self, v: &Val) -> String {
        match v {
            Val::F(f) => Self::field(f),
            Val::Str(s) => format!("{}::text", quote(s)),
            Val::Int(i) => format!("{i}::int8"),
            Val::Bool(b) => b.to_string(),
            Val::Null => "NULL".into(),
            Val::Sub(a, b) => format!("({} - {})", self.num(a), self.num(b)),
        }
    }

    /// Integer view of a value: timestamps as epoch seconds, like the CEL variables the oracle sees.
    fn num(&self, v: &Val) -> String {
        match v {
            Val::F(f) if f.ty == Ty::Ts => format!("extract(epoch FROM {})::int8", Self::field(f)),
            other => self.val(other),
        }
    }

    fn pred(&self, p: &Pred) -> String {
        match p {
            Pred::Const(b) => b.to_string(),
            Pred::And(a, b) => format!("({} AND {})", self.pred(a), self.pred(b)),
            Pred::Or(a, b) => format!("({} OR {})", self.pred(a), self.pred(b)),
            Pred::Not(a) => format!("(NOT {})", self.pred(a)),
            Pred::Cmp(op, l, Val::Null) => {
                let not = if *op == Op::Eq { "" } else { " NOT" };
                format!("({} IS{not} NULL)", self.val(l))
            }
            Pred::Cmp(op, l, r) => {
                let nullable = |v: &Val| matches!(v, Val::F(f) if f.nullable);
                let (lv, rv) = if matches!(l, Val::Sub(..)) || matches!(r, Val::Sub(..)) {
                    (self.num(l), self.num(r))
                } else {
                    (self.val(l), self.val(r))
                };
                let either = nullable(l) || nullable(r);
                match op {
                    // CEL: `null == x` is false and `null != x` is true. Plain `=`/`<>` where no side can be
                    // NULL (indexable), IS [NOT] DISTINCT FROM where one can.
                    Op::Eq if either => format!("({lv} IS NOT DISTINCT FROM {rv})"),
                    Op::Ne if either && self.has(Mutation::ThreeValuedNe) => {
                        format!("coalesce({lv} <> {rv}, false)")
                    }
                    Op::Ne if either => format!("({lv} IS DISTINCT FROM {rv})"),
                    _ => {
                        let o = match op {
                            Op::Eq => "=",
                            Op::Ne => "<>",
                            Op::Lt => "<",
                            Op::Le => "<=",
                            Op::Gt => ">",
                            Op::Ge => ">=",
                        };
                        // Ordering on a nullable side is refused at load time; no side is NULL here.
                        format!("({lv} {o} {rv})")
                    }
                }
            }
            Pred::In(v, items) => {
                let list: Vec<_> = items.iter().map(|s| quote(s)).collect();
                let e = format!("{} = ANY (ARRAY[{}]::text[])", self.val(v), list.join(", "));
                // CEL: `null in [...]` is false.
                if matches!(v, Val::F(f) if f.nullable) {
                    format!("coalesce({e}, false)")
                } else {
                    format!("({e})")
                }
            }
            Pred::Exists {
                entity,
                fk,
                var,
                pred,
                ..
            } => {
                let e = self.cat.entity(entity);
                let a = format!("x_{var}");
                let mut w = vec![format!("{a}.tenant_id = {}", self.tenant())];
                w.push(format!("{a}.{fk} = {BASE}.id"));
                let keep = self.t == Target::View && self.has(Mutation::ViewExistsKeepsSynthetic);
                if let Some(s) = self.synthetic(&a, entity)
                    && !keep
                {
                    w.push(s);
                }
                w.push(self.pred(pred));
                format!(
                    "EXISTS (SELECT 1 FROM {} {a} WHERE {})",
                    self.tbl(&e.table),
                    w.join(" AND ")
                )
            }
        }
    }

    /// `NOT EXISTS` a synthetic party among the row's party fields (ADR 025 §3).
    fn synthetic(&self, alias: &str, entity: &str) -> Option<String> {
        let e = self.cat.entity(entity);
        if e.party_fields.is_empty() {
            return None;
        }
        let s = &self.cat.synthetic;
        let sa = format!("sp_{alias}");
        let cols: Vec<_> = e
            .party_fields
            .iter()
            .map(|f| format!("{alias}.{f}"))
            .collect();
        Some(format!(
            "NOT EXISTS (SELECT 1 FROM {} {sa} WHERE {sa}.tenant_id = {} AND {sa}.{} AND {sa}.id IN ({}))",
            self.tbl(&s.table),
            self.tenant(),
            s.flag,
            cols.join(", ")
        ))
    }

    fn zone(&self) -> String {
        match self.t {
            Target::App => "$3::text".into(),
            Target::View if self.has(Mutation::ViewUtcBuckets) => "'UTC'::text".into(),
            Target::View => format!(
                "coalesce((SELECT c.value #>> '{{}}' FROM {} c WHERE c.tenant_id = {BASE}.tenant_id AND c.key = {}), {})",
                self.tbl("config_values"),
                quote(self.cat.zone_key),
                quote(&self.cat.zone_default)
            ),
        }
    }

    /// The caller's Cedar residual, written over the policy table's columns, rendered by the kernel's own
    /// renderer into the population's columns through `attr_cols` (the identity on the policy entity's own
    /// table, else the declared map). An unmapped attribute, or a shape the kernel does not render, refuses
    /// (fail closed).
    fn residual(&mut self, m: &Metric, r: &Residual) -> Result<String, Refusal> {
        let ent = self.cat.entity(&m.entity);
        let column = |a: &Attr| -> Result<SqlColumn, KernelError> {
            let untranslatable = |c: &str| KernelError::AccessShape(format!("no column for {c}"));
            let pc = m
                .attr_cols
                .get(a.column)
                .ok_or_else(|| untranslatable(a.column))?;
            let x = ent.columns.get(pc).ok_or_else(|| untranslatable(pc))?;
            Ok(SqlColumn {
                sql: format!("{BASE}.{pc}"),
                nullable: x.nullable,
            })
        };
        // Closure tables are tenant tables: unqualified in the app (search_path is the tenant's placement).
        let closure = |t: &'static str| -> Result<String, KernelError> { Ok(t.to_string()) };
        let target = SqlTarget {
            tenant: "$1",
            params_before: self.fixed + self.params.len(),
            column: &column,
            closure: &closure,
        };
        let out = r.to_sql(&target).map_err(|e| {
            let mut s = format!("{e:?}");
            s.truncate(120);
            refuse("metric.scope_untranslatable", s)
        })?;
        self.params.extend(out.params.into_iter().map(|p| match p {
            SqlParam::Uuid(u) => Param::Uuid(u),
            SqlParam::Text(s) => Param::Text(s),
            SqlParam::Int8(n) => Param::Int8(n),
            SqlParam::UuidArray(v) => Param::Uuids(v),
        }));
        Ok(out.sql)
    }

    /// One row per population row: tenant, scope column, time basis, zone, per key, dimensions, measure input.
    fn facts(&mut self, m: &Metric, residual: Option<&Residual>) -> Result<String, Refusal> {
        let ent = self.cat.entity(&m.entity);
        // Every declared ref is joined, read or not: the synthetic exclusion drops a row whose ref names a
        // synthetic party whether the filter reads that ref or not (the oracle does the same).
        let refs: Vec<String> = ent.refs.keys().cloned().collect();
        let null = |t: &str| format!("NULL::{t}");
        let ts = m.time.as_ref().map_or(null("timestamptz"), |v| self.val(v));
        let per = m
            .per
            .as_ref()
            .map_or(null("text"), |v| format!("{}::text", self.val(v)));
        let mval = match &m.def.measure {
            Measure::Count | Measure::Ratio { .. } => "1::int8".to_string(),
            Measure::Distinct { .. } => {
                format!("{}::text", self.val(m.measure_val.as_ref().unwrap()))
            }
            Measure::Sum { .. } => format!("({})::int8", self.num(m.measure_val.as_ref().unwrap())),
        };
        let mcol = if matches!(m.def.measure, Measure::Distinct { .. }) {
            mval
        } else {
            format!("{mval}::text")
        };
        let num = m
            .numerator
            .as_ref()
            .map_or(null("boolean"), |p| self.pred(p));
        let mut sel = vec![
            format!("{BASE}.tenant_id AS tenant_id"),
            format!("{BASE}.{} AS scope_unit", m.scope_column),
            format!("{ts} AS ts"),
            format!("{} AS zone", self.zone()),
            format!("{per} AS per_key"),
        ];
        for d in &m.def.dimensions {
            sel.push(format!("{BASE}.{d}::text AS d_{d}"));
        }
        sel.push(format!("{mcol} AS m"));
        sel.push(format!("{num} AS num"));

        let mut from = format!("{} {BASE}", self.tbl(&ent.table));
        let mut w = Vec::new();
        match self.t {
            Target::App => w.push(format!("{BASE}.tenant_id = $1")),
            Target::View => w.push(placed(BASE, self.schema)),
        }
        for r in &refs {
            let rd = &ent.refs[r];
            let re = self.cat.entity(&rd.entity);
            let a = format!("r_{r}");
            from.push_str(&format!(
                " JOIN {} {a} ON {a}.tenant_id = {BASE}.tenant_id AND {a}.id = {BASE}.{}",
                self.tbl(&re.table),
                rd.field
            ));
            if self.t == Target::App {
                w.push(format!("{a}.tenant_id = $1"));
            }
        }
        w.push(self.pred(&m.filter));
        let keep_states = self.t == Target::View && self.has(Mutation::ViewKeepsExcludedStates);
        if !m.def.exclusions.states.is_empty() && !keep_states {
            let lf = ent.lifecycle_field.as_ref().unwrap();
            let list: Vec<_> = m.def.exclusions.states.iter().map(|s| quote(s)).collect();
            w.push(format!(
                "NOT coalesce({BASE}.{lf} = ANY (ARRAY[{}]::text[]), false)",
                list.join(", ")
            ));
        }
        let keep_syn = self.t == Target::View && self.has(Mutation::ViewKeepsSynthetic);
        if !m.def.exclusions.include_synthetic && !keep_syn {
            if let Some(s) = self.synthetic(BASE, &m.entity) {
                w.push(s);
            }
            for r in &refs {
                if let Some(s) = self.synthetic(&format!("r_{r}"), &ent.refs[r].entity) {
                    w.push(s);
                }
            }
        }
        if let Some(c) = residual {
            w.push(self.residual(m, c)?);
        }
        Ok(format!(
            "SELECT {} FROM {from} WHERE {}",
            sel.join(", "),
            w.join(" AND ")
        ))
    }
}

/// Aggregates over fact rows `f`: value, numerator, denominator. Distinct counts are never pre-aggregated.
fn aggregates(m: &Metric) -> String {
    let value = match m.def.measure {
        Measure::Count | Measure::Ratio { .. } => "count(*)::int8".to_string(),
        Measure::Distinct { .. } => "count(DISTINCT f.m)::int8".to_string(),
        Measure::Sum { .. } => "coalesce(sum(f.m::int8), 0)::int8".to_string(),
    };
    let (num, den) = if matches!(m.def.measure, Measure::Ratio { .. }) {
        ("(count(*) FILTER (WHERE f.num))::int8", "count(*)::int8")
    } else {
        ("NULL::int8", "NULL::int8")
    };
    format!("{value} AS value, {num} AS num, {den} AS den")
}

fn bucket(grain: &str, ts: &str, zone: &str) -> String {
    format!(
        "CASE WHEN {grain} = 'total' THEN NULL::date ELSE date_trunc({grain}, {ts} AT TIME ZONE {zone})::date END"
    )
}

/// The app query for one caller: `$1` tenant, `$2` grain, `$3` zone, then the residual's parameters.
/// `dim` adds one declared dimension. Columns: bucket, per_key, dim, value, num, den.
pub fn app_query(
    cat: &Catalogue,
    m: &Metric,
    residual: &Residual,
    dim: Option<&str>,
    mutations: &[Mutation],
) -> Result<(String, Vec<Param>), Refusal> {
    let cond = match residual {
        Residual::Never => return Err(refuse("metric.not_visible", m.def.id.clone())),
        Residual::Always => None,
        Residual::Conditional(_) => Some(residual),
    };
    let cond = if mutations.contains(&Mutation::AppNoResidual) {
        None
    } else {
        cond
    };
    if let Some(d) = dim
        && !m.def.dimensions.iter().any(|x| x == d)
    {
        return Err(refuse("metric.undeclared_dimension", d.to_string()));
    }
    let mut g = Gen {
        cat,
        t: Target::App,
        mutations,
        schema: "",
        fixed: 3,
        params: vec![],
    };
    let facts = g.facts(m, cond)?;
    let d = dim.map_or("NULL::text".into(), |d| format!("f.d_{d}"));
    let sql = format!(
        "SELECT {} AS bucket, f.per_key, {d} AS dim, {} FROM ({facts}) f GROUP BY 1, 2, 3",
        bucket("$2::text", "f.ts", "f.zone"),
        aggregates(m)
    );
    Ok((sql, g.params))
}

/// Ids of the population's rows that `residual` admits (`$1` tenant, then the residual's parameters): the
/// translator above, on its own, for the differential check against the kernel's list path.
pub fn residual_ids(
    cat: &Catalogue,
    m: &Metric,
    residual: &Residual,
) -> Result<(String, Vec<Param>), Refusal> {
    let mut g = Gen {
        cat,
        t: Target::App,
        mutations: &[],
        schema: "",
        fixed: 1,
        params: vec![],
    };
    let w = g.residual(m, residual)?;
    let sql = format!(
        "SELECT {BASE}.id FROM {} {BASE} WHERE {BASE}.tenant_id = $1 AND {w} ORDER BY 1",
        cat.entity(&m.entity).table
    );
    Ok((sql, g.params))
}

/// BI filter on fact rows: the session's mapped tenant, and its org units when it has some (fail closed: an
/// unmapped role matches no tenant). Row security on the tables repeats the tenant part (`analytics_protect`).
fn bi_filter(mutations: &[Mutation]) -> String {
    let me = "SELECT a.{} FROM analytics.bi_access a WHERE a.role_name = session_user";
    let tenant = format!("f.tenant_id = ({})", me.replace("{}", "tenant_id"));
    let scope = format!(
        "(({}) IS NULL OR f.scope_unit IN (SELECT oc.descendant FROM analytics_private.org_closure_all oc JOIN analytics.bi_access a ON a.tenant_id = oc.tenant_id WHERE a.role_name = session_user AND oc.ancestor = ANY (a.org_units)))",
        me.replace("{}", "org_units")
    );
    let mut w = vec![];
    if !mutations.contains(&Mutation::ViewNoTenantFilter) {
        w.push(tenant);
    }
    if !mutations.contains(&Mutation::ViewNoScopeFilter) {
        w.push(scope);
    }
    if w.is_empty() {
        "true".into()
    } else {
        w.join(" AND ")
    }
}

/// The analytics views of one metric: private facts (all tenants of every placement schema), scoped facts and
/// the per-grain aggregate.
pub fn views(
    cat: &Catalogue,
    m: &Metric,
    schemas: &[&str],
    mutations: &[Mutation],
) -> Result<String, Refusal> {
    let mut branches = vec![];
    for s in schemas {
        schema_ok(s)?;
        let mut g = Gen {
            cat,
            t: Target::View,
            mutations,
            schema: s,
            fixed: 0,
            params: vec![],
        };
        branches.push(g.facts(m, None)?);
    }
    let facts = branches.join("\n  UNION ALL\n  ");
    let (f, v) = (m.facts_name(), m.view_name());
    let grains: Vec<_> = m
        .def
        .grains
        .iter()
        .map(|g| format!("('{}')", g.as_str()))
        .collect();
    let mut s = String::new();
    // Only grammar-checked strings reach SQL outside a quoted literal (id, version, fingerprint).
    s.push_str(&format!(
        "-- {} v{}, fingerprint {}\n",
        m.def.id, m.def.version, m.fingerprint
    ));
    s.push_str(&format!(
        "CREATE VIEW analytics_private.{f} AS\n  {facts};\n"
    ));
    s.push_str(&format!(
        "CREATE VIEW analytics.{f} WITH (security_barrier) AS\n  SELECT f.* FROM analytics_private.{f} f WHERE {};\n",
        bi_filter(mutations)
    ));
    s.push_str(&format!(
        "CREATE VIEW analytics.{v} WITH (security_barrier) AS\n  SELECT g.grain, {} AS bucket, f.per_key, {}\n  FROM analytics.{f} f CROSS JOIN (VALUES {}) g(grain) GROUP BY 1, 2, 3;\n",
        bucket("g.grain", "f.ts", "f.zone"),
        aggregates(m),
        grains.join(", ")
    ));
    s.push_str(&format!(
        "COMMENT ON VIEW analytics.{v} IS {};\n\n",
        quote(&format!(
            "{} v{}: {} Owner {}.",
            m.def.id, m.def.version, m.def.description, m.def.owner
        ))
    ));
    Ok(s)
}

/// The BI-side query for one dimension cut (what the semantic layer gives a BI tool): over the scoped facts,
/// with the metric's own aggregation, so distinct counts stay distinct.
pub fn bi_cut(m: &Metric, grain: Grain, dim: &str) -> String {
    format!(
        "SELECT {} AS bucket, f.per_key, f.d_{dim} AS dim, {} FROM analytics.{} f GROUP BY 1, 2, 3",
        bucket(&format!("'{}'", grain.as_str()), "f.ts", "f.zone"),
        aggregates(m),
        m.facts_name()
    )
}

/// Placement schemas of this database's tenants (the shared schema always included): what the views must have
/// one branch for.
pub const PLACEMENTS: &str = "SELECT DISTINCT s FROM (SELECT coalesce(schema_name, 'public') AS s FROM public.tenants WHERE placement <> 'own_database' UNION SELECT 'public') x ORDER BY 1";

/// Tenants of this database whose placement schema the installed views have no branch for. Must be empty;
/// a tenant placed after the install is invisible to BI until the views are regenerated.
pub const PLACEMENT_GAPS: &str = "SELECT t.id FROM public.tenants t WHERE t.placement <> 'own_database' AND coalesce(t.schema_name, 'public') NOT IN (SELECT p.schema_name FROM analytics_private.placements p) ORDER BY 1";

/// The whole generated file for the placement schemas `schemas`: the analytics schemas and grants come from
/// the setup script; this drops and recreates the views.
pub fn analytics_sql(
    cat: &Catalogue,
    schemas: &[&str],
    mutations: &[Mutation],
) -> Result<String, Refusal> {
    let mut s = String::from(
        "-- GENERATED by spikes/s8-metrics (cargo run --bin emit) from catalogue/. Do not edit by hand.\n\
         -- Run as the analytics owner (read-only, no BYPASSRLS, no login) after analytics_protect() on every\n\
         -- placement schema listed below. BI roles read only the `analytics` schema.\n\n",
    );
    for m in &cat.metrics {
        s.push_str(&format!(
            "DROP VIEW IF EXISTS analytics.{v}, analytics.{f}, analytics_private.{f};\n",
            v = m.view_name(),
            f = m.facts_name()
        ));
    }
    s.push_str(
        "DROP VIEW IF EXISTS analytics_private.org_closure_all, analytics_private.placements;\n\n",
    );
    let mut vals = vec![];
    let mut closure = vec![];
    for sc in schemas {
        schema_ok(sc)?;
        vals.push(format!("({}::text)", quote(sc)));
        closure.push(format!(
            "SELECT oc.tenant_id, oc.ancestor, oc.descendant FROM {sc}.org_closure oc WHERE {}",
            placed("oc", sc)
        ));
    }
    s.push_str(&format!(
        "CREATE VIEW analytics_private.placements AS\n  SELECT * FROM (VALUES {}) p(schema_name);\n",
        vals.join(", ")
    ));
    s.push_str(&format!(
        "CREATE VIEW analytics_private.org_closure_all AS\n  {};\n\n",
        closure.join("\n  UNION ALL\n  ")
    ));
    for m in &cat.metrics {
        s.push_str(&views(cat, m, schemas, mutations)?);
    }
    Ok(s)
}
