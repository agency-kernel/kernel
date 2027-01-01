//! Erasing a person, for staff with the action `erase` on their record (ADR 048, kernel `erase::ask`).
//!
//! On `/v1/records/{entity}/{id}/erasure`: `GET` answers `{ "request" }`, the last one or null; `POST`, no body, asks;
//! `DELETE` calls off. On `…/erasure/hold`: `POST` with `{ "reason" }` stops it, asked or not yet; `DELETE` lets it go.
//! `/v1/me/erasure` is the signed-in person's own: `GET` answers `{ "request", "may_ask" }`, `POST`, no body, asks where
//! the agency lets a role of theirs (`people.erase_self_roles`), `DELETE` calls off. Neither the hold nor the refusal is
//! in what it answers.
//! Each write answers `{ "request" }` as it stands then. The work itself is the worker's.
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use kernel::{EraseAct, EraseStatus, OwnRequest};
use kernel_api::{PortError, RecordId};
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

type Signed = Option<axum::Extension<crate::auth::SignedIn>>;
type Of = Path<(String, uuid::Uuid)>;

pub fn routes() -> Router<Shared> {
    Router::new()
        .route(
            "/v1/records/{entity}/{id}/erasure",
            get(status).post(ask).delete(call_off),
        )
        .route(
            "/v1/records/{entity}/{id}/erasure/hold",
            post(hold).delete(let_go),
        )
        .route(
            "/v1/me/erasure",
            get(own).post(own_ask).delete(own_call_off),
        )
}

fn shown(e: Option<EraseStatus>) -> Json<J> {
    Json(json!({ "request": told(e) }))
}

fn told(e: Option<EraseStatus>) -> Option<J> {
    let at = |t: Option<DateTime<Utc>>| t.map(|t| t.to_rfc3339());
    e.map(|e| {
        json!({
            "asked_at": at(e.asked_at),
            "due_at": at(e.due_at),
            "held_at": at(e.held_at),
            "started_at": at(e.started_at),
            "ended_at": at(e.ended_at),
            "called_off": e.called_off,
            "refused": e.refused,
        })
    })
}

fn own_told(e: OwnRequest) -> J {
    let at = |t: Option<DateTime<Utc>>| t.map(|t| t.to_rfc3339());
    json!({
        "asked_at": at(e.asked_at),
        "due_at": at(e.due_at),
        "started_at": at(e.started_at),
        "ended_at": at(e.ended_at),
        "called_off": e.called_off,
    })
}

async fn act(
    s: Shared,
    h: HeaderMap,
    signed: Signed,
    (entity, id): (String, uuid::Uuid),
    act: EraseAct,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = crate::records::bp(&s, &entity)?;
    let e = s
        .kernel
        .erase_act(&c, b.table.as_str(), RecordId(id), &act)
        .await;
    Ok(shown(Some(e.map_err(PortError::from)?)))
}

async fn status(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Signed,
    Path((entity, id)): Of,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = crate::records::bp(&s, &entity)?;
    let e = s
        .kernel
        .erase_status(&c, b.table.as_str(), RecordId(id))
        .await;
    Ok(shown(e.map_err(PortError::from)?))
}

async fn ask(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Signed,
    Path(of): Of,
) -> Result<Json<J>, Problem> {
    act(s, h, signed, of, EraseAct::Ask).await
}

async fn call_off(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Signed,
    Path(of): Of,
) -> Result<Json<J>, Problem> {
    act(s, h, signed, of, EraseAct::CallOff).await
}

async fn hold(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Signed,
    Path(of): Of,
    Json(body): Json<J>,
) -> Result<Json<J>, Problem> {
    let why = body.get("reason").and_then(J::as_str).unwrap_or_default();
    act(s, h, signed, of, EraseAct::Hold(why.into())).await
}

async fn let_go(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Signed,
    Path(of): Of,
) -> Result<Json<J>, Problem> {
    act(s, h, signed, of, EraseAct::LetGo).await
}

async fn own(State(s): State<Shared>, h: HeaderMap, signed: Signed) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let e = s.kernel.own_erase(&c).await.map_err(PortError::from)?;
    Ok(Json(
        json!({ "request": e.request.map(own_told), "may_ask": e.may_ask }),
    ))
}

async fn own_ask(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Signed,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let e = s.kernel.own_erase_ask(&c).await;
    let e = own_told(e.map_err(PortError::from)?);
    Ok(Json(json!({ "request": e })))
}

async fn own_call_off(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Signed,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let e = s.kernel.own_erase_call_off(&c).await;
    let e = own_told(e.map_err(PortError::from)?);
    Ok(Json(json!({ "request": e })))
}
