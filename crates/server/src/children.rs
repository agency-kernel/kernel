//! A guardian adds their own child (f-guardian-child, kernel `identity::children`).
//!
//! `POST /v1/children` with `{ "membership_id", "entity", "fields" }`: a signed-in member names one of their own
//! guardian memberships (or none: their own, found by the kernel, which then also fills the site), the entity of the
//! child's record and its fields (never `actor_id`, which the kernel sets).
//! The kernel mints the child, lists it in that membership and creates the record as the caller, in one unit of
//! work; the answer is `{ "child", "record" }`, the record as the caller sees it.
use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::routing::post;
use kernel_api::{PortError, Reason, Record};
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/children", post(add_child))
}

fn wrong(field: &str) -> Problem {
    Problem(PortError::Invalid(
        Reason::new("field.wrong_type").with("field", field),
    ))
}

async fn add_child(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Json(body): Json<J>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let membership = match body.get("membership_id") {
        None | Some(J::Null) => None,
        Some(m) => Some(
            m.as_str()
                .and_then(|m| m.parse::<uuid::Uuid>().ok())
                .ok_or_else(|| wrong("membership_id"))?,
        ),
    };
    // An entity of the generic records edge, as `/v1/records/{entity}` names it.
    let b = crate::records::bp(
        &s,
        body.get("entity")
            .and_then(J::as_str)
            .ok_or_else(|| wrong("entity"))?,
    )?;
    let entity = b.table.as_str();
    let fields = body
        .get("fields")
        .and_then(J::as_object)
        .ok_or_else(|| wrong("fields"))?
        .iter()
        .map(|(k, v)| Ok((k.clone(), s.kernel.value_of(entity, k, v)?)))
        .collect::<Result<Record, PortError>>()?;
    let (child, record) = s
        .kernel
        .add_child(&c, membership, entity, fields)
        .await
        .map_err(PortError::from)?;
    Ok(Json(
        json!({ "child": child.0, "record": kernel::record_json(&record) }),
    ))
}
