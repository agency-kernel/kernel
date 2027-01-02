//! Generic browsing of any exposed entity (back-office lists): free-text search, filters, sort and offset paging
//! restricted to the blueprint's `list` contract, a total under the same access filter, and per-row action flags
//! (`edit` and each command) computed from the caller's policies and the record's lifecycle state. Nothing here
//! knows an entity: names come from the catalog.
use chrono::TimeDelta;
use std::collections::{BTreeMap, BTreeSet};

use kernel_api::{
    ConfigKey, Dir, ListQuery, PortError, PortResult, Reason, Record, RequestCtx, TenantId, Uuid,
    Value,
};

use crate::TenantTx;
use crate::access::Residual;
use crate::catalog::{ShownCol, SqlType, Table};
use crate::filter::{self, Filter, Term, TermOp};
use crate::session::Session;
use crate::{Kernel, KernelError, db, query, text_of};

/// A list request from a generic edge. Field names are checked against the blueprint's `list` contract.
#[derive(Debug, Clone, Default)]
pub struct Browse {
    pub search: Option<String>,
    pub filters: Vec<(String, Value)>,
    /// A typed filter (docs/filters.md), ANDed with `search` and `filters`.
    pub filter: Option<crate::filter::Filter>,
    pub sort: Option<(String, Dir)>,
    pub offset: u32,
    /// Page size; `None`: the declared default. Clamped to the declared maximum (H11).
    pub limit: Option<u32>,
    /// Totals and grouped counts only, no rows.
    pub count_only: bool,
    /// Every matching row up to the declared export cap (`records.export_max_rows`), in the same snapshot as
    /// the total, without per-row flags. `Page.total` above the row count means the export was cut.
    pub export: bool,
    /// Text fields to count by (each must be filterable): one grouped count per field, same filters and access.
    pub group_by: Vec<String>,
    /// Count the distinct values of this field instead of rows, in the total and every group (G-PCA2-7: the people
    /// met in the sessions of a period, per site). Same rule as `group_by`: a filterable text or reference field.
    pub distinct: Option<String>,
    /// Only the caller's own rows (G86 "my profile"): those whose person attribute (`access.self_view` or
    /// `self_update` `by`) is the caller, inside their view; `list.no_self` for an entity without one.
    pub self_only: bool,
    /// Only the rows whose person attribute of this name (an access attribute that is a user) is the caller, inside
    /// their view. Asked by the server's own code, never by a request: the attribute may read an internal field.
    pub own_by: Option<String>,
    /// The rows alone, holding of the columns that cost a read (counts, looked-up fields, labels, internal fields) only
    /// those named here, and no total, permits, tenant fields or create flags. Name every column the filter or the sort
    /// reads too.
    pub only: Option<BTreeSet<String>>,
    /// Read nothing and offer no create (G-PCA-3): a filter on a reference bound to an empty value (a route value
    /// not set yet) must not widen to every row the caller sees.
    pub reads_nothing: bool,
    /// Only the rows meant for the reader (G108, blueprint `list.audience`): `Some(mode)`, the mode asked or none.
    /// `list.no_audience` for an entity without one.
    pub audience: Option<Option<String>>,
    /// Compute this measure over the rows, in all and per `group_by` value (`Page.measured`), with `count_only`.
    pub measure: Option<crate::metrics::Measure>,
    /// The values the matching rows hold in one field, instead of the rows (ADR 039; `offset` and `limit` page them).
    pub values: Option<crate::filter_values::Asked>,
}

#[derive(Debug, Clone, Default)]
pub struct Page {
    pub rows: Vec<Record>,
    /// Rows matching search and filters that the caller may see.
    pub total: i64,
    /// Per row, in `rows` order: `edit` and every command of the entity → may the caller run it on this row now.
    pub permits: Vec<BTreeMap<String, bool>>,
    /// May the caller create a record of this entity at all (policy reachable for some resource).
    pub can_create: bool,
    /// With `create.by_role`: its field and the kinds the caller may create (`can_create`: at least one).
    pub creates: Option<BTreeMap<String, Vec<String>>>,
    /// Per `group_by` field: value → visible rows with that value (KPI cards in one request).
    pub groups: BTreeMap<String, BTreeMap<String, i64>>,
    /// The figures of `Browse.measure` (`None`: not asked, or nothing the caller may read).
    pub measured: Option<crate::metrics::Measured>,
    /// What `values` asked for.
    pub values: crate::filter_values::Values,
}

impl Kernel {
    /// Declared page sizes of lists (default, max), for edges that clamp a client's page size further.
    pub fn list_limits(&self) -> (u32, u32) {
        (self.limits.list.default, self.limits.list.max)
    }

    pub fn table_of(&self, entity: &str) -> PortResult<&Table> {
        Ok(self.exposed(entity)?)
    }

    /// Is `field` an id: of the entity, or (`<reference>.<field>`) of the record one of its references leads to?
    pub fn is_id(&self, entity: &str, field: &str) -> PortResult<bool> {
        let t = self.exposed(entity)?;
        let (t, field) = match field.split_once('.') {
            Some((by, f)) if t.refs.contains_key(by) => (self.internal(&t.refs[by])?, f),
            _ => (t, field),
        };
        Ok(t.column(field)
            .is_some_and(|c| c.ty == crate::catalog::SqlType::Uuid))
    }

    /// The value of a plain `field=text` filter. A field the tenant added is typed later, by its definition, which is
    /// read in the caller's session.
    pub fn filter_value(&self, entity: &str, field: &str, text: &str) -> PortResult<Value> {
        let t = self.exposed(entity)?;
        // As one of a linked record is, by the field it leads to.
        let linked = field
            .split_once('.')
            .is_some_and(|(by, _)| t.refs.contains_key(by));
        if linked || crate::tenant_fields::names_one(t, field) {
            return Ok(Value::Text(text.to_string()));
        }
        self.value_of(entity, field, &serde_json::Value::String(text.to_string()))
    }

    /// Turns a JSON value into a field value using the column type (generic edges).
    pub fn value_of(&self, entity: &str, field: &str, j: &serde_json::Value) -> PortResult<Value> {
        let t = self.exposed(entity)?;
        if field == crate::tenant_fields::PREFIX
            && let Some(x) = crate::tenant_fields::sent_value(t, j)
        {
            return x.map_err(PortError::Invalid);
        }
        // A count (read model) is an int, though not a column.
        let ty = match t.column(field) {
            Some(c) => c.ty,
            None if t.counts.iter().any(|c| c.name == field) => SqlType::Int8,
            // A lookup (G73) reads its field's type, or text (G-PCC-PW1).
            None if let Some(c) = t.lookups.iter().find(|c| c.name == field) => c.ty,
            None => {
                return Err(PortError::Invalid(
                    Reason::new("field.unknown").with("field", field),
                ));
            }
        };
        if j.is_null() {
            return Ok(Value::Null);
        }
        // A decimal's own refusals (x-decimal-field): not a number, or more decimals than its scale (never rounded).
        if let (SqlType::Numeric(scale), Some(s)) = (ty, j.as_str()) {
            use crate::db::numeric::{canonical, reason};
            return canonical(s, scale)
                .map(Value::Decimal)
                .map_err(|e| PortError::Invalid(reason(e, field, scale)));
        }
        crate::filter::typed_value(ty, j)
            .ok_or_else(|| PortError::Invalid(Reason::new("field.wrong_type").with("field", field)))
    }

