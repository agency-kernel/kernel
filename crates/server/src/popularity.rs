//! How popular each weekly slot of a programme is (`GET /v1/programmes/{id}/slot-popularity`), worked out on read from
//! the caller's own lists (`mod_occurrences::popularity`).
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use kernel_api::{Clock, PortError, Reason, RecordId, Uuid};
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/programmes/{id}/slot-popularity", get(slots))
}

async fn slots(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let id = Uuid::parse_str(&i).map(RecordId).map_err(|_| {
        Problem(PortError::Invalid(
            Reason::new("field.wrong_type").with("field", "id"),
        ))
    })?;
    let held = s.kernel.signer(&c).await?.roles;
    let now = s.clock.now(c.tenant);
    let p =
        mod_occurrences::popularity::popularity(s.kernel.as_ref(), s.manifest, now, &c, &held, id)
            .await?;
    let slots: Vec<J> = p
        .slots
        .iter()
        .map(|r| {
            json!({
                "weekday": r.slot.weekday, "start_minute": r.slot.start_minute, "end_minute": r.slot.end_minute,
                "time_zone": r.slot.time_zone, "rates": r.rates,
            })
        })
        .collect();
    Ok(Json(json!({ "slots": slots, "truncated": p.truncated })))
}
