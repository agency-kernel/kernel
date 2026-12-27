//! Support access over HTTP (ADR 029 item 3): an operator asks, a second one countersigns, either ends; reads of a tenant's
//! records under a live grant; and the tenant admin's own list, with the way to end one.
use std::collections::BTreeMap;

use axum::extract::{OriginalUri, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::{Extension, Json};
use kernel::platform::support::SupportGrant;
use kernel::record_json;
use kernel_api::{PortError, PortResult, Reason, RecordId, TenantId, Uuid};
use serde_json::{Value as J, json};

use super::By;
use super::tenants::no;
use crate::records::{PAGE_SIZE_MAX, bp, browse_of};
use crate::{Problem, Shared, ctx};

type Res = Result<Json<J>, Problem>;

fn shown(g: &SupportGrant) -> J {
    json!({
        "id": g.id, "tenant": g.tenant, "state": g.state, "reason": g.reason, "minutes": g.minutes,
        "needs_second": g.needs_second, "requested_by": g.requested_by, "requested_email": g.requested_email,
        "requested_at": g.requested_at, "lapses_at": g.lapses_at, "approved_by": g.approved_by,
        "approved_email": g.approved_email, "starts_at": g.starts_at, "ends_at": g.ends_at,
        "ended_at": g.ended_at, "ended_by": g.ended_by, "ended_by_operator": g.ended_by_operator,
    })
}

fn all(l: &[SupportGrant]) -> Json<J> {
    Json(json!({ "items": l.iter().map(shown).collect::<Vec<_>>() }))
}

pub(super) fn refused(code: &str) -> Problem {
    Problem(PortError::Refused(Reason::new(code)))
}

/// An id that is none answers like one nobody has.
fn tenant(id: &str, code: &str) -> Result<TenantId, Problem> {
    id.parse().map(TenantId).map_err(|_| refused(code))
}

fn grant(id: &str) -> Result<Uuid, Problem> {
    id.parse().map_err(|_| refused("platform.no_grant"))
}

/// The body's fields, `known` ones only.
pub(crate) fn fields<'a>(
    body: &'a J,
    known: &[&str],
) -> Result<&'a serde_json::Map<String, J>, Problem> {
    let m = body
        .as_object()
        .ok_or_else(|| no("field.wrong_type", "body"))?;
    match m.keys().find(|k| !known.contains(&k.as_str())) {
        Some(k) => Err(no("field.unknown", k)),
        None => Ok(m),
    }
}

pub(crate) fn reason(m: &serde_json::Map<String, J>) -> Result<&str, Problem> {
    m.get("reason")
        .ok_or_else(|| no("field.missing", "reason"))?
        .as_str()
        .ok_or_else(|| no("field.wrong_type", "reason"))
}

/// `tenant=<id>` one tenant's, else every tenant's.
pub(super) async fn list(
    State(s): State<Shared>,
    Extension(o): By,
    Query(p): Query<BTreeMap<String, String>>,
) -> Res {
    if let Some(k) = p.keys().find(|k| *k != "tenant") {
        return Err(no("field.unknown", k));
    }
    let t = p
        .get("tenant")
        .map(|t| tenant(t, "platform.unknown_tenant"))
        .transpose()?;
    Ok(all(&s.kernel.support_grants(&o, t).await?))
}

/// `{"minutes": 30, "reason": "..."}`.
pub(super) async fn request(
    State(s): State<Shared>,
    Extension(o): By,
    Path(id): Path<String>,
    Json(body): Json<J>,
) -> Result<(StatusCode, Json<J>), Problem> {
    let t = tenant(&id, "platform.unknown_tenant")?;
    let m = fields(&body, &["minutes", "reason"])?;
    let minutes = m
        .get("minutes")
        .ok_or_else(|| no("field.missing", "minutes"))?
        .as_i64()
        .ok_or_else(|| no("field.wrong_type", "minutes"))?;
    let g = s.kernel.request_support(&o, t, minutes, reason(m)?).await?;
    Ok((StatusCode::CREATED, Json(shown(&g))))
}

/// `{"reason": "..."}`, by an operator who did not ask for it.
pub(super) async fn countersign(
    State(s): State<Shared>,
    Extension(o): By,
    Path((id, g)): Path<(String, String)>,
    Json(body): Json<J>,
) -> Res {
    let t = tenant(&id, "platform.unknown_tenant")?;
    let why = reason(fields(&body, &["reason"])?)?;
    let g = s.kernel.countersign_support(&o, t, grant(&g)?, why).await?;
    Ok(Json(shown(&g)))
}

