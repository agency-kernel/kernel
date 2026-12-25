//! Proving a contact (k-contact-unique, kernel `contact_codes`), for the person a record is about, on the contact it
//! holds now.
//!
//! - `POST /v1/records/{entity}/{id}/contact-code` `{"field": "email"}`: sends a code to it; answers `{}`.
//! - `POST /v1/records/{entity}/{id}/contact-code/check` `{"field", "code"}`: a right code marks it proved; answers
//!   `{}`. Anything else about the code answers `identity.code_invalid`, a contact someone else has proved included.
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Extension, Json, Router};
use kernel_api::{RecordId, Uuid};
use serde::Deserialize;
use serde_json::{Value as J, json};

use crate::auth::SignedIn;
use crate::records::bp;
use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/records/{entity}/{id}/contact-code", post(send))
        .route("/v1/records/{entity}/{id}/contact-code/check", post(check))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Contact {
    field: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Proof {
    field: String,
    code: String,
}

async fn send(
    State(s): State<Shared>,
    signed: Option<Extension<SignedIn>>,
    h: HeaderMap,
    Path((entity, id)): Path<(String, Uuid)>,
    Json(b): Json<Contact>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let table = &bp(&s, &entity)?.table;
    s.dispatcher()?
        .send_contact_code(&c, table, RecordId(id), &b.field)
        .await?;
    Ok(Json(json!({})))
}

async fn check(
    State(s): State<Shared>,
    signed: Option<Extension<SignedIn>>,
    h: HeaderMap,
    Path((entity, id)): Path<(String, Uuid)>,
    Json(b): Json<Proof>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let table = &bp(&s, &entity)?.table;
    s.kernel
        .check_contact_code(&c, table, RecordId(id), &b.field, &b.code)
        .await
        .map_err(kernel_api::PortError::from)?;
    Ok(Json(json!({})))
}
