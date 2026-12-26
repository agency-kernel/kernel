//! `/v1/matching`: the matching module's routes (ADR 022). Every body names its matcher (`matcher`, declared in the
//! pack's `matching.yaml`); the module runs it with the caller's context, so candidates are only ever what the
//! caller may see and every write is the caller's own, checked by the kernel.
//!
//! A proposal and its accept take flat bodies, so a route form or a row action can post them (their `input:` in
//! `crates/server/routes.yaml`): a proposal's body is `matcher`, the matcher's request fields and, optionally, the
//! party the proposal is for (the matcher's `proposal.party`); an accept's is `matcher`. A field the matcher does not
//! declare, or a required one left out, is refused before anything runs, as the body extractor refuses it (plain
//! text naming the body's fields), so the form's declared inputs and the handler cannot drift apart unnoticed. Group
//! drafts keep `{matcher, request, ...}`.
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use kernel::record_json;
use kernel_api::{PortError, Reason, RecordId, Uuid};
use mod_matching::{GROUP_MEMBERS, GROUP_PARTY, Ranked};
use serde::Deserialize;
use serde_json::{Map, Value as J, json};

use crate::{Problem, Shared, ctx};

/// Body keys: the matcher's id and the request.
const MATCHER: &str = "matcher";
const REQUEST: &str = "request";
/// Slot check keys: the side and the party asked about.
const SIDE: &str = "side";
const PARTY: &str = "party";
/// Counterparts key: the party of the other side the people found must pair with.
const OF: &str = "of";

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/matching/proposals", post(propose))
        .route("/v1/matching/proposals/{id}/accept", post(accept))
        .route("/v1/matching/group-drafts", post(group_draft))
        .route("/v1/matching/group-drafts/confirm", post(confirm_group))
        .route("/v1/matching/status", post(status))
        .route("/v1/matching/slot-check", post(slot_check))
        .route("/v1/matching/candidates", post(candidates))
        .route("/v1/matching/counterparts", post(counterparts))
}

fn wrong_type(field: &str) -> Problem {
    Problem(PortError::Invalid(
        Reason::new("field.wrong_type").with("field", field),
    ))
}

/// The matcher id and the request object of a group route's body (with the members and the chosen party added to it).
fn parts(b: &J, extra: &[&str]) -> Result<(String, J), Problem> {
    let o = b.as_object().ok_or_else(|| wrong_type(REQUEST))?;
    let matcher = o
        .get(MATCHER)
        .and_then(J::as_str)
        .ok_or_else(|| wrong_type(MATCHER))?
        .to_string();
    let mut req: Map<String, J> = match o.get(REQUEST) {
        Some(J::Object(r)) => r.clone(),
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

/// Why a flat body was not run: refused before anything runs, in the body extractor's words (422, plain text), or
/// a problem of the module or the kernel.
enum Refused {
    Body(String),
    Problem(Problem),
}

impl From<Problem> for Refused {
    fn from(p: Problem) -> Self {
        Refused::Problem(p)
    }
}

impl From<PortError> for Refused {
    fn from(e: PortError) -> Self {
        Refused::Problem(Problem(e))
    }
}

impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        match self {
            Refused::Body(what) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
                format!("Failed to deserialize the JSON body into the target type: {what}"),
            )
                .into_response(),
            Refused::Problem(p) => p.into_response(),
        }
    }
}

/// `expected one of `a`, `b`` (or `expected `a`` for one), as serde lists the fields of a body.
fn expected(names: &[&str]) -> String {
    let each: Vec<String> = names.iter().map(|n| format!("`{n}`")).collect();
    match each.as_slice() {
        [one] => format!("expected {one}"),
        _ => format!("expected one of {}", each.join(", ")),
    }
}

/// A flat proposal body: the matcher's id, its request and the party named (if any). Unknown and missing required
/// fields are refused as the extractor refuses them; values are typed by the module (`matching.request_invalid`).
fn flat_proposal(s: &Shared, mut b: Map<String, J>) -> Result<(String, J, Option<Uuid>), Refused> {
    let matcher = match b.remove(MATCHER) {
        Some(J::String(m)) => m,
        Some(_) => return Err(wrong_type(MATCHER).into()),
        None => return Err(Refused::Body(format!("missing field `{MATCHER}`"))),
    };
    let m = s.matching().matcher(&matcher).map_err(Refused::from)?;
    let party = m.proposal.party.as_str();
    let mut names = vec![MATCHER, party];
    names.extend(m.request.iter().map(|r| r.name.as_str()));
    if let Some(k) = b.keys().find(|k| !names.contains(&k.as_str())) {
        return Err(Refused::Body(format!(
            "unknown field `{k}`, {}",
            expected(&names)
        )));
    }
    if let Some(r) = m
        .request
        .iter()
        .find(|r| r.required && !b.contains_key(&r.name))
    {
        return Err(Refused::Body(format!("missing field `{}`", r.name)));
    }
    let only = match b.remove(party) {
        None | Some(J::Null) => None,
        Some(v) => Some(
            v.as_str()
                .and_then(|x| Uuid::parse_str(x).ok())
                .ok_or_else(|| Refused::from(wrong_type(party)))?,
        ),
    };
    Ok((matcher, J::Object(b), only))
}