    /// Operators each filterable or searchable field accepts (served to clients with the list contract).
    pub fn filter_operators(
        &self,
        entity: &str,
    ) -> PortResult<BTreeMap<String, Vec<&'static str>>> {
        let t = self.exposed(entity)?;
        Ok(crate::filter::field_operators(t)
            .into_iter()
            .map(|(f, ops)| (f.to_string(), ops))
            .collect())
    }

    /// Checks a filter against an entity's contract and the declared limits without running it.
    pub fn check_filter(&self, entity: &str, f: &crate::filter::Filter) -> PortResult<()> {
        let t = self.exposed(entity)?;
        crate::filter::check(t, f, &self.limits.filter)?;
        Ok(())
    }

    pub async fn browse(&self, ctx: &RequestCtx, entity: &str, b: Browse) -> PortResult<Page> {
        Ok(self.browse_on(None, ctx, entity, b).await?)
    }

    /// The list, in a session already open (a support read) or in the caller's own.
    pub(crate) async fn browse_on(
        &self,
        on: Option<Session>,
        ctx: &RequestCtx,
        entity: &str,
        b: Browse,
    ) -> Result<Page, KernelError> {
        let t = self.exposed(entity)?;
        let l = &t.list;
        let mut q = ListQuery::default();
        // Plain `field=value` filters are `eq` terms of the same typed filter: one compiler, one contract, and
        // reference values bounded by the target's view like any reference term.
        let mut parts: Vec<Filter> = b
            .filters
            .iter()
            .map(|(f, v)| {
                Filter::Term(Term {
                    field: f.clone(),
                    op: TermOp::Eq(value_json(v)),
                })
            })
            .collect();
        // The search, where a looked-up name is among its fields: terms, read as the list's own lookup is.
        let mut searched: Vec<Filter> = vec![];
        parts.extend(b.filter.clone());
        parts.extend(b.measure.as_ref().and_then(|m| m.filter.clone()));
        if let Some(s) = b.search.filter(|s| !s.trim().is_empty()) {
            if l.search.is_empty() {
                return Err(KernelError::Invalid(
                    Reason::new("list.no_search").with("entity", entity),
                ));
            }
            query::search_words(&s, self.limits.filter.terms)?;
            // So is a field of a related set's rows.
            let through = |f: &String| f.contains('.') || t.lookups.iter().any(|c| f == c.name);
            if l.search.iter().any(through) {
                searched = filter::search_terms(&l.search, &s);
            } else {
                q.search = Some((l.search.clone(), s));
            }
        }
        let sort = b
            .sort
            .or_else(|| l.default_sort.clone().map(|f| (f, Dir::Asc)));
        if let Some((f, d)) = sort {
            if !l.sort.contains(&f) {
                return Err(KernelError::Invalid(
                    Reason::new("list.not_sortable").with("field", f),
                ));
            }
            q = q.order(&f, d);
        }
        // The field a count counts the distinct values of (G-PCA2-7): one the list filters on, a text or an id (a
        // person's id: the people met), never a field the list keeps to itself.
        if let Some(d) = &b.distinct {
            let id_or_text = t
                .column(d)
                .is_some_and(|c| c.ty == SqlType::Text || c.ty == SqlType::Uuid);
            if !l.filter.contains(d) || !id_or_text {
                return Err(KernelError::Invalid(
                    Reason::new("list.not_filterable").with("field", d.as_str()),
                ));
            }
        }
        // Where the pack's contract refuses, the list's with the agency's own filters; everything else, and a figure
        // (ADR 039 decision 5), reads the pack's.
        let find_min = self.limits.filter_values.find_min;
        let refused = |t: &Table| {
            let v = b.values.as_ref().map(|v| v.check(t, find_min));
            v.is_some_and(|r| r.is_err())
                || filter::check_all_own(t, &parts, &self.limits.filter).is_err()
        };
        let mut asked = vec![];
        parts.iter().for_each(|f| filter::fields(f, &mut asked));
        asked.extend(b.values.iter().map(|v| v.field.as_str()));
        let taken = match b.measure.is_none() && refused(t) {
            true => {
                let values = b.values.as_ref().map(|v| v.field.as_str());
                self.as_filtered_for(on.as_ref(), ctx, t, &asked, values)
                    .await?
            }
            false => std::borrow::Cow::Borrowed(t),
        };
        if let Some(v) = &b.values {
            v.check(&taken, find_min)?;
        }
        for g in &b.group_by {
            // A text field, or a reference field (G-PCA2-9: a chart counts by school), whose category is its id.
            if !crate::metrics::groupable(t, g) {
                return Err(KernelError::Invalid(
                    Reason::new("list.not_filterable").with("field", g.as_str()),
                ));
            }
        }
        q.offset = Some(b.offset);
        if b.audience.is_some() && l.audience.is_none() {
            return Err(KernelError::Invalid(
                Reason::new("list.no_audience").with("entity", entity),
            ));
        }
        // A mode asked of an audience without one is refused: it would otherwise be dropped without a word. (A mode
        // outside the options is refused by the filter's own check, filter.not_an_option.)
        if let (Some(Some(_)), Some(a)) = (&b.audience, &l.audience)
            && a.mode.is_none()
        {
            return Err(KernelError::Invalid(
                Reason::new("field.wrong_type").with("field", "audience_mode"),
            ));
        }
        // Checked before any read: a refused filter costs no transaction.
        let plan = filter::check_all_own(&taken, &parts, &self.limits.filter)?;
        let plan = match (
            plan,
            filter::check_search(t, &searched, &self.limits.filter)?,
        ) {
            (Some(p), Some(x)) => Some(filter::Plan::All(vec![p, x])),
            (p, x) => p.or(x),
        };
        let part: Vec<Filter> = b.measure.iter().filter_map(|m| m.part.clone()).collect();
        let part_plan = filter::check_all(t, &part, &self.limits.filter)?;
        let lasts = std::time::Duration::from_millis(self.limits.filter_values.ms.into());
        let turn = match &b.values {
            Some(_) => Some(self.value_reads.take(ctx.tenant, lasts)?),
            None => None,
        };
        let s = match on {
            Some(s) => s,
            None => self.open(ctx, false).await?,
        };
        let r = async {
            // The reader's audience (G108): their own roles, read in this session, and the mode asked.
            let plan = match (&b.audience, &l.audience) {
                (Some(mode), Some(a)) => {
                    let aud = audience_filter(t, a, &s.principal.roles, mode.as_deref());
                    let extra = filter::check_all(t, &[aud], &self.limits.filter)?;
                    match (plan, extra) {
                        (Some(p), Some(x)) => Some(filter::Plan::All(vec![p, x])),
                        (p, x) => p.or(x),
                    }
                }
                _ => plan,
            };
            self.module_gate(&s.tx, ctx.tenant, t).await?;
            let view = self.residual(&s, ctx, t, "view")?;
            // G41: with rows the reader may read as a summary only, the list takes them too, and filters, sorts,
            // searches and groups on summary fields only; or, on another field, leaves those rows out.
            let mut read = Residual::Always;
            if self.read_view(&s, ctx, t)?.summary_only {
                let asked = || {
                    crate::masks::summary_terms(
                        t,
                        &parts,
                        q.search
                            .iter()
                            .flat_map(|(fs, _)| fs.iter().map(String::as_str))
                            .chain(q.order_by.iter().map(|(f, _)| f.as_str()))
                            .chain(b.group_by.iter().map(String::as_str))
                            .chain(b.values.iter().map(|v| v.field.as_str()))
                            .chain(b.measure.iter().flat_map(|m| m.fields())),
                    )?;
                    crate::masks::summary_terms(t, &part, std::iter::empty())?;
                    crate::masks::summary_terms(t, &searched, std::iter::empty())?;
                    Ok::<_, KernelError>(())
                };
                if let Err(e) = asked() {
                    let rv = self.read_view(&s, ctx, t)?;
                    if rv.refuses(t) {
                        return Err(e);
                    }
                    read = rv.full;
                }
            }
            let plan = match plan {
                Some(p) => Some(self.settle_own(&s, ctx, t, p).await?),
                None => None,
            };
            let view = self.summary_rows(&s, ctx, t, view)?;
            let view = if b.self_only {
                crate::self_edit::mine(t, ctx, view)?
            } else {
                view
            };
            let view = match &b.own_by {
                Some(by) => crate::access::own_rows(t, by, ctx.actor, view)?,
                None => view,
            };
            let view = crate::access::both(view, read);
            // Counts of related records, each under the caller's own view of the related table.
            let counts = self.read_counts(&s, ctx, t).await?;
            // Lookups (G73), each under the caller's own view of the looked-up table.
            let lookups = self.read_lookups(&s, ctx, t).await?;
            let masks = self.label_masks(&s, ctx, t)?;
            let (can_create, creates) = match &b.only {
                None => {
                    let (can, creates) = self.create_reachable(&s, ctx, t).await?;
                    (self.creates_as_listed(&s, ctx, t, can)?, creates)
                }
                Some(_) => (false, None),
            };
            let (counts, lookups, masks) = match &b.only {
                Some(only) => only_these(only, counts, lookups, masks),
                None => (counts, lookups, masks),
            };
            if view == Residual::Never {
                return Ok(Page {
                    can_create,
                    creates,
                    ..Page::default()
                });
            }
            // An empty reference filter (G-PCA-3): no rows, no totals, no create, whatever the caller may see.
            if b.reads_nothing {
                return Ok(Page::default());
            }
            let compiled = match plan {
                Some(p) => Some(self.compile_filter(&s, ctx, t, p).await?),
                None => None,
            };
            let f = compiled.as_ref();
            if let Some(m) = &b.measure {
                let part = match part_plan {
                    Some(p) => Some(self.compile_filter(&s, ctx, t, p).await?),
                    None => None,
                };
                // A part among records the caller may never see is not known, which a share of 0 would deny.
                if part.as_ref().is_some_and(filter::Compiled::unseen) {
                    return Ok(Page {
                        can_create,
                        ..Page::default()
                    });
                }
                let run = async |by: Option<&str>| {
                    let built = query::measured(
                        t,
                        ctx.tenant,
                        &q,
                        f,
                        &view,
                        by,
                        &counts,
                        &masks,
                        m,
                        part.as_ref(),
                    )?;
                    s.tx.query(&built).await
                };
                let total = m.figure(&run(None).await?[0], 1);
                let mut groups = BTreeMap::new();
                for g in &b.group_by {
                    let by = run(Some(g))
                        .await?
                        .iter()
                        .map(|r| {
                            let key = r.get::<_, Option<String>>(0).unwrap_or_default();
                            (key, m.figure(r, 1))
                        })
                        .collect();
                    groups.insert(g.clone(), by);
                }
                return Ok(Page {
                    can_create,
                    measured: Some(crate::metrics::Measured { total, groups }),
                    ..Page::default()
                });
            }
            if let Some(v) = &b.values {
                let page = (b.limit, b.offset);
                let values = self
                    .values_in_use(
                        &s,
                        ctx,
                        t,
                        (&q, f, &view),
                        v,
                        page,
                        (&counts, &lookups, &masks),
                    )
                    .await?;
                return Ok(Page {
                    values,
                    ..Page::default()
                });
            }
            let total: i64 = if b.only.is_some() {
                0
            } else {
                s.tx.query(&query::count_list_of(
                    t,
                    ctx.tenant,
                    &q,
                    f,
                    &view,
                    &counts,
                    &masks,
                    b.distinct.as_deref(),
                )?)
                .await?[0]
                    .get(0)
            };
            let mut page = Page {
                total,
                can_create,
                creates,
                ..Page::default()
            };
            for g in &b.group_by {
                let built = query::count_grouped_of(
                    t,
                    ctx.tenant,
                    &q,
                    f,
                    &view,
                    g,
                    &counts,
                    &masks,
                    b.distinct.as_deref(),
                )?;
                let counts =
                    s.tx.query(&built)
                        .await?
                        .iter()
                        .map(|row| {
                            (
                                row.get::<_, Option<String>>(0).unwrap_or_default(),
                                row.get::<_, i64>(1),
                            )
                        })
                        .collect();
                page.groups.insert(g.clone(), counts);
            }
            if b.count_only {
                return Ok(page);
            }
            let limits = if b.export {
                let cap = self.limits.export_rows;
                q.limit = Some(cap);
                query::ListLimits {
                    default: cap,
                    max: cap,
                }
            } else {
                q.limit = b.limit;
                self.limits.list
            };
            let rows =
                s.tx.query(&query::select_list_with(
                    t, ctx.tenant, &q, f, &view, limits, &counts, &masks, &lookups,
                )?)
                .await?;
            page.rows = rows
                .iter()
                .map(|row| decode_row(t, row, &counts, &lookups))
                .collect::<Result<_, KernelError>>()?;
            if b.only.is_some() {
                return Ok(page);
            }
            self.with_tenant_fields(&s, ctx, t, &mut page.rows).await?;
            if !b.export {
                page.permits = self.permits_of(&s, ctx, t, &page.rows).await?;
            }
            Ok(page)
        }
        .await;
        let r = self.finish(s, r).await;
        if let Some(turn) = turn {
            turn.over();
        }
        r
    }
}

