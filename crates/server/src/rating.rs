//! How a session's call went (row k-call-rating), at `POST /v1/occurrences/{id}/rating`: the scheduling module decides
//! who is asked and keeps one answer per person per session (`mod_occurrences::rating`); this edge reads the request
//! and answers.
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::post,
};
use kernel_api::{RecordId, Uuid};
use serde::Deserialize;
use serde_json::json;

use crate::api::joiner;
use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/occurrences/{id}/rating", post(rate))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RatingBody {
    /// 1 to 5, or none (left out or null) for "not now".
    #[serde(default)]
    stars: Option<i64>,
}

/// The answer of the person signed in: once per session, for a person `video.rating.ways` names; anyone else gets the
/// answer an unknown session gets.
async fn rate(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
    Json(b): Json<RatingBody>,
) -> Result<(StatusCode, Json<serde_json::Value>), Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let o = Uuid::parse_str(&i).map(RecordId).map_err(|_| {
        Problem(kernel_api::PortError::Invalid(
            kernel_api::Reason::new("field.wrong_type").with("field", "id"),
        ))
    })?;
    let (_, who) = joiner(&s, &c, o).await?;
    s.derivation()?.rate(&c, o, &who, b.stars).await?;
    Ok((StatusCode::CREATED, Json(json!({ "stars": b.stars }))))
}
