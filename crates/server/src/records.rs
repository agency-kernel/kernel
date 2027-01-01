//! Generic records edge for blueprints with `generic_api: true`: list (search, filters, sort, offset paging,
//! total, per-row action flags), count, CSV export, detail, create, update, commands, and the entity's metadata
//! (fields, rules, options, list contract, commands, labels) that clients use to lay out forms. Every write takes
//! `?dry_run=true` for a preview (live form validation).
//! No entity, field or role name appears here: everything comes from the manifest and the catalog.
use std::collections::BTreeMap;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use kernel::tenant_fields_meta::{MEMBER, TenantField};
use kernel::{Browse, record_json};
use kernel_api::{
    ConfigKey, Dir, PortError, Reason, Record, RecordId, Records, Settings, Uuid, Value, Write,
    settings,
};
use manifest::Blueprint;
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

type Res = Result<Json<J>, Problem>;

/// The tenant's largest page (config); the kernel's declared list limits (H11) bound it again.
pub(crate) const PAGE_SIZE_MAX: ConfigKey = ConfigKey("api.page_size_max");
/// The rows on a page of a list and the sizes its reader may choose, given in every entity's meta (ds-paging-web): each
/// reader of an entity's records reads its lists page by page, so needs no Settings view for them.
const PAGE_SIZE: ConfigKey = ConfigKey("api.page_size");
const PAGE_SIZE_CHOICES: ConfigKey = ConfigKey("api.page_size_choices");
/// The agency's zone and whether its pages show a reader their own time too (k-timezone-badge), given in every
/// entity's meta: each reader of an entity's records reads its times, so needs no Settings view for these two.
const TIME_ZONE: ConfigKey = ConfigKey("tenant.time_zone");
const BOTH_TIMES: ConfigKey = ConfigKey("tenant.show_both_times");
/// Set on an export cut at the declared cap (`records.export_max_rows`): the value is the number of matching rows.
pub const EXPORT_TRUNCATED: &str = "x-export-truncated";

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/meta/{entity}", get(meta))
        .route("/v1/records/{entity}", get(list).post(create))
        .route("/v1/records/{entity}/count", get(count))
        .route("/v1/records/{entity}/values", get(values))
        .route("/v1/records/{entity}/export.csv", get(export))
        .route("/v1/records/{entity}/{id}", get(detail).patch(update))
        .route("/v1/records/{entity}/{id}/{command}", post(command))
        .route("/v1/metrics", get(all_metrics))
        .route("/v1/metrics/{entity}", get(metrics))
        .route("/v1/metrics/{entity}/{id}", get(metric))
        .route("/v1/views/{entity}", get(views).post(save_view))
        .route(
            "/v1/views/{entity}/{id}",
            axum::routing::patch(change_view).delete(delete_view),
        )
}

/// The blueprint, if the generic edge serves it (unknown and not-served answer the same).
pub(crate) fn bp(s: &Shared, entity: &str) -> Result<&'static Blueprint, Problem> {
    s.manifest
        .blueprint(entity)
        .filter(|b| b.generic_api)
        .ok_or_else(|| {
            Problem(PortError::Invalid(
                Reason::new("entity.unknown").with("entity", entity),
            ))
        })
}

/// A create or update its blueprint leaves to a module (`module_only`): the module's route writes it with its own
/// checks, never this edge.
fn module_only(b: &Blueprint, decl: Option<&manifest::UpdateDecl>) -> Result<(), Problem> {
    if decl.is_some_and(|d| d.module_only) {
        return Err(Problem(PortError::Invalid(
            Reason::new("record.module_only").with("entity", b.entity.as_str()),
        )));
    }
    Ok(())
}

/// A plain update on the edge sets only the blueprint's edge fields where it declares them (`update.edge_fields`,
/// a1-4): the others are written by modules and webhooks through their own checks (presence from joins), never by a
/// client. Every field outside the list at once, as the kernel's own field refusals (422).
pub(crate) fn edge_fields(b: &Blueprint, fields: &Record) -> Result<(), Problem> {
    let Some(allowed) = b.update.as_ref().and_then(|u| u.edge_fields.as_ref()) else {
        return Ok(());
    };
    let bad: Vec<Reason> = fields
        .keys()
        .filter(|k| k.as_str() != manifest::VERSION && !allowed.contains(k))
        .map(|k| Reason::new("field.not_updatable").with("field", k.as_str()))
        .collect();
    match Reason::gather(bad) {
        Some(r) => Err(Problem(PortError::Invalid(r))),
        None => Ok(()),
    }
}

pub(crate) fn bad_id(s: &str) -> Result<RecordId, Problem> {
    Uuid::parse_str(s).map(RecordId).map_err(|_| {
        Problem(PortError::Invalid(
            Reason::new("field.wrong_type").with("field", "id"),
        ))
    })
}

/// `/count?by=a,b`: the fields to group the count by.
const COUNT_BY: &str = "by";
/// `distinct=<field>` on a count: distinct values of the field instead of rows (G-PCA2-7).
const COUNT_DISTINCT: &str = "distinct";
/// `/export.csv?fields=a,b`: the columns of the export.
const EXPORT_FIELDS: &str = "fields";
/// The query parameters every list route reads (besides `f.<field>`).
const BROWSE_PARAMS: [&str; 8] = [
    "q",
    "filter",
    "sort",
    "offset",
    "limit",
    SELF,
    "audience",
    "audience_mode",
];
/// `self=true`: only the caller's own records (G86 "my profile": those whose person attribute is the caller).
const SELF: &str = "self";

