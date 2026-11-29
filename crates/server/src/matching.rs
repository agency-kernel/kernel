//! `/v1/matching`: the matching module's routes (ADR 022). Every body names its matcher (`matcher`, declared in the
//! pack's `matching.yaml`); the module runs it with the caller's context, so candidates are only ever what the
//! caller may see and every write is the caller's own, checked by the kernel.
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use kernel::record_json;
use kernel_api::{PortError, Reason, RecordId, Uuid};
use mod_matching::{GROUP_MEMBERS, GROUP_PARTY, Ranked};
use serde_json::{Map, Value as J, json};

use crate::{Problem, Shared, ctx};

/// Body keys: the matcher's id and the request.
const MATCHER: &str = "matcher";
const REQUEST: &str = "request";

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/matching/proposals", post(propose))
        .route("/v1/matching/proposals/{id}/accept", post(accept))
        .route("/v1/matching/group-drafts", post(group_draft))
        .route("/v1/matching/group-drafts/confirm", post(confirm_group))
}

fn wrong_type(field: &str) -> Problem {
    Problem(PortError::Invalid(
        Reason::new("field.wrong_type").with("field", field),
    ))
}

/// The matcher id and the request object of a body (group routes add the members and the chosen party to it).
fn parts(b: &J, extra: &[&str]) -> Result<(String, J), Problem> {
    let o = b.as_object().ok_or_else(|| wrong_type(REQUEST))?;
    let matcher = o
        .get(MATCHER)
        .and_then(J::as_str)
        .ok_or_else(|| wrong_type(MATCHER))?
        .to_string();
    let mut req: Map<String, J> = match o.get(REQUEST) {
        Some(J::Object(r)) => r.clone(),
        None if extra.is_empty() && o.len() == 1 => Map::new(),
        _ => return Err(wrong_type(REQUEST)),
    };
    for k in extra {
        if let Some(v) = o.get(*k) {
            req.insert((*k).to_string(), v.clone());
        }
    }
    if let Some(k) = o
        .keys()
        .find(|k| *k != MATCHER && *k != REQUEST && !extra.contains(&k.as_str()))
    {
        return Err(Problem(PortError::Invalid(
            Reason::new("field.unknown").with("field", k.as_str()),
        )));
    }
    Ok((matcher, J::Object(req)))
}

fn ranked_json(r: &Ranked) -> J {
    json!({
        "candidates": r.candidates.iter().map(|c| json!({
            "party": c.party, "score": c.score, "reasons": c.reasons,
            "window": record_json(&c.window), "ledger": record_json(&c.ledger),
        })).collect::<Vec<_>>(),
        "truncated": r.truncated,
    })
}

async fn propose(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Json(b): Json<J>,
) -> Result<(StatusCode, Json<J>), Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let (matcher, req) = parts(&b, &[])?;
    let (items, truncated) = s.matching().propose(&c, &matcher, &req).await?;
    Ok((
        StatusCode::CREATED,
        Json(
            json!({ "items": items.iter().map(record_json).collect::<Vec<_>>(), "truncated": truncated }),
        ),
    ))
}

async fn accept(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
    Json(b): Json<J>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let id = Uuid::parse_str(&i)
        .map(RecordId)
        .map_err(|_| wrong_type("id"))?;
    let (matcher, _) = parts(&b, &[])?;
    let out = s.matching().accept(&c, &matcher, id).await?;
    Ok(Json(json!({ "outcome": record_json(&out) })))
}

async fn group_draft(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Json(b): Json<J>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let (matcher, req) = parts(&b, &[GROUP_MEMBERS])?;
    let r = s.matching().group_draft(&c, &matcher, &req).await?;
    Ok(Json(ranked_json(&r)))
}

async fn confirm_group(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Json(b): Json<J>,
) -> Result<(StatusCode, Json<J>), Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let (matcher, req) = parts(&b, &[GROUP_MEMBERS, GROUP_PARTY])?;
    let out = s.matching().confirm_group(&c, &matcher, &req).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "items": out.iter().map(record_json).collect::<Vec<_>>() })),
    ))
}
