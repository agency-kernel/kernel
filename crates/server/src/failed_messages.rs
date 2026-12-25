//! `GET /v1/messages/failed`: the messages that were not sent, for staff (`kernel::messaging::failed`). The kernel
//! decides who reads it and which rows; this edge only shapes the JSON.
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use kernel_api::{PortError, Reason};
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/messages/failed", get(list))
}

async fn list(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Query(q): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<J>, Problem> {
    if let Some(k) = q.keys().next() {
        return Err(Problem(PortError::Invalid(
            Reason::new("field.unknown").with("field", k.as_str()),
        )));
    }
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let page = s.kernel.failed_messages(&c).await?;
    let items: Vec<J> = page.items.iter().map(|i| i.json()).collect();
    Ok(Json(json!({ "items": items, "more": page.more })))
}