/// The fields of `by=a,b`.
fn group_by(p: &BTreeMap<String, String>) -> Vec<String> {
    p.get(COUNT_BY)
        .map(|v| {
            v.split(',')
                .filter(|x| !x.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// `self=true` or `false` (absent: false); any other value is `field.wrong_type`.
fn self_of(p: &BTreeMap<String, String>) -> Result<bool, Problem> {
    match p.get(SELF).map(String::as_str) {
        None | Some("false") => Ok(false),
        Some("true") => Ok(true),
        Some(_) => Err(Problem(PortError::Invalid(
            Reason::new("field.wrong_type").with("field", SELF),
        ))),
    }
}

/// `q`, `f.<field>`, `filter` (typed filter JSON, docs/filters.md), `sort` (`field` or `-field`), `offset`, `limit`,
/// `self` (the caller's own records only)
/// → a browse request. The client's `limit` (default: the kernel's declared default) is clamped to `1..=max`.
/// Any other parameter, except the route's own `extra` ones, is refused (`field.unknown`), and a `limit` or `offset`
/// that is not a number is `field.wrong_type`: a mistyped filter (`report_id=` for `f.report_id=`) would otherwise
/// be dropped and answer with every row the caller sees (GK5).
/// `audience=me` (G108): only the rows meant for the caller (blueprint `list.audience`), with `audience_mode=<mode>`
/// narrowing to that mode too. Any other `audience` value, or a mode without it, is `field.wrong_type`.
fn audience_of(p: &BTreeMap<String, String>) -> Result<Option<Option<String>>, Problem> {
    let bad = |k: &str| {
        Problem(PortError::Invalid(
            Reason::new("field.wrong_type").with("field", k),
        ))
    };
    let mode = p.get("audience_mode").filter(|m| !m.is_empty()).cloned();
    match p.get("audience").map(String::as_str) {
        None | Some("") if mode.is_some() => Err(bad("audience_mode")),
        None | Some("") => Ok(None),
        Some("me") => Ok(Some(mode)),
        Some(_) => Err(bad("audience")),
    }
}

pub(crate) fn browse_of(
    s: &Shared,
    b: &Blueprint,
    p: &BTreeMap<String, String>,
    max: u32,
    extra: &[&str],
) -> Result<Browse, Problem> {
    if let Some(k) = p.keys().find(|k| {
        !k.starts_with("f.") && !BROWSE_PARAMS.contains(&k.as_str()) && !extra.contains(&k.as_str())
    }) {
        return Err(Problem(PortError::Invalid(
            Reason::new("field.unknown").with("field", k.as_str()),
        )));
    }
    let mut out = Browse {
        search: p.get("q").cloned(),
        self_only: self_of(p)?,
        audience: audience_of(p)?,
        ..Browse::default()
    };
    for (k, v) in p {
        // A reference filter bound to an empty value (`f.party_id=`, a route value not set yet) reads nothing
        // (G-PCA-3): dropping it would answer with every row the caller sees. Other empty filters are left out.
        if let Some(f) = k.strip_prefix("f.")
            && v.is_empty()
            && s.kernel.is_id(&b.table, f)?
        {
            out.reads_nothing = true;
            continue;
        }
        if let Some(f) = k.strip_prefix("f.")
            && !v.is_empty()
        {
            out.filters
                .push((f.to_string(), s.kernel.filter_value(&b.table, f, v)?));
        }
    }
    if let Some(f) = p.get("filter").filter(|f| !f.is_empty()) {
        let j: J = serde_json::from_str(f).map_err(|_| {
            Problem(PortError::Invalid(
                Reason::new("filter.malformed").with("at", "filter"),
            ))
        })?;
        out.filter = Some(kernel::filter::parse(&j).map_err(PortError::from)?);
    }
    if let Some(x) = p.get("sort").filter(|x| !x.is_empty()) {
        out.sort = Some(match x.strip_prefix('-') {
            Some(f) => (f.to_string(), Dir::Desc),
            None => (x.clone(), Dir::Asc),
        });
    }
    let num = |k: &str| -> Result<Option<u32>, Problem> {
        p.get(k)
            .map(|v| {
                v.parse::<u32>().map_err(|_| {
                    Problem(PortError::Invalid(
                        Reason::new("field.wrong_type").with("field", k),
                    ))
                })
            })
            .transpose()
    };
    out.offset = num("offset")?.unwrap_or(0);
    let (default, kernel_max) = s.kernel.list_limits();
    let max = max.clamp(1, kernel_max.max(1));
    out.limit = Some(num("limit")?.unwrap_or(default).clamp(1, max));
    Ok(out)
}

async fn list(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(e): Path<String>,
    Query(p): Query<BTreeMap<String, String>>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = bp(&s, &e)?;
    let max = settings::int(s.kernel.as_ref(), &c, PAGE_SIZE_MAX).await?;
    let max = u32::try_from(max).unwrap_or(u32::MAX);
    let page = s
        .kernel
        .browse(&c, &b.table, browse_of(&s, b, &p, max, &[])?)
        .await?;
    let items: Vec<J> = page
        .rows
        .iter()
        .zip(&page.permits)
        .map(|(r, can)| {
            let mut j = record_json(r);
            j["_can"] = json!(can);
            j
        })
        .collect();
    let mut out = json!({ "items": items, "total": page.total, "can": { "create": page.can_create && !b.create.as_ref().is_some_and(|d| d.module_only) } });
    // Which kinds they create (`create.by_role`), so a form or a button offers no other.
    if let Some(kinds) = page.creates {
        out["creates"] = json!(kinds);
    }
    Ok(Json(out))
}

async fn count(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(e): Path<String>,
    Query(p): Query<BTreeMap<String, String>>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = bp(&s, &e)?;
    let mut q = browse_of(&s, b, &p, u32::MAX, &[COUNT_BY, COUNT_DISTINCT])?;
    q.count_only = true;
    // `by=a,b`: grouped counts in the same request (several KPI cards, one query).
    q.group_by = group_by(&p);
    q.distinct = p.get(COUNT_DISTINCT).filter(|v| !v.is_empty()).cloned();
    let page = s.kernel.browse(&c, &b.table, q).await?;
    Ok(Json(json!({ "total": page.total, "by": page.groups })))
}

/// `?field=&find=`: the values a filter on `field` offers, those of the rows the caller sees among the list's own
/// filters, each with its rows: `{ value, label, count }`, a label only for a reference (ADR 039).
async fn values(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(e): Path<String>,
    Query(p): Query<BTreeMap<String, String>>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = bp(&s, &e)?;
    let mut q = browse_of(&s, b, &p, u32::MAX, &["field", "find"])?;
    q.values = Some(kernel::filter_values::Asked {
        field: p.get("field").cloned().unwrap_or_default(),
        find: p.get("find").filter(|v| !v.trim().is_empty()).cloned(),
    });
    let v = s.kernel.browse(&c, &b.table, q).await?.values;
    Ok(Json(json!({ "values": v.items, "more": v.more })))
}

/// A measure as the lists of measures give it, its names in `lang`.
fn metric_json(s: &Shared, b: &Blueprint, d: &manifest::MetricDecl, lang: Option<&str>) -> J {
    let label = |k: &str| s.manifest.label_in(k, lang).unwrap_or(k).to_string();
    let unit = b.list.measure.iter().find_map(|m| match m {
        // A ratio has no unit: it divides one by the other.
        manifest::MeasureField::Span(x) if d.over.is_none() && Some(&x.name) == d.of.as_ref() => {
            Some(x.unit.as_str())
        }
        _ => None,
    });
    let goal =
        (d.goal).map(|g| json!({ "value": g.value, "warn": g.warn, "better": g.better.as_str() }));
    let name = d
        .own_label(lang)
        .map_or_else(|| label(&d.label), str::to_string);
    json!({ "id": d.id, "label": name, "own": !d.labels.is_empty(), "measure": d.measure.as_str(), "of": d.of,
        "over": d.over, "unit": unit, "once_per": d.once_per, "time": d.time, "by": d.by, "goal": goal })
}

/// The measures of an entity the caller may read (ADR 025), for a tile or a report to choose from; names in
/// `?locale=`, as the metadata.
async fn metrics(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(e): Path<String>,
    Query(p): Query<BTreeMap<String, String>>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = bp(&s, &e)?;
    let lang = p.get(LOCALE).map(String::as_str);
    let of = s.kernel.metrics(&c, &b.table).await?;
    let items: Vec<J> = of.iter().map(|d| metric_json(&s, b, d, lang)).collect();
    Ok(Json(json!({ "items": items })))
}

/// The measures of every entity the caller may read, each with its entity and whether its goal is the agency's: what a
/// page about figures lists without naming an entity. The same measures as `/v1/metrics/{entity}`, entity by entity.
async fn all_metrics(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Query(p): Query<BTreeMap<String, String>>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let lang = p.get(LOCALE).map(String::as_str);
    let mut items = vec![];
    for m in s.kernel.all_metrics(&c).await? {
        // An entity this edge does not serve has no list of measures either.
        let Ok(b) = bp(&s, &m.decl.entity) else {
            continue;
        };
        let mut j = metric_json(&s, b, &m.decl, lang);
        (j["entity"], j["goal_own"]) = (b.entity.as_str().into(), m.goal_own.into());
        items.push(j);
    }
    Ok(Json(json!({ "items": items })))
}

/// One measure's figure over the records the caller may see: the list's own search and filters narrow it, `by=a,b`
/// cuts it by its declared fields.
async fn metric(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path((e, id)): Path<(String, String)>,
    Query(p): Query<BTreeMap<String, String>>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = bp(&s, &e)?;
    let mut q = browse_of(&s, b, &p, u32::MAX, &[COUNT_BY])?;
    q.group_by = group_by(&p);
    let m = s.kernel.metric(&c, &b.table, &id, q).await?;
    let figure = |f: &kernel::Figure| {
        let mut j = record_json(&Record::from([("value".to_string(), f.value.clone())]));
        for (k, n) in [("part", f.part), ("whole", f.whole)] {
            if let Some(n) = n {
                j[k] = n.into();
            }
        }
        j
    };
    let by: BTreeMap<&str, BTreeMap<&str, J>> = m
        .groups
        .iter()
        .map(|(f, g)| {
            (
                f.as_str(),
                g.iter().map(|(k, v)| (k.as_str(), figure(v))).collect(),
            )
        })
        .collect();
    let mut out = figure(&m.total);
    (out["id"], out["by"]) = (id.into(), json!(by));
    Ok(Json(out))
}

/// One CSV cell, always quoted. A cell a spreadsheet would read as a formula (`= + - @`, or a leading tab or
/// carriage return that some spreadsheets strip before parsing) gets a leading apostrophe (CSV injection).
fn csv_cell(v: &J) -> String {
    let t = match v {
        J::Null => String::new(),
        J::String(s) => s.clone(),
        other => other.to_string(),
    };
    let t = if t.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{t}")
    } else {
        t
    };
    format!("\"{}\"", t.replace('"', "\"\""))
}

/// A column of an export: a field of the record, a computed column its list shows, or a field the tenant added.
enum Column<'a> {
    Field(&'a manifest::Field),
    Read { name: &'a str, label: &'a str },
    Tenant(&'a TenantField),
}

impl<'a> Column<'a> {
    fn of(b: &'a Blueprint, own: &'a [TenantField], name: &str) -> Option<Self> {
        let read = || b.read_labels().find(|(n, _)| *n == name);
        (b.field(name).map(Column::Field))
            .or_else(|| read().map(|(name, label)| Column::Read { name, label }))
            .or_else(|| own.iter().find(|o| o.name == name).map(Column::Tenant))
    }
    /// Its heading. An added field's label is the tenant's own text, not a key.
    fn heading(&self, label: &dyn Fn(&str) -> String) -> String {
        match self {
            Column::Field(f) => label(&f.label),
            Column::Read { label: key, .. } => label(key),
            Column::Tenant(f) => f.label.clone(),
        }
    }
    /// The text of this column on a row as the list reads it; `chosen` has the labels of the added fields' choices.
    fn cell(
        &self,
        b: &Blueprint,
        row: &J,
        label: &dyn Fn(&str) -> String,
        chosen: &BTreeMap<String, String>,
    ) -> String {
        match self {
            Column::Field(f) => {
                let v = &row[&f.name];
                let mut known = f.rules.options.iter().chain(&f.rules.value_labels);
                match v.as_str() {
                    Some(x) if known.any(|o| o == x) => {
                        let key = format!("option.{}.{}.{x}", b.entity, f.name);
                        csv_cell(&J::String(label(&key)))
                    }
                    _ => csv_cell(v),
                }
            }
            // The labels of a list of references: those the reader sees.
            Column::Read { name, .. } => match row[*name].as_array() {
                Some(items) => {
                    let seen: Vec<&str> =
                        items.iter().filter_map(|i| i["label"].as_str()).collect();
                    csv_cell(&J::String(seen.join(", ")))
                }
                None => csv_cell(&row[*name]),
            },
            Column::Tenant(f) => {
                let v = &row[MEMBER][&f.code];
                if f.choices.is_none() {
                    return csv_cell(v);
                }
                let texts = held_choices(v).map(|id| chosen.get(id).map_or(id, |l| l));
                csv_cell(&J::String(texts.collect::<Vec<_>>().join("; ")))
            }
        }
    }
}

/// The ids in a choice field's value: one, a list of them, or none.
fn held_choices(v: &J) -> impl Iterator<Item = &str> {
    let many = v.as_array().map_or(std::slice::from_ref(v), Vec::as_slice);
    many.iter().filter_map(J::as_str)
}

/// The label of each choice the tenant's fields hold in `rows`, by id, as far as the caller sees the choices.
async fn choice_labels(
    s: &Shared,
    c: &kernel_api::RequestCtx,
    columns: &[Column<'_>],
    rows: &[J],
    locale: Option<&str>,
) -> Result<BTreeMap<String, String>, Problem> {
    let mut ids: BTreeMap<&str, std::collections::BTreeSet<Uuid>> = BTreeMap::new();
    for f in columns {
        if let Column::Tenant(f) = f
            && let Some(from) = &f.choices
        {
            let held = rows.iter().flat_map(|j| held_choices(&j[MEMBER][&f.code]));
            ids.entry(from.table)
                .or_default()
                .extend(held.filter_map(|v| Uuid::parse_str(v).ok()));
        }
    }
    let mut out = BTreeMap::new();
    for (table, ids) in ids {
        let ids: Vec<Uuid> = ids.into_iter().collect();
        for r in s.kernel.records_by_ids(c, table, &ids).await? {
            let j = record_json(&r);
            let text = locale
                .and_then(|l| j["labels"][l].as_str())
                .or_else(|| j["label"].as_str());
            if let (Some(id), Some(text)) = (j["id"].as_str(), text) {
                out.insert(id.to_string(), text.to_string());
            }
        }
    }
    Ok(out)
}

/// The current search and filters as CSV, read in one transaction (rows and total from one snapshot), at most
/// the declared `records.export_max_rows` rows (H11); a longer result is cut and says so in `x-export-truncated`.
/// Columns: `fields` (comma list of the entity's fields and of the computed columns its list shows, default the
/// fields), headed by their labels in `?locale=`; option values written as labels. The rows are the list's own read,
/// so a computed column shows what the caller reads in the list and never more.
async fn export(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(e): Path<String>,
    Query(p): Query<BTreeMap<String, String>>,
) -> Result<Response, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = bp(&s, &e)?;
    let locale = p.get(LOCALE).map(String::as_str);
    // The fields the tenant added that the caller reads (ADR 038), after the pack's own.
    let own = s.kernel.tenant_fields(&c, &b.table, locale).await?;
    let columns: Vec<Column> = match p.get(EXPORT_FIELDS).filter(|f| !f.is_empty()) {
        Some(list) => list
            .split(',')
            .map(|f| {
                Column::of(b, &own, f).ok_or_else(|| {
                    Problem(PortError::Invalid(
                        Reason::new("field.unknown").with("field", f),
                    ))
                })
            })
            .collect::<Result<_, _>>()?,
        None => (b.fields.iter().map(Column::Field))
            .chain(own.iter().map(Column::Tenant))
            .collect(),
    };
    let over = s.kernel.screen_labels(&c).await?;
    let label = |k: &str| label_in(&s, &over, k, p.get(LOCALE).map(String::as_str));
    let mut out = columns
        .iter()
        .map(|f| csv_cell(&J::String(f.heading(&label))))
        .collect::<Vec<_>>()
        .join(",");
    out.push_str("\r\n");
    let mut q = browse_of(&s, b, &p, u32::MAX, &[EXPORT_FIELDS, LOCALE])?;
    (q.offset, q.export) = (0, true);
    let page = s.kernel.browse(&c, &b.table, q).await?;
    let rows: Vec<J> = page.rows.iter().map(record_json).collect();
    let chosen = choice_labels(&s, &c, &columns, &rows, locale).await?;
    for j in &rows {
        let cells: Vec<String> = columns
            .iter()
            .map(|f| f.cell(b, j, &label, &chosen))
            .collect();
        out.push_str(&cells.join(","));
        out.push_str("\r\n");
    }
    let mut headers = HeaderMap::new();
    if page.total > page.rows.len() as i64 {
        headers.insert(EXPORT_TRUNCATED, page.total.into());
    }
    Ok((
        headers,
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{}.csv\"", b.table),
            ),
        ],
        out,
    )
        .into_response())
}

async fn detail(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path((e, i)): Path<(String, String)>,
    Query(p): Query<BTreeMap<String, String>>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = bp(&s, &e)?;
    // `self=true`: the caller's own record only; another person's reads as not found (G86). The read model's counts
    // and lookups come with it, as on a list row (G-PCA-2).
    let r = s
        .kernel
        .read_detail(&c, &b.table, bad_id(&i)?, self_of(&p)?)
        .await?;
    // Same action flags as a list row, so a detail screen gates its form and buttons on the server's answer.
    let can = s.kernel.record_permits(&c, &b.table, &r).await?;
    let mut j = record_json(&r);
    j["_can"] = json!(can);
    Ok(Json(j))
}

pub(crate) fn body_record(s: &Shared, b: &Blueprint, body: &J) -> Result<Record, Problem> {
    let obj = body.as_object().ok_or_else(|| {
        Problem(PortError::Invalid(
            Reason::new("field.wrong_type").with("field", "body"),
        ))
    })?;
    let mut r = Record::new();
    for (k, v) in obj {
        let v = s.kernel.value_of(&b.table, k, v)?;
        // An empty optional text from a form means "no value".
        let v = match v {
            Value::Text(t) if t.is_empty() && b.field(k).is_some_and(|f| f.nullable) => Value::Null,
            other => other,
        };
        r.insert(k.clone(), v);
    }
    Ok(r)
}

/// `?dry_run=true` on a write (create, update, command): a preview. The write runs as the kernel's unit of work
/// with every check on the real rows (field rules, guards, locks, lifecycle, access, RLS) and is rolled back
/// (`Records::dry_run`, lesson C11), so the answer is the record the write would return, or exactly the refusal
/// the real write would give (same status, code and params). Live form validation calls it as the user types.
pub(crate) fn dry_run_of(p: &BTreeMap<String, String>) -> Result<bool, Problem> {
    match p.get(DRY_RUN).map(String::as_str) {
        None | Some("false") => Ok(false),
        Some("true") => Ok(true),
        Some(_) => Err(Problem(PortError::Invalid(
            Reason::new("field.wrong_type").with("field", DRY_RUN),
        ))),
    }
}
/// Query parameter that turns a write into its preview.
pub(crate) const DRY_RUN: &str = "dry_run";

/// The preview answer: the would-be record, marked as not written.
async fn preview(s: &Shared, c: &kernel_api::RequestCtx, w: Write) -> Res {
    let out = s.kernel.dry_run(c, vec![w]).await?;
    let rec = out.first().map(record_json).unwrap_or_else(|| json!({}));
    Ok(Json(json!({ "dry_run": true, "record": rec })))
}

async fn create(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(e): Path<String>,
    Query(p): Query<BTreeMap<String, String>>,
    Json(body): Json<J>,
) -> Result<(StatusCode, Json<J>), Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = bp(&s, &e)?;
    module_only(b, b.create.as_ref())?;
    // `create.with`: a declared one-to-one child's object, under its entity's name, is created in the same unit of
    // work, decoded and checked as its own blueprint's create (the kernel sets its link and refuses a chosen one).
    let mut body = body;
    let mut kids = vec![];
    for w in b.create.iter().flat_map(|c| &c.with) {
        let Some(v) = body.as_object_mut().and_then(|o| o.remove(&w.entity)) else {
            continue;
        };
        let cb = bp(&s, &w.entity)?;
        module_only(cb, cb.create.as_ref())?;
        kids.push((
            w.entity.as_str(),
            cb.table.as_str(),
            body_record(&s, cb, &v)?,
        ));
    }
    let fields = body_record(&s, b, &body)?;
    // The client's create, write and preview alike: the kernel refuses a client-chosen id on every entity.
    let dry = dry_run_of(&p)?;
    let children: Vec<_> = kids.iter().map(|(_, t, r)| (*t, r.clone())).collect();
    // A create sent again with its replay key (a phone's waiting write) answers its first records, 200, and writes
    // nothing (k-offline-queue). A preview takes no key: it writes nothing anyway.
    if let (Some(key), false) = (replay_key(&h)?, dry) {
        let (once, all) = s
            .kernel
            .client_create_once(&c, &key, &b.table, fields, children)
            .await?;
        let mut rec = once.record.clone();
        for ((name, _, _), k) in kids.iter().zip(all.iter().skip(1)) {
            rec[*name] = k.clone();
        }
        let status = match once.ran {
            true => StatusCode::CREATED,
            false => StatusCode::OK,
        };
        return Ok((status, Json(rec)));
    }
    let (r, made) = s
        .kernel
        .client_create_with(&c, &b.table, fields, children, dry)
        .await?;
    let mut rec = record_json(&r);
    for ((name, _, _), k) in kids.iter().zip(&made) {
        rec[*name] = record_json(k);
    }
    if dry {
        return Ok((
            StatusCode::OK,
            Json(json!({ "dry_run": true, "record": rec })),
        ));
    }
    Ok((StatusCode::CREATED, Json(rec)))
}