/// The columns that cost a read, narrowed to those of `only`; a label or an internal field outside it reads as hidden.
fn only_these<'a>(
    only: &BTreeSet<String>,
    mut counts: Vec<query::Count<'a>>,
    mut lookups: Vec<query::Lookup<'a>>,
    mut masks: Vec<query::LabelMask<'a>>,
) -> (
    Vec<query::Count<'a>>,
    Vec<query::Lookup<'a>>,
    Vec<query::LabelMask<'a>>,
) {
    counts.retain(|c| only.contains(c.name));
    lookups.retain(|k| only.contains(k.name));
    for m in masks.iter_mut().filter(|m| !only.contains(m.column)) {
        m.view = Residual::Never;
    }
    (counts, lookups, masks)
}

/// A list row: the table's own columns, then the read model's counts and lookups in the order `select_list_with`
/// put them.
fn decode_row(
    t: &Table,
    row: &tokio_postgres::Row,
    counts: &[query::Count],
    lookups: &[query::Lookup],
) -> Result<Record, KernelError> {
    let mut r = db::decode(t, row)?;
    let base = t.columns.len();
    for (i, c) in counts.iter().enumerate() {
        // A ratio or an age may read null (no denominator, no date).
        let v = row.get::<_, Option<i64>>(base + i);
        r.insert(c.name.to_string(), v.map_or(Value::Null, Value::Int));
    }
    let base = base + counts.len();
    for (i, c) in lookups.iter().enumerate() {
        // List labels (G-PCA-6) read `[{id, label}, ...]` (jsonb); a lookup its field's type, or text (G-PCC-PW1).
        r.insert(c.name.to_string(), crate::db::value(row, base + i, c.ty)?);
    }
    Ok(r)
}

impl Kernel {
    /// The caller's view of the rows of `table` a count reads, as that table's own list has it; none with its module off.
    async fn counted_view(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        table: &Table,
    ) -> Result<Residual, KernelError> {
        if !self.module_on(&s.tx, ctx.tenant, table).await? {
            return Ok(Residual::Never);
        }
        self.on_lists(s, table, self.residual(s, ctx, table, "view")?)
    }
    /// One record as the list reads it (G-PCA-2): the record read (`s_get_in`: module gate, view, masks and, with
    /// `own`, only the caller's own record, G86), plus the read model's counts and lookups, each under the caller's
    /// own view of the related table, through the same query as a list row (`select_list_with` narrowed to the id).
    /// The detail read of the generic edge; the module port's `get` stays the stored fields only.
    pub async fn read_detail(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        id: kernel_api::RecordId,
        own: bool,
    ) -> PortResult<Record> {
        let s = self.open(ctx, false).await?;
        let r = self.s_detail(&s, ctx, entity, id, own).await;
        Ok(self.finish(s, r).await?)
    }

    /// [`Kernel::read_detail`] in the caller's session.
    pub(crate) async fn s_detail(
        &self,
        s: &crate::Session,
        ctx: &RequestCtx,
        entity: &str,
        id: kernel_api::RecordId,
        own: bool,
    ) -> Result<Record, KernelError> {
        let mut rec = self.s_get_in(s, ctx, entity, id, own).await?;
        let t = self.exposed(entity)?;
        self.with_tenant_fields(s, ctx, t, std::slice::from_mut(&mut rec))
            .await?;
        if t.counts.is_empty() && t.lookups.is_empty() {
            return Ok(rec);
        }
        let counts = self.read_counts(s, ctx, t).await?;
        let lookups = self.read_lookups(s, ctx, t).await?;
        let masks = self.label_masks(s, ctx, t)?;
        let q = ListQuery {
            filters: vec![kernel_api::FieldFilter {
                field: t.id_column.to_string(),
                op: kernel_api::Op::Eq,
                value: Value::Uuid(id.0),
            }],
            limit: Some(1),
            ..ListQuery::default()
        };
        // The row read again under the same view, in the same transaction: only its read-model columns are kept.
        let within = self.residual(s, ctx, t, "view")?;
        let within = self.summary_rows(s, ctx, t, within)?;
        let rows =
            s.tx.query(&query::select_list_with(
                t,
                ctx.tenant,
                &q,
                None,
                &within,
                self.limits.list,
                &counts,
                &masks,
                &lookups,
            )?)
            .await?;
        let row = rows.first().ok_or(KernelError::NotFound)?;
        let mut full = decode_row(t, row, &counts, &lookups)?;
        for name in counts
            .iter()
            .map(|c| c.name)
            .chain(lookups.iter().map(|k| k.name))
        {
            if let Some(v) = full.remove(name) {
                rec.insert(name.to_string(), v);
            }
        }
        Ok(rec)
    }
}

impl Kernel {
    /// The columns of `t` that name the reader for a lookup's `shown_to`, each with whom it must hold: the reader in the
    /// role it asks for, or a child that role of theirs lists. None for whoever may create rows of `t`: they choose the
    /// people on it, so they would read anyone's name by naming themselves beside them.
    /// The agency's settings may close an entry or bound it in time.
    async fn named(
        &self,
        s: &crate::Session,
        ctx: &RequestCtx,
        t: &Table,
        shown_to: &[ShownCol],
    ) -> Result<Vec<query::Named>, KernelError> {
        let mut out = vec![];
        // What is shown to one reader by name is theirs, not for a member who looks with their yes (kernel `assisted`); and
        // a look's "may not create" says nothing about the person.
        if s.look.is_some() {
            return Ok(out);
        }
        if shown_to.is_empty() || !matches!(self.residual(s, ctx, t, "create")?, Residual::Never) {
            return Ok(out);
        }
        let now = self.clock.now(ctx.tenant);
        for c in shown_to {
            let ids = match c.guardian {
                true => s.principal.children_of(&c.role).to_vec(),
                false if s.principal.roles.contains(&c.role) => vec![ctx.actor.0],
                false => vec![],
            };
            if ids.is_empty() {
                continue;
            }
            if let Some((key, value)) = &c.setting {
                let list = self.setting_in_str(&s.tx, ctx.tenant, key).await?;
                let on = (list.as_array()).is_some_and(|l| l.iter().any(|v| v == value.as_str()));
                if !on {
                    continue;
                }
            }
            let number = async |key: &str| -> Result<i64, KernelError> {
                let v = self.setting_in_str(&s.tx, ctx.tenant, key).await?;
                v.as_i64()
                    .ok_or_else(|| KernelError::Config(format!("{key} is no number")))
            };
            let from = match &c.from {
                Some((col, key)) => Some((*col, now + TimeDelta::hours(number(key).await?))),
                None => None,
            };
            let until = match &c.until {
                Some((col, key)) => match number(key).await? {
                    n if n < 0 => None,
                    n => Some((*col, now - TimeDelta::days(n))),
                },
                None => None,
            };
            out.push(query::Named {
                column: c.column,
                ids,
                from,
                until,
                over: c.over.clone(),
            });
        }
        Ok(out)
    }
}

