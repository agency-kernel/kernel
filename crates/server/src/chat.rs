//! The chat of a session's call (row k-call-chat-files, part 1), at `/v1/occurrences/{id}/chat`: the scheduling module
//! decides who reads and writes (`mod_occurrences::chat`); this edge reads the request and answers.
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::get,
};
use kernel_api::{RecordId, Uuid};
use mod_occurrences::chat::Message;
use serde::Deserialize;
use serde_json::{Value as J, json};

use crate::api::joiner;
use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/occurrences/{id}/chat", get(read).post(send))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChatBody {
    body: String,
}

fn occurrence(i: &str) -> Result<RecordId, Problem> {
    Uuid::parse_str(i).map(RecordId).map_err(|_| {
        Problem(kernel_api::PortError::Invalid(
            kernel_api::Reason::new("field.wrong_type").with("field", "id"),
        ))
    })
}

fn message(m: &Message) -> J {
    json!({ "id": m.id, "by": m.by, "body": m.body, "sent_at": m.sent_at.to_rfc3339() })
}

/// The messages still shown, oldest first, and whether this person may write now; anyone the module does not let
/// read gets the answer an unknown session gets.
async fn read(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let o = occurrence(&i)?;
    let (_, who) = joiner(&s, &c, o).await?;
    let chat = s.derivation()?.chat(&c, o, &who).await?;
    Ok(Json(json!({
        "messages": chat.messages.iter().map(message).collect::<Vec<_>>(),
        "may_write": chat.may_write,
        "max_chars": chat.max_chars,
    })))
}

/// A message from the person signed in, under their own name.
async fn send(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
    Json(b): Json<ChatBody>,
) -> Result<(StatusCode, Json<J>), Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let o = occurrence(&i)?;
    let (_, who) = joiner(&s, &c, o).await?;
    let m = s.derivation()?.send_message(&c, o, &who, &b.body).await?;
    Ok((StatusCode::CREATED, Json(message(&m))))
}