async fn update(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path((e, i)): Path<(String, String)>,
    Query(p): Query<BTreeMap<String, String>>,
    Json(body): Json<J>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = bp(&s, &e)?;
    module_only(b, b.update.as_ref())?;
    let (id, fields) = (bad_id(&i)?, body_record(&s, b, &body)?);
    edge_fields(b, &fields)?;
    if dry_run_of(&p)? {
        let w = Write::Update {
            entity: b.table.clone(),
            id,
            fields,
        };
        return preview(&s, &c, w).await;
    }
    // An update sent again with its replay key answers its first record and writes nothing (k-offline-queue).
    if let Some(key) = replay_key(&h)? {
        let once = s.kernel.update_once(&c, &key, &b.table, id, fields).await?;
        return Ok(Json(once.record));
    }
    let r = s.kernel.update(&c, &b.table, id, fields).await?;
    Ok(Json(record_json(&r)))
}

/// Body key of a command's declared inputs on the generic records edge.
const INPUTS: &str = "inputs";

async fn command(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path((e, i, cmd)): Path<(String, String, String)>,
    Query(p): Query<BTreeMap<String, String>>,
    body: Option<Json<J>>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = bp(&s, &e)?;
    s.edge_command(&b.entity, &cmd)?;
    // The body is the fields the command sets, plus its declared `inputs` (a reason, a detail) under that key.
    let (inputs, fields) = match body {
        Some(Json(J::Object(mut j))) => {
            let inputs = match j.remove(INPUTS) {
                None | Some(J::Null) => Record::new(),
                Some(J::Object(m)) => m.into_iter().map(|(k, v)| (k, Value::Json(v))).collect(),
                Some(_) => {
                    return Err(PortError::Invalid(
                        Reason::new("field.wrong_type").with("field", INPUTS),
                    )
                    .into());
                }
            };
            (inputs, body_record(&s, b, &J::Object(j))?)
        }
        Some(Json(j)) if !j.is_null() => (Record::new(), body_record(&s, b, &j)?),
        _ => (Record::new(), Record::new()),
    };
    let id = bad_id(&i)?;
    if dry_run_of(&p)? {
        let w = Write::Command {
            entity: b.table.clone(),
            id,
            command: cmd,
            inputs,
            fields,
        };
        return preview(&s, &c, w).await;
    }
    if let Some(key) = replay_key(&h)? {
        let once = s
            .kernel
            .command_once(&c, &key, &b.table, id, &cmd, inputs, fields)
            .await?;
        return Ok(Json(once.record));
    }
    let r = s
        .kernel
        .command(&c, &b.table, id, &cmd, inputs, fields)
        .await?;
    Ok(Json(record_json(&r)))
}