/// The audience terms (G108): `roles` empty or holding one of `roles` (only the declared options among them: a role
/// the list does not name matches nothing more), and with `mode`, `mode` empty or that mode.
fn audience_filter(
    t: &Table,
    a: &manifest::AudienceDecl,
    roles: &[String],
    mode: Option<&str>,
) -> Filter {
    let term = |field: &str, op: TermOp| {
        Filter::Term(Term {
            field: field.to_string(),
            op,
        })
    };
    let mut all = vec![];
    if let Some(f) = &a.roles {
        let mut any = vec![term(f, TermOp::IsEmpty)];
        let declared = t.rules.get(f.as_str()).map(|r| &r.options);
        let held: Vec<serde_json::Value> = roles
            .iter()
            .filter(|r| declared.is_some_and(|o| o.contains(r)))
            .map(|r| serde_json::json!(r))
            .collect();
        if !held.is_empty() {
            any.push(term(f, TermOp::ContainsAny(held)));
        }
        all.push(Filter::Any(any));
    }
    if let (Some(f), Some(m)) = (&a.mode, mode) {
        all.push(Filter::Any(vec![
            term(f, TermOp::IsEmpty),
            term(f, TermOp::Eq(serde_json::json!(m))),
        ]));
    }
    Filter::All(all)
}

/// The tenant's calendar for relative filter spans.
const TIME_ZONE: ConfigKey = ConfigKey("tenant.time_zone");
const WEEK_STARTS_ON: ConfigKey = ConfigKey("tenant.week_starts_on");

impl Kernel {
    /// The tenant's calendar now (zone and week start, both validated when set).
    pub(crate) async fn calendar(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
    ) -> Result<filter::Calendar, KernelError> {
        let text = |v: serde_json::Value, key: ConfigKey| {
            v.as_str().map(str::to_string).ok_or_else(|| {
                KernelError::Invalid(Reason::new("config.bad_value").with("key", key.0))
            })
        };
        let zone = text(self.setting_in(tx, tenant, TIME_ZONE).await?, TIME_ZONE)?;
        let week = text(
            self.setting_in(tx, tenant, WEEK_STARTS_ON).await?,
            WEEK_STARTS_ON,
        )?;
        Ok(filter::Calendar {
            now: self.clock.now(tenant),
            zone: zone.parse().map_err(|_| {
                KernelError::Invalid(
                    Reason::new("config.unknown_time_zone").with("key", TIME_ZONE.0),
                )
            })?,
            week_start: week.parse().map_err(|_| {
                KernelError::Invalid(Reason::new("config.bad_value").with("key", WEEK_STARTS_ON.0))
            })?,
            spans: Default::default(),
        })
    }

