//! Ending a role (k-access-end): `POST /v1/memberships/{id}/end` ends a membership now, for a writer who could
//! grant it. From then on it gives its person no right and no address; their next request is judged without it.
use axum::Json;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use kernel_api::PortError;
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/memberships/{id}/end", post(end))
}

async fn end(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(id): Path<String>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let id = crate::records::bad_id(&id)?;
    let row = s
        .kernel
        .end_membership(&c, id.0)
        .await
        .map_err(PortError::from)?;
    Ok(Json(json!({ "record": kernel::record_json(&row) })))
}
