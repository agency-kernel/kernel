//! Family codes (f-family-code, kernel `identity::family`).
//!
//! - `POST /v1/records/{entity}/{id}/family-code`, no body: someone who may edit that person's record gets a new
//!   6-digit code for them, `{ "code", "person", "expires_at" }`, answered once and never again (the open code
//!   before it stops working).
//! - `POST /v1/family-codes/use` with `{ "membership_id", "code" }`: a signed-in guardian names one of their own
//!   guardian memberships and the code they were given; the answer is `{ "child" }`, the person now listed in it.
use axum::Json;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use kernel_api::{PortError, Reason, RecordId};
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/records/{entity}/{id}/family-code", post(issue))
        .route("/v1/family-codes/use", post(use_code))
}

fn wrong(field: &str) -> Problem {
    Problem(PortError::Invalid(
        Reason::new("field.wrong_type").with("field", field),
    ))
}

async fn issue(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path((entity, id)): Path<(String, uuid::Uuid)>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = crate::records::bp(&s, &entity)?;
    let issued = s
        .kernel
        .issue_family_code(&c, b.table.as_str(), RecordId(id))
        .await
        .map_err(PortError::from)?;
    Ok(Json(json!({
        "code": issued.code,
        "person": issued.person.0,
        "expires_at": issued.expires_at.to_rfc3339(),
    })))
}

async fn use_code(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Json(body): Json<J>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let membership = body
        .get("membership_id")
        .and_then(J::as_str)
        .and_then(|m| m.parse::<uuid::Uuid>().ok())
        .ok_or_else(|| wrong("membership_id"))?;
    let code = body
        .get("code")
        .and_then(J::as_str)
        .ok_or_else(|| wrong("code"))?;
    let child = s
        .kernel
        .use_family_code(&c, membership, code)
        .await
        .map_err(PortError::from)?;
    Ok(Json(json!({ "child": child.0 })))
}