/// Header of a write's replay key (planning T6; a client create and update too, k-offline-queue). Absent: the write
/// runs every time.
pub(crate) const REPLAY_KEY: &str = "idempotency-key";

/// The replay key a command carries, if any. The kernel checks its length and characters; a header that is not
/// text reaches it with its bytes replaced, so it is refused there with the declared bound.
pub(crate) fn replay_key(h: &HeaderMap) -> Result<Option<String>, Problem> {
    Ok(h.get(REPLAY_KEY)
        .map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned()))
}

/// The query parameter naming the reader's language for labels (BCP-47, `fr`, `fr-CA`).
const LOCALE: &str = "locale";

/// The text of a label's key in `locale`: the tenant's live override first (ADR 030 decision 3), then the pack's.
fn label_in(
    s: &Shared,
    over: &kernel::ui_overlays::Texts,
    k: &str,
    locale: Option<&str>,
) -> String {
    let surface = kernel::ui_overlays::Surface::BackOffice;
    let pack = || s.manifest.label_in(k, locale).unwrap_or(k).to_string();
    over.text(s.manifest, k, locale, surface)
        .unwrap_or_else(pack)
}

/// How a list is paged: `{ size, sizes, max }`, the sizes in ascending order. No size is above the largest page a list
/// gives, the tenant's or the platform's if that is smaller (`browse_of`): a list asking for more would get fewer rows
/// than it counts on, and skip the rest between two pages.
async fn paging_of(s: &Shared, c: &kernel_api::RequestCtx) -> Result<J, Problem> {
    let k = s.kernel.as_ref();
    let platform = i64::from(k.list_limits().1);
    let max = settings::int(k, c, PAGE_SIZE_MAX).await?.min(platform);
    let size = settings::int(k, c, PAGE_SIZE).await?.min(max);
    let choices = k.setting(c, PAGE_SIZE_CHOICES).await?;
    let sizes: std::collections::BTreeSet<i64> = choices
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str()?.parse().ok())
        .filter(|n| *n <= max)
        .collect();
    Ok(json!({ "size": size, "sizes": sizes, "max": max }))
}