/// `{"reason": "..."}`.
pub(super) async fn end(
    State(s): State<Shared>,
    Extension(o): By,
    Path((id, g)): Path<(String, String)>,
    Json(body): Json<J>,
) -> Res {
    let t = tenant(&id, "platform.unknown_tenant")?;
    let why = reason(fields(&body, &["reason"])?)?;
    let g = s.kernel.end_support(&o, t, grant(&g)?, why).await?;
    Ok(Json(shown(&g)))
}

/// A tenant's records under the caller's live grant: filters, search, sort and pages as on `/v1/records/{entity}`.
pub(super) async fn records(
    State(s): State<Shared>,
    Extension(o): By,
    OriginalUri(uri): OriginalUri,
    Path((id, g, e)): Path<(String, String, String)>,
    Query(p): Query<BTreeMap<String, String>>,
) -> Res {
    let t = tenant(&id, "platform.no_grant")?;
    let b = bp(&s, &e)?;
    let max: PortResult<J> = s.kernel.platform_setting(PAGE_SIZE_MAX);
    let max = max?.as_u64().and_then(|m| u32::try_from(m).ok());
    let q = browse_of(&s, b, &p, max.unwrap_or(1), &[])?;
    // The path alone: a filter's value may be a person's name.
    let page = s
        .kernel
        .support_list(&o, t, grant(&g)?, uri.path(), &b.table, q)
        .await?;
    let items: Vec<J> = page.rows.iter().map(record_json).collect();
    Ok(Json(json!({ "items": items, "total": page.total })))
}

pub(super) async fn record(
    State(s): State<Shared>,
    Extension(o): By,
    OriginalUri(uri): OriginalUri,
    Path((id, g, e, r)): Path<(String, String, String, Uuid)>,
) -> Res {
    let t = tenant(&id, "platform.no_grant")?;
    let b = bp(&s, &e)?;
    let r = s
        .kernel
        .support_get(&o, t, grant(&g)?, uri.path(), &b.table, RecordId(r))
        .await?;
    Ok(Json(record_json(&r)))
}

/// `kind=crash|call`, `since=` (RFC 3339; a week back when absent), `limit=` (the kernel's list limits), `after=` (the
/// page before's `next`: the read goes on past it); any other key
/// is refused, as on `/v1/records/{entity}`: a mistyped filter never widens the read.
pub(super) async fn diagnostics(
    State(s): State<Shared>,
    Extension(o): By,
    OriginalUri(uri): OriginalUri,
    Path((id, g)): Path<(String, String)>,
    Query(q): Query<BTreeMap<String, String>>,
) -> Res {
    let t = tenant(&id, "platform.no_grant")?;
    if let Some(k) = q
        .keys()
        .find(|k| !["kind", "since", "limit", "after"].contains(&k.as_str()))
    {
        return Err(no("field.unknown", k));
    }
    let since = match q.get("since") {
        None => None,
        Some(v) => Some(
            chrono::DateTime::parse_from_rfc3339(v)
                .map_err(|_| no("diagnostics.invalid", "since"))?
                .to_utc(),
        ),
    };
    let limit = match q.get("limit") {
        None => None,
        Some(v) => Some(
            v.parse::<u32>()
                .map_err(|_| no("field.wrong_type", "limit"))?,
        ),
    };
    let after = match q.get("after") {
        None => None,
        Some(v) => Some(
            v.parse::<Uuid>()
                .map_err(|_| no("field.wrong_type", "after"))?,
        ),
    };
    let f = kernel::DiagnosticsFilter {
        kind: q.get("kind").cloned(),
        since,
        limit,
        after,
    };
    let page = s
        .kernel
        .support_diagnostics(&o, t, grant(&g)?, uri.path(), f)
        .await?;
    Ok(Json(
        json!({ "items": page.items, "more": page.more, "next": page.next }),
    ))
}

pub(super) async fn of_tenant(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<Extension<crate::auth::SignedIn>>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    Ok(all(&s.kernel.tenant_support_grants(&c).await?))
}

/// `{"reason": "..."}`, or `{}`: ending never waits for words.
pub(super) async fn end_of_tenant(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<Extension<crate::auth::SignedIn>>,
    Path(id): Path<Uuid>,
    Json(body): Json<J>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let m = fields(&body, &["reason"])?;
    let why = m.contains_key("reason").then(|| reason(m)).transpose()?;
    Ok(Json(shown(
        &s.kernel.end_tenant_support(&c, id, why).await?,
    )))
}
