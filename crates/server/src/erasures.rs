//! Erasing a person, for staff with the action `erase` on their record (ADR 048, kernel `erase::ask`).
//!
//! On `/v1/records/{entity}/{id}/erasure`: `GET` answers `{ "request" }`, the last one or null; `POST`, no body, asks;
//! `DELETE` calls off. On `…/erasure/hold`: `POST` with `{ "reason" }` stops it, asked or not yet; `DELETE` lets it go.
//! Each write answers `{ "request" }` as it stands then. The work itself is the worker's.
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use kernel::{EraseAct, EraseStatus};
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
}

fn shown(e: Option<EraseStatus>) -> Json<J> {
    let at = |t: Option<DateTime<Utc>>| t.map(|t| t.to_rfc3339());
    Json(json!({ "request": e.map(|e| json!({
        "asked_at": at(e.asked_at),
        "due_at": at(e.due_at),
        "held_at": at(e.held_at),
        "started_at": at(e.started_at),
        "ended_at": at(e.ended_at),
        "called_off": e.called_off,
        "refused": e.refused,
    })) }))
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
