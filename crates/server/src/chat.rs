//! The chat of a session's call (row k-call-chat-files, part 1), at `/v1/occurrences/{id}/chat`: the scheduling module
//! decides who reads and writes (`mod_occurrences::chat`); this edge reads the request and answers. A message sent
//! is told to the call on the `chat` topic (row k-call-chat-trace, part 2), as the board tells its changes: through
//! the video provider's server API, `{"t":"message","id":..,"sent_at":..}`, never the text, so the provider never
//! carries what was written and a page reads the chat again, under the module's rules (a staff read leaves its
//! trace). A call that does not hear it (no provider, a demo link, the provider unreachable) still has the message.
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
use crate::board::tell;
use crate::{Problem, Shared, ctx};

/// The topic the call hears of new chat messages on (the page listens to it).
pub const TOPIC: &str = "chat";

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/occurrences/{id}/chat", get(read).post(send))
        .route("/v1/occurrences/{id}/chat/reads", get(reads))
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

/// The traces of staff reading this session's chat, newest hour first (row k-call-chat-trace): for a person who may
/// watch it, at any time; anyone else gets the answer an unknown session gets.
async fn reads(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let o = occurrence(&i)?;
    let (_, who) = joiner(&s, &c, o).await?;
    let reads = s.derivation()?.chat_reads(&c, o, &who).await?;
    Ok(Json(json!({
        "items": reads.iter().map(|r| json!({
            "reader_id": r.reader, "hour": r.hour.to_rfc3339(), "read_at": r.first_at.to_rfc3339(),
        })).collect::<Vec<_>>(),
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
    let sent = s.derivation()?.send_message(&c, o, &who, &b.body).await?;
    let m = &sent.message;
    tell(
        &c,
        &sent.room_link,
        TOPIC,
        &json!({ "t": "message", "id": m.id, "sent_at": m.sent_at.to_rfc3339() }),
    )
    .await;
    Ok((StatusCode::CREATED, Json(message(m))))
}
