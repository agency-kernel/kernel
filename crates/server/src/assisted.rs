//! `/v1/assisted-access`: a member asks to see what another member sees, and that person's answer
//! (docs/assisted-access.md, `kernel::assisted`). The kernel decides everything; this edge parses the request and shapes
//! the JSON.
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use kernel::assisted::AssistedRequest;
use kernel_api::Uuid;
use serde_json::{Value as J, json};

use crate::platform::{fields, no, reason};
use crate::records::bad_id;
use crate::{Problem, Shared, ctx};

type Signed = Option<Extension<crate::auth::SignedIn>>;

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/assisted-access", get(list).post(ask))
        .route("/v1/assisted-access/{id}/accept", post(accept))
        .route("/v1/assisted-access/{id}/refuse", post(refuse))
        .route("/v1/assisted-access/{id}/end", post(end))
}

fn shown(r: &AssistedRequest) -> J {
    json!({
        "id": r.id, "state": r.state, "helper": r.helper, "helper_role": r.helper_role, "helper_name": r.helper_name,
        "person": r.person, "person_name": r.person_name, "reason": r.reason, "minutes": r.minutes,
        "asked_at": r.asked_at, "lapses_at": r.lapses_at, "answered_at": r.answered_at, "ends_at": r.ends_at,
        "ended_at": r.ended_at, "ended_by": r.ended_by,
    })
}

/// The caller's own requests and those about them; `me` tells the two sides apart.
async fn list(State(s): State<Shared>, h: HeaderMap, signed: Signed) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let l = s.kernel.assisted_requests(&c).await?;
    Ok(Json(
        json!({ "me": c.actor.0, "items": l.iter().map(shown).collect::<Vec<_>>() }),
    ))
}

/// `{"person": "<user id>", "minutes": 15, "reason": "..."}`.
async fn ask(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Signed,
    Json(body): Json<J>,
) -> Result<(StatusCode, Json<J>), Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let m = fields(&body, &["person", "minutes", "reason"])?;
    let get = |k: &str| m.get(k).ok_or_else(|| no("field.missing", k));
    let person: Uuid = get("person")?
        .as_str()
        .and_then(|p| p.parse().ok())
        .ok_or_else(|| no("field.wrong_type", "person"))?;
    let minutes = get("minutes")?
        .as_i64()
        .ok_or_else(|| no("field.wrong_type", "minutes"))?;
    let r = s
        .kernel
        .ask_assisted(&c, person, minutes, reason(m)?)
        .await?;
    Ok((StatusCode::CREATED, Json(shown(&r))))
}

/// The answers and the end take an empty object: nobody owes a reason for saying no.
async fn answer(
    s: &Shared,
    h: &HeaderMap,
    signed: Signed,
    id: &str,
    body: &J,
    yes: bool,
) -> Result<Json<J>, Problem> {
    let c = ctx(s, h, signed.as_deref()).await?;
    fields(body, &[])?;
    let r = s.kernel.answer_assisted(&c, bad_id(id)?.0, yes).await?;
    Ok(Json(shown(&r)))
}

async fn accept(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Signed,
    Path(id): Path<String>,
    Json(body): Json<J>,
) -> Result<Json<J>, Problem> {
    answer(&s, &h, signed, &id, &body, true).await
}

async fn refuse(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Signed,
    Path(id): Path<String>,
    Json(body): Json<J>,
) -> Result<Json<J>, Problem> {
    answer(&s, &h, signed, &id, &body, false).await
}

async fn end(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Signed,
    Path(id): Path<String>,
    Json(body): Json<J>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    fields(&body, &[])?;
    let r = s.kernel.end_assisted(&c, bad_id(&id)?.0).await?;
    Ok(Json(shown(&r)))
}