/// Field types, rules, options and labels, the list contract and the commands: what a client needs to lay out a
/// form. Clients validate by previewing the write (`?dry_run=true`), never by re-implementing these rules. Labels and
/// refusal texts are in `?locale=` (the pack's `i18n/<lang>.yaml`); a key that language lacks, or an unknown locale,
/// reads English.
async fn meta(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(e): Path<String>,
    Query(p): Query<BTreeMap<String, String>>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = bp(&s, &e)?;
    // A count into a module that is off for the tenant reads 0 and names no entity (an off module is not there,
    // and its name is not given away).
    let on = s.kernel.enabled_modules(&c).await.map_err(Problem)?;
    let counted = |entity: &str| {
        s.manifest
            .module_of_entity(entity)
            .is_none_or(|m| on.contains(&m.id))
            .then(|| entity.to_string())
    };
    // Fields the tenant keeps short (a pupil's surname): the form shows the limit the write applies.
    let short = s.kernel.shortened_fields(&c, &b.table).await?;
    let locale = p.get(LOCALE).map(String::as_str);
    let times = json!({
        "zone": settings::text(s.kernel.as_ref(), &c, TIME_ZONE).await?,
        "both": s.kernel.as_ref().setting(&c, BOTH_TIMES).await?.as_bool() == Some(true),
    });
    // The tenant's live label overrides come first (ADR 030 decision 3).
    let over = s.kernel.screen_labels(&c).await?;
    let label = |k: &str| label_in(&s, &over, k, locale);
    // Form rules (ADR 033) for the caller's own roles, and the single relations their conditions read.
    let forms = s.kernel.field_forms(&c, &b.table).await.map_err(Problem)?;
    let form_relations: Vec<J> = forms
        .fields
        .values()
        .chain(forms.inputs.values().flat_map(|c| c.values()))
        .flat_map(|f| f.exprs())
        .flat_map(|e| manifest::cel::selected(e, "related"))
        // The record a field follows (ADR 046) is read the same way.
        .chain(forms.follows.values().filter_map(|f| f.from.clone()))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .filter_map(|name| {
            let r = b.relations.get(&name)?;
            let entity = counted(&r.entity)?;
            Some(json!({ "name": name, "entity": entity, "on": r.on, "to": r.to, "where": r.where_eq, "also": r.also }))
        })
        .collect();
    let sources = s.kernel.source_meta(&c, b).await?;
    let fields: Vec<J> = b
        .fields
        .iter()
        .map(|f| {
            json!({
                "form": forms.fields.get(&f.name),
                "follows": forms.follows.get(&f.name),
                "name": f.name, "type": format!("{:?}", f.ty).to_lowercase(), "nullable": f.nullable,
                "required": !f.nullable && f.default.is_none() && f.name != "id"
                    && b.lifecycle.as_ref().is_none_or(|l| l.field != f.name),
                "label": label(&f.label), "rules": f.rules,
                // The kernel's own pattern for a named format, so clients pre-check with the same rule.
                "format_pattern": f.rules.format.as_deref().and_then(manifest::format_pattern),
                // A closed list, or the labelled known values of an open field (`value_labels`; `rules` tells which).
                "options": f.rules.options.iter().chain(&f.rules.value_labels).map(|o| json!({ "value": o,
                    "label": label(&format!("option.{}.{}.{o}", b.entity, f.name)) })).collect::<Vec<_>>(),
                // A reference: its target entity and the read-model column holding the target's label. A list of
                // references (`refs`, a json list of ids) names its target the same way.
                "ref": f.ref_to,
                // How the tenant shortens this text, or null: `{ when, by, by_default, values, letters, mixed, with }`.
                "shorten": short.get(&f.name),
                // Which targets fit the rest of the record, and how a picker searches them (ADR 035).
                "source": sources.get(&f.name),
                // A stored label of the field, else a lookup on it that shows the target's display (G73): the column a
                // client reads the field's name from (a lookup of another `field` is not the field's label).
                "label_column": b.read_model.labels.iter().find(|l| l.of == f.name).map(|l| l.name.clone())
                    .or_else(|| b.read_model.lookups.iter()
                        .find(|l| l.on.as_deref() == Some(f.name.as_str()) && l.field.is_none())
                        .map(|l| l.name.clone())),
            })
        })
        .collect();
    // The fields the tenant added that the caller reads (ADR 038): `x.<code>`, sent and answered under `x`.
    let own = s.kernel.tenant_fields(&c, &b.table, locale).await?;
    let own_fields: Vec<J> = own
        .iter()
        .map(|f| {
            let from = f.choices.as_ref().and_then(|o| {
                let e = s.manifest.blueprints.iter().find(|x| x.table == o.table)?;
                Some(json!({ "entity": e.entity, "by": o.column, "list": o.list }))
            });
            json!({ "name": f.name, "code": f.code, "type": f.ty, "label": f.label, "required": f.required,
                "by_person": f.by_person, "rules": f.rules, "choices": from, "operators": f.operators,
                // The agency's form rules on it (ADR 033 decision 17), for the reader's roles.
                "form": forms.fields.get(&f.name),
                "options": f.options.iter().map(|o| json!({ "value": o.value, "code": o.code, "label": o.label, "retired": o.retired })).collect::<Vec<_>>() })
        })
        .collect();
    let states: Vec<J> = b
        .lifecycle
        .iter()
        .flat_map(|l| {
            l.states
                .iter()
                .map(|st| json!({ "value": st.id, "label": label(&st.label) }))
        })
        .collect();
    // Each `choices` input's list per value of its field, as the tenant holds them (G66): the form offers the list
    // of the record's value.
    let mut lists: BTreeMap<(&str, &str), BTreeMap<String, Vec<String>>> = BTreeMap::new();
    for (n, cmd) in &b.commands {
        for i in &cmd.inputs {
            if let Some(ch) = &i.choices {
                let values = b
                    .field(&ch.by)
                    .map(|f| f.rules.options.clone())
                    .unwrap_or_default();
                lists.insert(
                    (n, &i.name),
                    s.kernel
                        .choice_lists(&c, i, &values)
                        .await
                        .map_err(Problem)?,
                );
            }
        }
    }
    let commands: BTreeMap<&str, J> = b
        .commands
        .iter()
        .map(|(n, c)| {
            (
                n.as_str(),
                json!({
                    "label": label(&c.label), "from": c.from, "fields": c.fields,
                    "inputs": c.inputs.iter().map(|i| { let chosen = kernel::input_source(b, c, &i.name, &sources); json!({
                        "name": i.name, "type": format!("{:?}", i.ty).to_lowercase(), "label": label(&i.label), "required": i.required,
                        "required_when": i.required_when, "min": i.min, "max": i.max,
                        "options": i.options.iter().map(|o| json!({ "value": o, "label": label(&format!("{}.{o}", i.label)) })).collect::<Vec<_>>(),
                        "format": i.format.map(|f| f.as_str()),
                        "form": forms.inputs.get(n).and_then(|c| c.get(&i.name)),
                        "choices": i.choices.as_ref().map(|ch| json!({ "by": ch.by, "lists": lists.get(&(n.as_str(), i.name.as_str())) })),
                        // An input that writes a reference with a source (ADR 035): its target and what it offers.
                        "ref": chosen.as_ref().and_then(|(f, _)| f.ref_to.as_ref()),
                        "source": chosen.as_ref().map(|(_, j)| j),
                    }) }).collect::<Vec<_>>(),
                }),
            )
        })
        .collect();
    Ok(Json(json!({
        "entity": b.entity, "label": label(&b.label), "fields": fields, "states": states,
        "own_fields": own_fields,
        "status_field": b.lifecycle.as_ref().map(|l| l.field.clone()),
        "list": {
            "search": b.list.search, "filter": b.list.filter, "sort": b.list.sort, "default_sort": b.list.default_sort,
            // The kernel's own operator table (docs/filters.md), so clients never re-derive it.
            // A related set (G-PCW-18) into a module that is off is not offered: its `exists` reads nothing.
            "operators": s.kernel.filter_operators(&b.table)?.into_iter()
                .filter(|(f, _)| b.list.related.iter().find(|r| &r.name == f).is_none_or(|r| counted(&r.entity).is_some()))
                .collect::<BTreeMap<_, _>>(),
            "spans": s.kernel.filter_spans(),
            // What a measure may sum, average or take the median of (ADR 025).
            "measure": b.list.measure.iter().map(|m| match m {
                manifest::MeasureField::Field(n) => json!({ "name": n, "label": b.field(n).map(|f| f.label.as_str()).or_else(|| b.read_model.measured_label(n)).map(label) }),
                manifest::MeasureField::Span(s) => json!({ "name": s.name, "label": label(&s.label), "unit": s.unit.as_str() }),
            }).collect::<Vec<_>>(),
        },
        "commands": commands,
        "form": forms.time_zone.as_ref().map(|z| json!({ "relations": form_relations, "defaults": forms.defaults, "time_zone": z, "settings": forms.settings })),
        "update_fields": b.update.as_ref().and_then(|u| u.edge_list().cloned()),
        "create_fields": b.create.as_ref().and_then(|u| u.fields.clone()),
        // What an import into this table takes, as the agency set it (blueprint `import`).
        "import": import_of(&s, &c, b).await?,
        // One-to-one children a create may carry under their entity's name (`create.with`), with the link the kernel sets.
        "create_with": b.create.iter().flat_map(|c| &c.with).map(|w| json!({ "entity": w.entity, "by": w.by })).collect::<Vec<_>>(),
        "display": b.display,
        // The agency's zone, and whether a reader whose clock differs sees their own time too (k-timezone-badge).
        "times": times,
        // The rows on a page of its lists and the sizes offered (ds-paging-web).
        "paging": paging_of(&s, &c).await?,
        // Read-model columns (H8): returned with each row, never accepted in a write.
        "read_model": b.read_model.labels.iter().map(|l| json!({ "name": l.name, "kind": "label", "type": format!("{:?}", l.column_type()).to_lowercase(), "of": l.of, "label": label(&l.label) }))
            .chain(b.read_model.computed.iter().map(|c| json!({ "name": c.name, "kind": "computed",
                "type": manifest::column_type(b, &c.name).map(|t| format!("{t:?}").to_lowercase()), "label": label(&c.label) })))
            .chain(b.read_model.counts.iter().map(|c| json!({ "name": c.name, "kind": "count", "type": "int", "entity": counted(&c.entity), "label": label(&c.label) })))
            // A ratio (whole percent of two counts) and an age (whole months since a date) read as counts (G-PCA2-1).
            .chain(b.read_model.ratios.iter().map(|c| json!({ "name": c.name, "kind": "ratio", "type": "int", "of": c.of, "over": c.over, "label": label(&c.label) })))
            // A fill (G-PCW-41): the level 0, 1 or 2 of one count against another (capped by `room`), each level's label in order.
            .chain(b.read_model.fills.iter().map(|c| json!({ "name": c.name, "kind": "fill", "type": "int", "of": c.of, "over": c.over, "room": c.room,
                "levels": c.levels.iter().map(|l| label(l)).collect::<Vec<_>>(), "label": label(&c.label) })))
            .chain(b.read_model.ages.iter().map(|c| json!({ "name": c.name, "kind": "age", "type": "int", "of": c.of, "unit": "months", "label": label(&c.label) })))
            // A lookup (G73): read at query time under the reader's view, `of` the field it is found by (null: the
            // id); its target entity is named only while that module is on, as a count's.
            .chain(b.read_model.lookups.iter().map(|c| json!({ "name": c.name, "kind": "lookup",
                // Its field's own type (a school's rooms are a number), the display's text otherwise.
                "type": format!("{:?}", c.field.as_ref().and_then(|f| s.manifest.blueprint(&c.entity)?.field(f))
                    .map_or(manifest::FieldType::Text, |f| f.ty)).to_lowercase(), "of": c.on,
                "entity": counted(&c.entity), "field": c.field, "label": label(&c.label),
                "options": counted(&c.entity).map_or(vec![], |_| looked_up_options(s.manifest, c)).iter().map(|(v, l)| json!({ "value": v, "label": label(l) }))
                    .collect::<Vec<_>>() })))
            .collect::<Vec<_>>(),
        // Refusal texts come from the pack, so the screen shows the same words the API means (finding B24).
        "messages": s.manifest.labels.keys().filter(|k| k.starts_with("reason.")).map(|k| (k, label(k))).collect::<BTreeMap<_, _>>(),
    })))
}

