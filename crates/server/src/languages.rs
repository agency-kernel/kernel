//! `GET /v1/languages`: the languages the caller's agency offers in its apps and the one they open in
//! (f-app-language, `kernel::languages`). The kernel decides access (Cedar `view` on `Languages`); this edge shapes
//! the JSON.
use axum::extract::State;
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/languages", get(read))
}

async fn read(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let l = s.kernel.app_languages(&c).await?;
    Ok(Json(json!({ "offered": l.offered, "default": l.default })))
}