    /// The relative spans a filter may name: the fixed ones, then those the pack's calendar gives.
    pub fn filter_spans(&self) -> Vec<&'static str> {
        let own = self.config.as_ref().and_then(|c| c.calendar.as_ref());
        let named = manifest::CALENDAR_SPANS
            .into_iter()
            .filter(|s| own.is_some_and(|(_, c)| c.spans.contains_key(*s)));
        filter::SPANS.into_iter().chain(named).collect()
    }

    /// The days of each span of the agency's calendar that hold `today` (none for a tenant with the module off).
    async fn calendar_spans(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        today: chrono::NaiveDate,
    ) -> Result<[Option<(chrono::NaiveDate, chrono::NaiveDate)>; 2], KernelError> {
        let mut out = [None; 2];
        let Some((table, decl)) = self.config.as_ref().and_then(|c| c.calendar.as_ref()) else {
            return Ok(out);
        };
        let t = self.internal(table)?;
        if !self.module_on(tx, tenant, t).await? {
            return Ok(out);
        }
        for (i, span) in manifest::CALENDAR_SPANS.iter().enumerate() {
            let Some(of) = decl.spans.get(*span) else {
                continue;
            };
            let rows = tx
                .query(&query::calendar_span(t, tenant, decl, of, today)?)
                .await?;
            out[i] = rows
                .first()
                .and_then(|r| Some((r.get(0), r.get::<_, chrono::NaiveDate>(1).succ_opt()?)));
        }
        Ok(out)
    }

    /// A checked filter with the caller's view residual of every reference target (as `ref:` writes check them)
    /// and, for relative periods, the tenant's calendar, all read in the request's transaction.
    /// The read-model counts of `t` as `ctx` reads them: each under the caller's own view of the counted table, and
    /// counting nothing for a tenant with the counted table's module off (C118: a platform entity may count a
    /// module's entity, gated here). One place for the list's columns and the filters on them.
    pub(crate) async fn read_counts<'a>(
        &'a self,
        s: &crate::Session,
        ctx: &RequestCtx,
        t: &'a Table,
    ) -> Result<Vec<query::Count<'a>>, KernelError> {
        let mut counts: Vec<query::Count<'a>> = vec![];
        // The tenant's today, for ages and for what is still to come (read once).
        let dated = |c: &crate::catalog::CountCol| {
            c.from_today.is_some()
                || c.in_span.is_some()
                || c.meets.is_some()
                || matches!(c.measure, crate::catalog::Measure::MonthsSince { .. })
        };
        let cal = match t.counts.iter().any(dated) {
            true => Some(self.calendar(&s.tx, ctx.tenant).await?),
            false => None,
        };
        let today = cal.as_ref().map(|c| c.today());
        let start = cal
            .as_ref()
            .and_then(|c| crate::filter::local_midnight(c.zone, c.today()));
        let spans = match (&today, t.counts.iter().any(|c| c.in_span.is_some())) {
            (Some(day), true) => self.calendar_spans(&s.tx, ctx.tenant, *day).await?,
            _ => [None; 2],
        };
        let days = |at: usize| -> Option<query::Days> {
            let (from, to) = spans.get(at).copied().flatten()?;
            let zone = cal.as_ref()?.zone;
            let first = |d| Some((d, crate::filter::local_midnight(zone, d)?));
            Some(query::Days {
                from: first(from)?,
                to: first(to)?,
            })
        };
        for c in &t.counts {
            use crate::catalog::Measure as M;
            let measure = match &c.measure {
                M::Rows => query::Measure::Rows,
                M::SumMinutes { from, to } => query::Measure::SumMinutes { from, to },
                M::SumOf { of } => query::Measure::SumOf { of },
                M::Distinct { of, with } => query::Measure::Distinct { of, with },
                M::DaysToFirst { from, to } => query::Measure::DaysToFirst { from, to },
                // Ratios come after the counts they read (catalog order).
                M::Ratio { of, over } => {
                    let find = |n: &str| {
                        counts.iter().find(|x| x.name == n).cloned().ok_or_else(|| {
                            KernelError::Config(format!("ratio {}: no count {n}", c.name))
                        })
                    };
                    query::Measure::Ratio(Box::new(find(of)?), Box::new(find(over)?))
                }
                // Fills too (catalog order).
                M::Fill {
                    of,
                    over,
                    room,
                    over_default,
                } => {
                    let find = |n: &str| {
                        counts
                            .iter()
                            .find(|x| x.name == n)
                            .cloned()
                            .map(Box::new)
                            .ok_or_else(|| {
                                KernelError::Config(format!("fill {}: no count {n}", c.name))
                            })
                    };
                    query::Measure::Fill {
                        of: find(of)?,
                        over: find(over)?,
                        room: room.map(find).transpose()?,
                        over_default: *over_default,
                    }
                }
                M::MonthsSince { of } => query::Measure::MonthsSince {
                    of,
                    today: today.ok_or_else(|| KernelError::Config("no today".into()))?,
                },
            };
            let rel = self.exposed(c.table)?;
            let view = if self.module_on(&s.tx, ctx.tenant, rel).await? {
                self.residual(s, ctx, rel, "view")?
            } else {
                Residual::Never
            };
            // No pack counts such records today, so no test covers this line; the lookup's call below has its own.
            let view = self.on_lists(s, rel, view)?;
            // The record a row belongs to, under the caller's own view, and none with its module off.
            let belongs_to = match &c.belongs_to {
                None => None,
                Some(w) => {
                    let of = self.exposed(w.table)?;
                    let view = if self.module_on(&s.tx, ctx.tenant, of).await? {
                        self.residual(s, ctx, of, "view")?
                    } else {
                        Residual::Never
                    };
                    let view = self.on_lists(s, of, view)?;
                    Some(query::BelongsTo {
                        table: of,
                        on: w.on,
                        where_in: &w.where_in,
                        view,
                    })
                }
            };
            // Through a list (G24): the list's rows are read under the caller's own view too.
            let through = match &c.through {
                None => None,
                Some(th) => {
                    let via = self.exposed(th.table)?;
                    let view = if self.module_on(&s.tx, ctx.tenant, via).await? {
                        self.residual(s, ctx, via, "view")?
                    } else {
                        Residual::Never
                    };
                    Some(query::Through {
                        table: via,
                        by: th.by,
                        list: th.list,
                        view,
                    })
                }
            };
            // The windows, and the people's own records, under the caller's own view, as their lists would read them.
            let meets = match &c.meets {
                None => None,
                Some(of) => Some(query::Meets {
                    table: self.exposed(of.table)?,
                    of,
                    view: self.counted_view(s, ctx, self.exposed(of.table)?).await?,
                    person: match &of.person {
                        None => None,
                        Some(p) => {
                            let table = self.exposed(p.table)?;
                            Some((table, self.counted_view(s, ctx, table).await?))
                        }
                    },
                    today: today.ok_or_else(|| KernelError::Config("no today".into()))?,
                }),
            };
            counts.push(query::Count {
                name: c.name,
                table: rel,
                by: c.by,
                on: c.on,
                where_in: &c.where_in,
                from: match c.from_today {
                    None => None,
                    Some(f) => Some((
                        f,
                        today.ok_or_else(|| KernelError::Config("no today".into()))?,
                        start.ok_or_else(|| KernelError::Config("no today".into()))?,
                    )),
                },
                in_span: c.in_span.map(|(f, at)| (f, days(at))),
                within: c.within,
                at_least: &c.at_least,
                meets,
                view,
                belongs_to,
                through,
                measure,
            });
        }
        Ok(counts)
    }

    /// The read-model lookups of `t` as `ctx` reads them (G73): each under the caller's own view of the looked-up
    /// table, and null for a tenant with that table's module off (as counts are gated).
    pub(crate) async fn read_lookups<'a>(
        &'a self,
        s: &crate::Session,
        ctx: &RequestCtx,
        t: &'a Table,
    ) -> Result<Vec<query::Lookup<'a>>, KernelError> {
        let mut out = vec![];
        for k in &t.lookups {
            let target = self.exposed(k.table)?;
            let module_on = self.module_on(&s.tx, ctx.tenant, target).await?;
            let view = match module_on {
                // A look names nothing of a table it does not show, not even through a `read: kernel` lookup.
                true if !s.within_look(target.name, "view") => Residual::Never,
                // G-PCB-15: a `read: kernel` lookup shows the target's display to whoever reads this row (the
                // display is the target's summary, checked at load).
                true if k.kernel => Residual::Always,
                true => self.residual(s, ctx, target, "view")?,
                false => Residual::Never,
            };
            let view = self.on_lists(s, target, view)?;
            // G41: a lookup shows the target's display, or its named `field` (G130): wherever the target reads as a
            // summary, only if what it shows is in the summary.
            let view = if module_on && crate::masks::summary_shows(target, k.field) {
                self.summary_rows(s, ctx, target, view)?
            } else {
                view
            };
            // A shared field shows to the people the row names, by its person's consent: the reader's own view of the
            // target opens nothing here.
            let view = match k.shared {
                Some(_) => Residual::Never,
                None => view,
            };
            out.push(query::Lookup {
                name: k.name,
                table: target,
                by: k.by,
                on: k.on,
                field: k.field,
                ty: k.ty,
                view,
                named: match module_on {
                    true => self.named(s, ctx, t, &k.shown_to).await?,
                    false => vec![],
                },
                shared: k.shared.as_ref(),
                list: k.list,
                // As staff read the field on the person's own record: `view_internal`, or `view_contact` for a contact
                // field (k-read-scopes); never the person's own view or a guardian's (G-PCW-8).
                internal: match (k.internal, k.field) {
                    (true, Some(f)) if module_on => {
                        Some(self.internal_views(s, ctx, target)?.as_staff(target, f))
                    }
                    (true, _) => Some(Residual::Never),
                    (false, _) => None,
                },
            });
        }
        Ok(out)
    }

    pub(crate) async fn compile_filter<'a>(
        &'a self,
        s: &crate::Session,
        ctx: &RequestCtx,
        t: &'a Table,
        plan: crate::filter::Plan,
    ) -> Result<crate::filter::Compiled<'a>, KernelError> {
        let mut names = vec![];
        plan.targets(&mut names);
        let mut targets = BTreeMap::new();
        for n in names {
            let tt = self.internal(&n)?;
            let view = if tt.exposed {
                self.residual(s, ctx, tt, "view")?
            } else {
                Residual::Always
            };
            targets.insert(n, (tt, view));
        }
        // `exists` terms (G-PCW-18) render under the caller's own view of each child table, exposed or not, gated as
        // counts and lookups are: nothing for a tenant with the child's module off, and the child's list readers
        // (`access.readers`) applied, so a set never answers what a list would not show.
        let mut children = vec![];
        plan.related(t, &mut children);
        let mut related = BTreeMap::new();
        let mut named = vec![];
        plan.related_lookups(t, &mut named);
        let mut related_lookups = BTreeMap::new();
        for n in children {
            let ct = self.internal(n)?;
            if named.contains(&n) {
                related_lookups.insert(n, self.read_lookups(s, ctx, ct).await?);
            }
            let view = if self.module_on(&s.tx, ctx.tenant, ct).await? {
                self.residual(s, ctx, ct, "view")?
            } else {
                Residual::Never
            };
            related.insert(n, self.on_lists(s, ct, view)?);
        }
        let calendar = if plan.has_relative() {
            let mut cal = self.calendar(&s.tx, ctx.tenant).await?;
            if plan.has_calendar() {
                cal.spans = self.calendar_spans(&s.tx, ctx.tenant, cal.today()).await?;
            }
            Some(cal)
        } else {
            None
        };
        // Terms on internal fields match only where the caller may `view_internal` (a table without any: always).
        let internal_view = if t.internal.is_empty() {
            Residual::Always
        } else {
            self.residual(s, ctx, t, "view_internal")?
        };
        let self_view = match (&t.self_view, self.self_mask(s, ctx, t)?) {
            (Some((_, fields)), Some(m)) => Some((fields.as_slice(), m)),
            _ => None,
        };
        let counts = if plan.reads_counts() {
            self.read_counts(s, ctx, t).await?
        } else {
            vec![]
        };
        // Terms on a lookup (G-PCC-PW1) render the list's own lookup, under the reader's view of its target.
        let lookups = if plan.reads_lookups() {
            self.read_lookups(s, ctx, t).await?
        } else {
            vec![]
        };
        let mut hops = vec![];
        plan.linked(&mut hops);
        let mut linked = vec![];
        for l in hops {
            let far = self.exposed(&l.target)?;
            let view = self.residual(s, ctx, far, "view")?;
            let on = Box::pin(self.compile_filter(s, ctx, far, l.term.clone())).await?;
            linked.push((l, view, on));
        }
        Ok(crate::filter::Compiled {
            linked,
            plan,
            outer: t,
            counts,
            lookups,
            targets,
            calendar,
            internal_view,
            self_view,
            related,
            related_lookups,
        })
    }

    /// The records of `ids` the caller sees, read exactly like [`Records::get`] (module wall, view rule, label
    /// masks) in one read-only session: one per visible id (an id given twice comes back once), in no particular
    /// order. An id the caller may not see and an id that does not exist are both simply absent.
    pub async fn records_by_ids(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        ids: &[Uuid],
    ) -> PortResult<Vec<Record>> {
        let t = self.exposed(entity)?;
        if ids.is_empty() {
            return Ok(vec![]);
        }
        let s = self.open(ctx, false).await?;
        let r = async {
            self.module_gate(&s.tx, ctx.tenant, t).await?;
            // As `get`: the module wall above, then the caller's view rule and label masks on every row.
            let view = self.residual(&s, ctx, t, "view")?;
            if view == Residual::Never {
                return Ok(vec![]);
            }
            let masks = self.label_masks(&s, ctx, t)?;
            // Each id once (a duplicate split across pages would come back twice), then at most a list page of ids
            // per query (H11): a longer list is read in pages, in the same session.
            let mut seen = std::collections::HashSet::new();
            let ids: Vec<Uuid> = ids.iter().copied().filter(|u| seen.insert(*u)).collect();
            let page = usize::try_from(self.limits.list.max).unwrap_or(1).max(1);
            let mut out = vec![];
            for ids in ids.chunks(page) {
                // Cannot fire while the paging above holds: it makes the paging observable, so the paging mutation
                // (`records-by-ids-paged`, one query over every id) fails the long-list test instead of passing.
                if ids.len() > page {
                    return Err(KernelError::Config(format!(
                        "records_by_ids: {} ids in one query, more than a list page ({page})",
                        ids.len()
                    )));
                }
                for row in
                    s.tx.query(&query::select_by_ids_masked(
                        t, ctx.tenant, ids, &view, &masks,
                    )?)
                    .await?
                {
                    out.push(crate::db::decode(t, &row)?);
                }
            }
            Ok(out)
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// May the caller create a record of `t` at all: the policy reaches some resource and, ADR 004 field masks, a
    /// create (which writes every column) on a table with a unique index naming an internal field needs
    /// `view_internal` on every row. One answer for a list's `can_create` and for [`Kernel::may_create`].
    async fn create_reachable(
        &self,
        s: &crate::Session,
        ctx: &RequestCtx,
        t: &Table,
    ) -> Result<(bool, Option<BTreeMap<String, Vec<String>>>), KernelError> {
        let kinds = self.creatable_kinds(s, ctx, t).await?;
        let some = match &kinds {
            Some(k) => k.values().any(|v| !v.is_empty()),
            None => self.residual(s, ctx, t, "create")? != Residual::Never,
        };
        let whole = crate::masks::unique_internal_columns(t).is_empty()
            || self.internal_everywhere(s, ctx, t)?;
        Ok((some && whole, kinds))
    }

    /// Whether the policies let the caller create records of `entity`, whatever the agency's lists of who does it
    /// (`access.doers`) say: who is staff of it, for a right that is no create.
    pub async fn may_create_by_policy(&self, ctx: &RequestCtx, entity: &str) -> PortResult<bool> {
        let t = self.exposed(entity)?;
        let s = self.open(ctx, false).await?;
        let r = async {
            self.module_gate(&s.tx, ctx.tenant, t).await?;
            Ok(self.create_reachable(&s, ctx, t).await?.0)
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// May the caller create a record of `entity` at all (the policy reaches some resource): the same answer as a
    /// list's `can_create` (`create_reachable`), without reading any row.
    pub async fn may_create(&self, ctx: &RequestCtx, entity: &str) -> PortResult<bool> {
        let t = self.exposed(entity)?;
        let s = self.open(ctx, false).await?;
        let r = async {
            self.module_gate(&s.tx, ctx.tenant, t).await?;
            let some = self.create_reachable(&s, ctx, t).await?.0;
            self.creates_as_listed(&s, ctx, t, some)
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// Action flags of visible records of one entity (rows a module route listed), computed exactly like a list
    /// row's, in one read-only session: one answer per row, in `rows` order.
    pub async fn records_permits(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        rows: &[Record],
    ) -> PortResult<Vec<BTreeMap<String, bool>>> {
        let t = self.exposed(entity)?;
        if rows.is_empty() {
            return Ok(vec![]);
        }
        let s = self.open(ctx, false).await?;
        let r = async {
            self.module_gate(&s.tx, ctx.tenant, t).await?;
            let out = self.permits_of(&s, ctx, t, rows).await?;
            if out.len() != rows.len() {
                return Err(KernelError::Config(format!(
                    "{entity}: a row without its id"
                )));
            }
            Ok(out)
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// Whether the caller may change `field` of each of `rows`, visible records of `entity`, by an act the agency lists
    /// their role for or by a plain edit (`access.doers`): one answer per row. As the flags, on where the write decides.
    pub async fn records_may_change(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        rows: &[Record],
        field: &str,
    ) -> PortResult<Vec<bool>> {
        let t = self.exposed(entity)?;
        if rows.is_empty() {
            return Ok(vec![]);
        }
        let s = self.open(ctx, false).await?;
        let r = async {
            self.module_gate(&s.tx, ctx.tenant, t).await?;
            let id = |r: &Record| match r.get(t.id_column) {
                Some(Value::Uuid(u)) => Some(*u),
                _ => None,
            };
            let ids: Vec<Uuid> = rows.iter().filter_map(id).collect();
            let sets = BTreeSet::from([field]);
            let mut by_kind: BTreeMap<Option<String>, BTreeSet<Uuid>> = BTreeMap::new();
            let mut out = vec![];
            for row in rows {
                let kind = t.doers.as_ref().and_then(|d| d.kind(row));
                if !by_kind.contains_key(&kind) {
                    let act = crate::doers::Act::Update(&sets);
                    let edit = self.edit_residual(&s, ctx, t, act, row)?;
                    let by =
                        (t.doers.as_ref()).map_or_else(Default::default, |d| d.of_fields(&sets));
                    let edit = self.done_by_listed(&s, ctx, t, ("edit", &by), row, edit)?;
                    let on = Self::ids_allowed(&s, ctx, t, &ids, &edit).await?;
                    by_kind.insert(kind.clone(), on);
                }
                let on = id(row).is_some_and(|id| by_kind[&kind].contains(&id));
                let mut rel = RowRelations::default();
                out.push(on && self.update_ok(&s, ctx, t, row, &mut rel).await?);
            }
            Ok(out)
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// Action flags of one visible record (detail views), computed exactly like a list row's.
    pub async fn record_permits(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        row: &Record,
    ) -> PortResult<BTreeMap<String, bool>> {
        let t = self.exposed(entity)?;
        let s = self.open(ctx, false).await?;
        let r = async {
            self.module_gate(&s.tx, ctx.tenant, t).await?;
            Ok(self
                .permits_of(&s, ctx, t, std::slice::from_ref(row))
                .await?
                .pop()
                .unwrap_or_default())
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// Those of `ids` that `r` allows.
    pub(crate) async fn ids_allowed(
        s: &crate::Session,
        ctx: &RequestCtx,
        t: &Table,
        ids: &[Uuid],
        r: &Residual,
    ) -> Result<BTreeSet<Uuid>, KernelError> {
        Ok(match r {
            Residual::Never => BTreeSet::new(),
            Residual::Always => ids.iter().copied().collect(),
            Residual::Conditional(_) => {
                s.tx.query(&query::ids_matching(t, ctx.tenant, ids, r)?)
                    .await?
                    .iter()
                    .map(|row| row.get::<_, Uuid>(0))
                    .collect()
            }
        })
    }

    /// Of `editable`, the rows still in the caller's reach after each command that gives them to somebody else: one that
    /// sets, from a required input, an optional reference the access policies read. Nobody moves a record out of their
    /// own reach (`apply`), so the flag of such a command is off where only that reference lets the caller in.
    /// Asked as if the reference were empty, which fits a person; a command giving a record another optional school would
    /// show its flag off to staff of both schools, though the write is allowed.
    async fn kept_when_given(
        &self,
        s: &crate::Session,
        ctx: &RequestCtx,
        t: &Table,
        editable: &BTreeSet<Uuid>,
        edit: &Residual,
    ) -> Result<BTreeMap<String, BTreeSet<Uuid>>, KernelError> {
        let mut out = BTreeMap::new();
        let Some(map) = t.access.as_ref().filter(|_| !editable.is_empty()) else {
            return Ok(out);
        };
        let reads = |f: &str| {
            let a = map.attrs.values().find(|a| a.column == f);
            a.is_some_and(|a| a.nullable && a.ent_type.is_some() && a.people.is_none())
        };
        for (name, c) in &t.commands {
            let given = |src: &str| {
                let i = src.trim().strip_prefix("inputs.");
                i.is_some_and(|i| c.inputs.iter().any(|x| x.required && x.name == i))
            };
            let Some((f, _)) = c.set.iter().find(|(f, src)| reads(f) && given(src)) else {
                continue;
            };
            let after = edit.clone().and(self.residual(s, ctx, t, "view")?);
            let ids: Vec<Uuid> = editable.iter().copied().collect();
            let kept = match &after {
                Residual::Never => BTreeSet::new(),
                Residual::Always => editable.clone(),
                Residual::Conditional(_) => {
                    let q = query::ids_matching_without(t, ctx.tenant, &ids, &after, f)?;
                    let rows = s.tx.query(&q).await?;
                    rows.iter().map(|row| row.get::<_, Uuid>(0)).collect()
                }
            };
            out.insert(name.clone(), kept);
        }
        Ok(out)
    }

    /// Per row: `edit` and each command → may the caller run it now. Mirrors the write path's checks: edit
    /// access (one query for all rows), a read-only state (no `edit`), the command's states and causes, a
    /// subject-only command only for the subject acting as themself on their own record, and (GA5, P7) the field
    /// locks and command guards the write would meet on this row: `edit` is off when every field an update may
    /// write is locked, a command is off when a lock covers what it changes or a guard that reads no `inputs`
    /// fails. Guards over `inputs` depend on what the caller will send and are left to the write.
    async fn permits_of(
        &self,
        s: &crate::Session,
        ctx: &RequestCtx,
        t: &Table,
        rows: &[Record],
    ) -> Result<Vec<BTreeMap<String, bool>>, KernelError> {
        let edit = self.residual(s, ctx, t, "edit")?;
        let ids: Vec<Uuid> = rows
            .iter()
            .filter_map(|r| match r.get(t.id_column) {
                Some(Value::Uuid(u)) => Some(*u),
                _ => None,
            })
            .collect();
        let editable = Self::ids_allowed(s, ctx, t, &ids, &edit).await?;
        // ADR 004 field masks: a write that sets or checks a field the caller may not see on the row is refused
        // (`field.hidden`) whatever the field holds, so its flag is false there, the same for every value.
        let shown = self.internal_shown_of(s, ctx, t, &ids).await?;
        let edit_hidden = !self
            .dependent_reads(t, &crate::masks::update_writes(t))?
            .is_empty()
            || !crate::masks::update_touches(t, &Record::new()).is_empty();
        // A write of a column of a unique index naming an internal field is refused for a caller who may not
        // `view_internal` every row (the same on every row): `edit` is off when every field an update may write is
        // such a column, a command's flag when it writes one.
        let unique_off: BTreeSet<&str> = if self.internal_everywhere(s, ctx, t)? {
            BTreeSet::new()
        } else {
            crate::masks::unique_internal_columns(t)
        };
        let edit_unique = t
            .update_fields
            .as_ref()
            .is_some_and(|fs| !fs.is_empty() && fs.iter().all(|f| unique_off.contains(f.as_str())));
        // G6 self edit: the rows whose own person (the caller, acting as themself) may set the `self_update` fields
        // outside `until`; and `self_answers`, those of `until` the agency opens, until the row's `until.set` is set
        // (none open: no row).
        let until = t.self_update_until.as_ref();
        let (self_ok, answers_ok): (BTreeSet<Uuid>, BTreeSet<Uuid>) = match &t.self_update {
            Some((_, fields)) => {
                let always = fields
                    .iter()
                    .filter(|f| until.is_none_or(|u| !u.fields.contains(f)));
                let answers = self.open_answers(s, ctx, t).await?;
                let mut out = [BTreeSet::new(), BTreeSet::new()];
                for (i, set) in [always.copied().collect::<Vec<_>>(), answers]
                    .into_iter()
                    .enumerate()
                {
                    let own: Record = set.iter().map(|f| (f.to_string(), Value::Null)).collect();
                    let own = self
                        .update_residual(
                            s,
                            ctx,
                            t,
                            &own,
                            crate::self_edit::SelfWrite::Plain {
                                cleared: &[],
                                outgrown: &[],
                            },
                            Residual::Never,
                        )
                        .await?;
                    out[i] = Self::ids_allowed(s, ctx, t, &ids, &own).await?;
                }
                let [a, b] = out;
                (a, b)
            }
            None => (BTreeSet::new(), BTreeSet::new()),
        };
        // f-guardian-child: the rows whose person's guardian may set the `guardian_update` fields.
        let guardian_ok = self
            .own_update_rows(s, ctx, t, &ids, t.guardian_update.as_ref())
            .await?;
        let cause = crate::cause_name(ctx.cause);
        let kept = self.kept_when_given(s, ctx, t, &editable, &edit).await?;
        let offsets = self.instant_offsets(s, ctx, t, t.commands.values()).await?;
        let mut out = Vec::with_capacity(rows.len());
        // What each form requires is a setting of the agency: read once for the page.
        let mut asked = crate::command::Asked::new();
        // The rows each list of roles (`roles_key`) lets the caller run a command on, read once for the page too.
        let mut by_list: BTreeMap<&str, BTreeSet<Uuid>> = BTreeMap::new();
        // ... and those each list of `access.doers` lets them, per kind of record.
        let mut by_kind: BTreeMap<(&String, Option<String>), BTreeSet<Uuid>> = BTreeMap::new();
        for (row, id) in rows.iter().zip(&ids) {
            let internal_ok = shown.contains(id);
            let can_edit = editable.contains(id);
            // GA5: the flags follow the record's own variant (its read-only states).
            let run = t.lifecycle_of(row)?;
            let state = run.and_then(|(lc, _)| text_of(row, &lc.field));
            let read_only = run
                .zip(state.as_ref())
                .is_some_and(|((lc, _), st)| lc.read_only.contains(st));
            // Locks and guards are read only where the caller may write at all, each flag with the relations its own
            // checks read and only as the caller sees them: a flag never varies with a record the caller cannot see
            // (one its checks need reads as unknown, and the flag is on: the write decides).
            let mut rel = RowRelations::default();
            // ADR 004 field masks: where the write would be refused `field.hidden` (it reads an internal field the
            // caller may not see, on this row or a related one), the flag is off on every row, decided before any
            // lock or guard reads the masked row (a hidden field reads as null there, never as what it holds).
            let edit_off =
                !can_edit || read_only || edit_unique || (!internal_ok && edit_hidden) || {
                    let rh = self
                        .related_hidden(s, ctx, t, row, crate::masks::update_srcs(t))
                        .await?;
                    !rh.is_empty()
                };
            // No relation is read where the flag is off anyway (no edit access, a read-only state, a hidden field).
            let updatable = !edit_off && self.update_ok(s, ctx, t, row, &mut rel).await?;
            let mut p = BTreeMap::from([("edit".to_string(), updatable)]);
            if t.self_update.is_some() {
                let own = self_ok.contains(id)
                    && !read_only
                    && self.update_ok(s, ctx, t, row, &mut rel).await?;
                p.insert("self_update".to_string(), own);
            }
            if t.guardian_update.is_some() {
                let theirs = guardian_ok.contains(id)
                    && !read_only
                    && self.update_ok(s, ctx, t, row, &mut rel).await?;
                p.insert("guardian_update".to_string(), theirs);
            }
            if until.is_some() {
                let own = answers_ok.contains(id)
                    && !read_only
                    && self.update_ok(s, ctx, t, row, &mut rel).await?;
                p.insert("self_answers".to_string(), own);
            }
            for (name, c) in &t.commands {
                let none = Record::new();
                let writes = crate::masks::command_writes(t, c, &none);
                let hidden = writes.iter().any(|w| unique_off.contains(w))
                    || !internal_ok
                        && (!crate::masks::command_touches(t, c, &none).is_empty()
                            || !self.dependent_reads(t, &writes)?.is_empty());
                // A command that moves no state runs in any (its blueprint has no lifecycle).
                let in_state =
                    c.to.is_none() || state.as_ref().is_some_and(|st| c.from.contains(st));
                let subject_ok = !c.subject_only
                    || (ctx.actor == ctx.subject
                        && c.subject_field
                            .as_ref()
                            .is_none_or(|sf| row.get(sf) == Some(&Value::Uuid(ctx.subject.0))));
                // A command the agency lists roles for, per kind of record (`access.doers`): one question for each.
                let doer = (t.doers.as_ref()).and_then(|d| Some((d, d.commands.get(name)?)));
                let may = match doer.filter(|_| in_state) {
                    None => can_edit,
                    Some((d, key)) => {
                        let of = (key, d.kind(row));
                        if !by_kind.contains_key(&of) {
                            let act = crate::doers::Act::Command(name);
                            let theirs = self.edit_residual(s, ctx, t, act, row)?;
                            let by = BTreeSet::from([key]);
                            let theirs =
                                self.done_by_listed(s, ctx, t, ("edit", &by), row, theirs)?;
                            let on = Self::ids_allowed(s, ctx, t, &ids, &theirs).await?;
                            by_kind.insert(of.clone(), on);
                        }
                        by_kind[&of].contains(id)
                    }
                };
                let can_run = may && kept.get(name).is_none_or(|ids| ids.contains(id));
                let allowed =
                    can_run && in_state && c.by.contains(&cause) && subject_ok && !hidden && {
                        let rh = self
                            .related_hidden(s, ctx, t, row, crate::masks::command_srcs(t, c))
                            .await?;
                        rh.is_empty()
                    };
                if allowed {
                    crate::command::ask_fields(self, &s.tx, ctx.tenant, c, &mut asked).await?;
                    if let Some(key) = c.roles_key.as_deref()
                        && !by_list.contains_key(key)
                    {
                        let theirs = self.edit_by_listed(s, ctx, t, c, &asked, edit.clone())?;
                        by_list.insert(key, Self::ids_allowed(s, ctx, t, &ids, &theirs).await?);
                    }
                }
                let listed = c
                    .roles_key
                    .as_deref()
                    .is_none_or(|k| by_list.get(k).is_some_and(|on| on.contains(id)));
                let met = allowed
                    && listed
                    && self
                        .command_ok(
                            s,
                            ctx,
                            t,
                            row,
                            name,
                            c,
                            &asked,
                            state.as_deref(),
                            &offsets,
                            &mut rel,
                        )
                        .await?;
                p.insert(name.clone(), met);
            }
            out.push(p);
        }
        Ok(out)
    }
}

/// The relations of one row its flags read, each read once, as the caller sees them.
#[derive(Default)]
struct RowRelations(BTreeMap<String, crate::lifecycle::Seen>);

/// What a flag's checks can be read with.
enum FlagEnv {
    /// The write path's environment, every relation the checks read seen in full by the caller.
    Env(crate::command::Env),
    /// A relation the checks need holds a record the caller does not see: the flag is on (the write decides),
    /// the same on every row, so it never tells what the caller cannot see.
    Unknown,
    /// More visible related records than the declared maximum: the write is refused, so the flag is off.
    Off,
}

/// Fields under the locks that may hold in `env` for a write by `command` (none: an update); `None` inside means
/// every field.
fn locked_fields(
    t: &Table,
    env: &crate::command::Env,
    command: Option<&str>,
) -> Vec<Option<Vec<String>>> {
    t.locks
        .iter()
        // A field that may still move later stays editable: the write answers when it moves earlier.
        .filter(|l| !l.later && l.binds(command) && env.may_hold(&l.when))
        .map(|l| (!l.fields.is_empty()).then(|| l.fields.clone()))
        .collect()
}

fn covers(locked: &[Option<Vec<String>>], field: &str) -> bool {
    locked
        .iter()
        .any(|l| l.as_ref().is_none_or(|fs| fs.iter().any(|f| f == field)))
}

/// A guard that names `inputs` depends on what the caller will send: left to the write.
fn reads_inputs(src: &str) -> bool {
    !manifest::cel::selected(src, "inputs").is_empty()
        || src
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .any(|w| w == "inputs")
}

impl Kernel {
    /// The write path's environment for `row` with the relations `srcs` read, each as the caller sees it.
    async fn flag_env<'a>(
        &self,
        s: &crate::Session,
        ctx: &RequestCtx,
        t: &Table,
        row: &Record,
        srcs: impl Iterator<Item = &'a str>,
        rel: &mut RowRelations,
    ) -> Result<FlagEnv, KernelError> {
        use crate::lifecycle::Seen;
        let mut related = std::collections::HashMap::new();
        let mut unknown = false;
        for name in crate::command::relations_read(srcs) {
            if !rel.0.contains_key(&name) {
                let v = self.related_seen(s, ctx, t, row, &name).await?;
                rel.0.insert(name.clone(), v);
            }
            match &rel.0[&name] {
                Seen::Value(v) => {
                    related.insert(name, v.clone());
                }
                Seen::Unknown => unknown = true,
                Seen::TooMany => return Ok(FlagEnv::Off),
            }
        }
        if unknown {
            return Ok(FlagEnv::Unknown);
        }
        Ok(FlagEnv::Env(
            crate::command::Env::new(t, row, ctx, self.clock.now(ctx.tenant))
                .with("related", related.into()),
        ))
    }

    /// The rows of `ids` an update setting just `decl`'s fields may change without `edit` (`self_update`,
    /// `guardian_update`): none without the declaration.
    async fn own_update_rows(
        &self,
        s: &crate::Session,
        ctx: &RequestCtx,
        t: &Table,
        ids: &[Uuid],
        decl: Option<&(&'static str, Vec<&'static str>)>,
    ) -> Result<BTreeSet<Uuid>, KernelError> {
        let Some((_, fields)) = decl else {
            return Ok(BTreeSet::new());
        };
        let own: Record = fields
            .iter()
            .map(|f| (f.to_string(), Value::Null))
            .collect();
        let own = self
            .update_residual(
                s,
                ctx,
                t,
                &own,
                crate::self_edit::SelfWrite::Plain {
                    cleared: &[],
                    outgrown: &[],
                },
                Residual::Never,
            )
            .await?;
        Self::ids_allowed(s, ctx, t, ids, &own).await
    }

    /// May an update write some field now? Off when every field a person's update may write is under a lock that may hold
    /// (an update with an open list: only under a whole-record lock); on, left to the write, when a lock reads a
    /// record the caller does not see.
    async fn update_ok(
        &self,
        s: &crate::Session,
        ctx: &RequestCtx,
        t: &Table,
        row: &Record,
        rel: &mut RowRelations,
    ) -> Result<bool, KernelError> {
        if t.locks.is_empty() {
            return Ok(true);
        }
        let srcs = t.locks.iter().map(|l| l.when.as_str());
        let env = match self.flag_env(s, ctx, t, row, srcs, rel).await? {
            FlagEnv::Env(env) => env,
            FlagEnv::Unknown => return Ok(true),
            FlagEnv::Off => return Ok(false),
        };
        let locked = locked_fields(t, &env, None);
        Ok(match &t.edge_fields {
            Some(fs) if !fs.is_empty() => !fs.iter().all(|f| covers(&locked, f)),
            _ => !locked.iter().any(Option::is_none),
        })
    }

    /// May the command run now, as far as the row tells? Its own writes meet no lock that may hold, and every guard
    /// that reads no `inputs` holds; read with the relations of the locks and of this command's guards and `set`.
    /// Its writes are built as the write path builds them (`command::changed`): each `set` entry that reads no
    /// `inputs`, evaluated on the row and kept only when it changes the value; each `set` entry that reads `inputs`
    /// (its value is the caller's to give); and the state field when the command moves the state. The command's
    /// optional `fields` are not in it: the flag says whether the caller can run the command at all, and they may
    /// leave them out (a lock over one shows at the write).
    #[allow(clippy::too_many_arguments)]
    async fn command_ok(
        &self,
        s: &crate::Session,
        ctx: &RequestCtx,
        t: &Table,
        row: &Record,
        name: &str,
        c: &manifest::CommandDecl,
        asked: &crate::command::Asked,
        state: Option<&str>,
        offsets: &crate::command::Offsets,
        rel: &mut RowRelations,
    ) -> Result<bool, KernelError> {
        // A required field left empty refuses the command whatever its guards say (`requires`).
        let filled = |env: Option<&crate::command::Env>| {
            crate::command::required(c, asked, row, env)
                .into_iter()
                .all(|f| crate::command::present(row.get(f)))
        };
        // ... and so does one that ran too lately on this row (`not_again`).
        if !filled(None) || !crate::command::rested(c, row, offsets, self.clock.now(ctx.tenant)) {
            return Ok(false);
        }
        let guards: Vec<&str> = c
            .guards
            .iter()
            .map(|g| g.require.as_str())
            .filter(|g| !reads_inputs(g))
            .collect();
        // ... and what is asked in the state a related record is in (`only_if`), told apart from the locks and guards: one
        // of those that reads a record the caller does not see leaves the rest to the write, but not this.
        if crate::command::only_ifs(c).next().is_some() {
            let srcs = crate::command::only_ifs(c);
            let env = match self.flag_env(s, ctx, t, row, srcs, rel).await? {
                FlagEnv::Env(env) => env,
                // Cannot be told: it asks.
                FlagEnv::Unknown => crate::command::Env::default(),
                FlagEnv::Off => return Ok(false),
            };
            if !filled(Some(&env)) {
                return Ok(false);
            }
        }
        if t.locks.is_empty() && guards.is_empty() {
            return Ok(true);
        }
        let (by_inputs, from_row): (Vec<_>, Vec<_>) =
            c.set.iter().partition(|(_, src)| reads_inputs(src));
        let srcs = t
            .locks
            .iter()
            .map(|l| l.when.as_str())
            .chain(guards.iter().copied())
            .chain(from_row.iter().map(|(_, src)| src.as_str()));
        let env = match self.flag_env(s, ctx, t, row, srcs, rel).await? {
            FlagEnv::Env(env) => env.with_instants(t, offsets, row),
            FlagEnv::Unknown => return Ok(true),
            FlagEnv::Off => return Ok(false),
        };
        let locked = locked_fields(t, &env, Some(name));
        let moves =
            c.to.as_deref()
                .is_some_and(|to| state.is_none_or(|st| st != to));
        let state_field = t.lifecycle.as_ref().map(|lc| lc.field.as_str());
        // The `set` entries the row decides: only those that change the value are written (a value the command could
        // not compute is written too: the write refuses it).
        let row_set = manifest::CommandDecl {
            set: from_row
                .iter()
                .map(|(f, src)| ((*f).clone(), (*src).clone()))
                .collect(),
            ..c.clone()
        };
        let row_writes: Vec<&str> = match crate::command::set_fields(t, &row_set, &env) {
            Ok(values) => crate::command::changed(row, &values)
                .into_iter()
                .filter_map(|f| from_row.iter().find(|(k, _)| k.as_str() == f))
                .map(|(k, _)| k.as_str())
                .collect(),
            Err(_) => from_row.iter().map(|(k, _)| k.as_str()).collect(),
        };
        let mut writes = row_writes
            .into_iter()
            .chain(by_inputs.iter().map(|(k, _)| k.as_str()))
            .chain(state_field.filter(|_| moves))
            .peekable();
        let hits_lock = writes.peek().is_some() && writes.any(|f| covers(&locked, f));
        Ok(!hits_lock && guards.iter().all(|g| env.guard_holds(g)))
    }
}

/// A record as JSON (generic edges): dates as ISO strings, timestamps RFC 3339 in UTC.
pub fn record_json(r: &Record) -> serde_json::Value {
    let mut m = serde_json::Map::new();
    for (k, v) in r {
        if k == "tenant_id" {
            continue;
        }
        m.insert(k.clone(), value_json(v));
    }
    serde_json::Value::Object(m)
}

/// One value as JSON, as `record_json` writes it.
fn value_json(v: &Value) -> serde_json::Value {
    match v {
        Value::Null => serde_json::Value::Null,
        Value::Uuid(u) => u.to_string().into(),
        Value::Text(s) => s.clone().into(),
        Value::Int(i) => (*i).into(),
        Value::Decimal(d) => d.clone().into(),
        Value::Bool(b) => (*b).into(),
        Value::Time(t) => t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true).into(),
        Value::Date(d) => d.to_string().into(),
        Value::Json(j) => j.clone(),
    }
}
