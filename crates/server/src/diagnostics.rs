//! `POST /v1/diagnostics`: a crash report or a failed call from a member's app (k-client-diagnostics, kernel
//! `diagnostics`). The kernel decides access (Cedar `create` on `Diagnostics`), checks the closed schema and scrubs the
//! text; no actor and no address is kept. `kept: false` when diagnostics are off for the platform or the agency. The
//! edge limits of the member's token apply as to any write. An operator reads them only under a live support grant of
//! theirs (`GET /v1/platform/tenants/{id}/support/{grant}/diagnostics`).
use axum::extract::State;
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/diagnostics", post(send))
}

async fn send(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Json(body): Json<J>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let kept = s.kernel.record_diagnostic(&c, &body).await?;
    Ok(Json(json!({ "kept": kept })))
}