/// The values of a looked-up field that holds a closed list, or a state, each with the key of its words; else none.
fn looked_up_options(m: &manifest::Manifest, c: &manifest::LookupDecl) -> Vec<(String, String)> {
    let Some((b, f)) = m
        .blueprint(&c.entity)
        .and_then(|b| Some((b, b.field(c.field.as_ref()?)?)))
    else {
        return vec![];
    };
    let states = b.lifecycle.iter().filter(|l| l.field == f.name);
    let states = states.flat_map(|l| l.states.iter().map(|x| (x.id.clone(), x.label.clone())));
    let words = |o: &String| (o.clone(), format!("option.{}.{}.{o}", b.entity, f.name));
    states.chain(f.rules.options.iter().map(words)).collect()
}

/// `import` of an entity's meta: the file's columns, the fields that make a row a duplicate, and the most rows a file may
/// carry. Null for an entity that declares none.
async fn import_of(s: &Shared, c: &kernel_api::RequestCtx, b: &Blueprint) -> Result<J, Problem> {
    let Some(i) = &b.import else {
        return Ok(J::Null);
    };
    let (columns, by, max) = s.kernel.import_settings(c, i).await?;
    Ok(json!({ "columns": columns, "duplicates": by, "max_rows": max }))
}

/// Saved views of a list the caller may use (own, and shared with one of their roles), read against today's
/// contract: parts that no longer fit are left out and listed in `degraded`.
async fn views(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(e): Path<String>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = bp(&s, &e)?;
    let items: Vec<J> = s
        .kernel
        .views(&c, &b.table)
        .await?
        .iter()
        .map(|v| v.json())
        .collect();
    Ok(Json(json!({ "items": items })))
}