async fn propose(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Json(b): Json<Map<String, J>>,
) -> Result<(StatusCode, Json<J>), Refused> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let (matcher, req, only) = flat_proposal(&s, b)?;
    let (items, truncated) = s.matching().propose(&c, &matcher, &req, only).await?;
    Ok((
        StatusCode::CREATED,
        Json(
            json!({ "items": items.iter().map(record_json).collect::<Vec<_>>(), "truncated": truncated }),
        ),
    ))
}

/// An accept's body: the matcher that saved the proposal (a row action posts it with the proposal's id).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AcceptBody {
    matcher: String,
}

async fn accept(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
    Json(b): Json<AcceptBody>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let id = Uuid::parse_str(&i)
        .map(RecordId)
        .map_err(|_| wrong_type("id"))?;
    let out = s.matching().accept(&c, &b.matcher, id).await?;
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

/// A status body: the matcher, the side and the parties asked about.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatusBody {
    matcher: String,
    side: String,
    parties: Vec<Uuid>,
}

async fn status(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Json(b): Json<StatusBody>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let (items, truncated) = s
        .matching()
        .status(&c, &b.matcher, &b.side, &b.parties)
        .await?;
    Ok(Json(json!({
        "items": items.iter().map(status_json).collect::<Vec<_>>(),
        "truncated": truncated,
    })))
}

/// A slot check's body is flat: `matcher`, `side`, `party` and the matcher's slot request fields.
async fn slot_check(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Json(mut b): Json<Map<String, J>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let mut text = |k: &str| match b.remove(k) {
        Some(J::String(v)) => Ok(v),
        _ => Err(wrong_type(k)),
    };
    let matcher = text(MATCHER)?;
    let side = text(SIDE)?;
    let party = Uuid::parse_str(&text(PARTY)?).map_err(|_| wrong_type(PARTY))?;
    let (items, truncated) = s
        .matching()
        .slot_check(&c, &matcher, &side, party, &J::Object(b))
        .await?;
    Ok(Json(json!({
        "items": items.iter().map(|t| json!({
            "taken": record_json(&t.proposal), "outcome": record_json(&t.outcome),
        })).collect::<Vec<_>>(),
        "truncated": truncated,
    })))
}

/// The candidates a proposal would name, ranked, writing nothing: the proposal's flat body.
async fn candidates(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Json(b): Json<Map<String, J>>,
) -> Result<Json<J>, Refused> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let (matcher, req, only) = flat_proposal(&s, b)?;
    let r = s.matching().rank(&c, &matcher, &req, only).await?;
    Ok(Json(ranked_json(&r)))
}

fn status_json(x: &mod_matching::holds::Status) -> J {
    json!({
        "party": x.party, "held": x.held, "places": x.places, "left": x.left,
        "status": x.status, "level": x.level,
    })
}

/// A counterparts body is flat: `matcher`, `side`, optionally `of` (a party of the other side, whom the people
/// found must pair with under the compatibility rules) and the side's `find.request` fields (the slot).
async fn counterparts(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Json(mut b): Json<Map<String, J>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let mut text = |k: &str| match b.remove(k) {
        Some(J::String(v)) => Ok(v),
        _ => Err(wrong_type(k)),
    };
    let matcher = text(MATCHER)?;
    let side = text(SIDE)?;
    let of = match b.remove(OF) {
        None | Some(J::Null) => None,
        Some(J::String(v)) => Some(Uuid::parse_str(&v).map_err(|_| wrong_type(OF))?),
        Some(_) => return Err(wrong_type(OF)),
    };
    let r = s
        .matching()
        .counterparts(&c, &matcher, &side, &J::Object(b), of)
        .await?;
    let fits = |xs: &[mod_matching::holds::Fit]| -> Vec<J> {
        xs.iter()
            .map(|f| {
                let mut o = status_json(&f.status);
                o["window"] = record_json(&f.window);
                o
            })
            .collect()
    };
    Ok(Json(json!({
        "unmatched": fits(&r.unmatched),
        "matched": fits(&r.matched),
        "truncated": r.truncated,
    })))
}
