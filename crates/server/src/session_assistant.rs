//! `POST /v1/occurrences/{id}/assistant` (f-ai-assistant, part 1): a tutor asks the AI about one session, to prepare
//! or run it (adapted exercises, key points, points to revisit, teaching tips). Who may ask, and which of the session's
//! facts the assistant is told, is the scheduling module's (`mod_occurrences::assistant`): a person in the call holding
//! a way `video.assistant.ways` lists; of the fields `video.assistant.context` lists, a closed choice whose value
//! `video.assistant.allowed` names, or a time; never a title, a person, a note, a reference or a field the blueprint
//! marks internal. Anyone else gets the answer an unknown session gets.
//!
//! The conversation is the page's, as the help chat's: the body carries it, nothing here keeps it, and the gate stores
//! no word of it. No model call: the gate holds the simulator only. Off until the agency lists `session_assistant` in
//! `ai.features`; the gate refuses before anything is sent when it is off, unconnected or over the month's limit.
use adapter_ai::Gate;
use adapter_ai::simulator::Simulator;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Json, Router};
use kernel_api::assistant::{AiRequest, Assistant};
use kernel_api::{PortError, Reason, RecordId, Uuid};
use serde_json::{Value as J, json};

use crate::api::joiner;
use crate::help_chat::{Body, conversation, not_a_conversation};
use crate::{Problem, Shared, ctx};

/// The feature (`packs/core/ai-features.yaml`): declared without personal data, since nothing of a person is told.
pub const FEATURE: &str = "session_assistant";

/// What the assistant is told before the session's facts: platform text only.
pub const INSTRUCTIONS: &str = "You help the person who leads one tutoring session prepare and run it: adapted exercises, key \
     points, points to revisit, teaching tips. Answer briefly and plainly, in the language of the question. You know \
     only the session's facts below, never who the pupils are; if a question names or describes a pupil, do not \
     repeat it and ask them to leave names out. The session's times are the agency's local time, in the zone its time_zone line names.";

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/occurrences/{id}/assistant", post(ask))
}

/// [`INSTRUCTIONS`], then the session's facts one per line, then the conversation as it came.
fn request(facts: &[String], b: Body) -> Result<AiRequest, Problem> {
    let mut instructions = String::from(INSTRUCTIONS);
    if !facts.is_empty() {
        instructions.push_str("\n\nThe session:\n");
        instructions.push_str(&facts.join("\n"));
    }
    Ok(AiRequest {
        feature: FEATURE.into(),
        instructions,
        messages: conversation(b)?,
    })
}

/// The question the gate would be asked for `occurrence` by the person behind `c`, or the refusal they get: what
/// reaches the provider, and nothing else. Public so a test reads it whole.
pub async fn question(
    s: &Shared,
    c: &kernel_api::RequestCtx,
    occurrence: RecordId,
    body: Result<Body, JsonRejection>,
) -> Result<AiRequest, Problem> {
    let (_, who) = joiner(s, c, occurrence).await?;
    let facts = s
        .derivation()?
        .assistant_context(c, occurrence, &who)
        .await?;
    // The body is judged only once the caller may ask: nobody else learns anything of it.
    request(&facts, body.map_err(not_a_conversation)?)
}

/// `{messages: [{from: person|assistant, text}]}`, oldest first, the last the person's: `{text, cut_short}`.
async fn ask(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
    body: Result<Json<Body>, JsonRejection>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let o = Uuid::parse_str(&i).map(RecordId).map_err(|_| {
        Problem(PortError::Invalid(
            Reason::new("field.wrong_type").with("field", "id"),
        ))
    })?;
    let request = question(&s, &c, o, body.map(|Json(b)| b)).await?;
    let gate = Gate::new(s.kernel.clone(), vec![Box::new(Simulator)]);
    let a = gate.ask(&c, &request).await?;
    Ok(Json(json!({ "text": a.text, "cut_short": !a.complete })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernel_api::assistant::{AiMessage, Speaker};

    #[test]
    fn the_question_is_the_platform_text_the_sessions_facts_and_the_conversation() {
        let b: Body = serde_json::from_value(
            json!({ "messages": [{ "from": "person", "text": "Key points?" }] }),
        )
        .unwrap();
        let got = request(&["kind: tutorial".into()], b).unwrap_or_else(|e| panic!("{:?}", e.0));
        assert_eq!(
            got,
            AiRequest {
                feature: "session_assistant".into(),
                instructions: format!("{INSTRUCTIONS}\n\nThe session:\nkind: tutorial"),
                messages: vec![AiMessage {
                    speaker: Speaker::Person,
                    text: "Key points?".into()
                }],
            },
            "THE QUESTION HOLDS MORE THAN THE PLATFORM TEXT, THE FACTS AND THE CONVERSATION"
        );
    }
}