fn view_body(body: &J) -> Result<&serde_json::Map<String, J>, Problem> {
    let o = body.as_object().ok_or_else(|| {
        Problem(PortError::Invalid(
            Reason::new("field.wrong_type").with("field", "body"),
        ))
    })?;
    if let Some(k) = o
        .keys()
        .find(|k| !["name", "role", "definition"].contains(&k.as_str()))
    {
        return Err(Problem(PortError::Invalid(
            Reason::new("field.unknown").with("field", k.as_str()),
        )));
    }
    Ok(o)
}

fn opt_text(o: &serde_json::Map<String, J>, k: &str) -> Result<Option<Option<String>>, Problem> {
    match o.get(k) {
        None => Ok(None),
        Some(J::Null) => Ok(Some(None)),
        Some(J::String(v)) => Ok(Some(Some(v.clone()))),
        Some(_) => Err(Problem(PortError::Invalid(
            Reason::new("field.wrong_type").with("field", k),
        ))),
    }
}

async fn save_view(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(e): Path<String>,
    Json(body): Json<J>,
) -> Result<(StatusCode, Json<J>), Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = bp(&s, &e)?;
    let o = view_body(&body)?;
    let name = opt_text(o, "name")?.flatten().unwrap_or_default();
    let role = opt_text(o, "role")?.flatten();
    let def = o.get("definition").cloned().unwrap_or_else(|| json!({}));
    let v = s.kernel.save_view(&c, &b.table, &name, role, &def).await?;
    Ok((StatusCode::CREATED, Json(v.json())))
}

async fn change_view(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path((e, i)): Path<(String, String)>,
    Json(body): Json<J>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = bp(&s, &e)?;
    let o = view_body(&body)?;
    let ch = kernel::ViewChange {
        name: opt_text(o, "name")?.flatten(),
        role: opt_text(o, "role")?,
        definition: o.get("definition").cloned(),
    };
    let v = s
        .kernel
        .change_view(&c, &b.table, bad_id(&i)?.0, ch)
        .await?;
    Ok(Json(v.json()))
}

async fn delete_view(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path((e, i)): Path<(String, String)>,
) -> Result<StatusCode, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = bp(&s, &e)?;
    s.kernel.delete_view(&c, &b.table, bad_id(&i)?.0).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_cell_neutralises_every_formula_lead() {
        for lead in ['=', '+', '-', '@', '\t', '\r'] {
            let cell = csv_cell(&J::String(format!("{lead}SUM(A1)")));
            assert_eq!(cell, format!("\"'{lead}SUM(A1)\""), "lead {lead:?}");
        }
        assert_eq!(
            csv_cell(&J::String("plain \"x\"".into())),
            "\"plain \"\"x\"\"\""
        );
        assert_eq!(csv_cell(&J::Null), "\"\"");
    }
}
