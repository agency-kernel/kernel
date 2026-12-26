//! Family codes (f-family-code, kernel `identity::family`).
//!
//! `POST /v1/records/{entity}/{id}/family-code`, no body: someone who may edit that person's record gets a new
//! 6-digit code for them, `{ "code", "person", "expires_at" }`, answered once and never again (the open code
//! before it stops working).
use axum::Json;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use kernel_api::{PortError, RecordId};
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/records/{entity}/{id}/family-code", post(issue))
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
