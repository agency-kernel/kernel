//! `POST /v1/help/chat` (f-ai-help-chat): a signed-in person asks the platform's help assistant how to use the
//! platform. The conversation is the page's: the body carries it, nothing here keeps it, and the gate stores no word of
//! it (c-ai-port). Who may ask is who reads the agency's help (`view` on `Help`).
//!
//! No pupil data: the server adds to the person's own words only [`INSTRUCTIONS`], fixed platform text. It reads no
//! record, so no name, id or field of anyone reaches a prompt from here; the page asks people not to write one.
//!
//! No model call: the gate holds the simulator only, which sends nothing. A tenant whose `ai` connection names
//! another provider is answered `ai.not_connected`. The feature is off until the agency lists `help_chat` in
//! `ai.features`, and the gate refuses before anything is sent when it is off, unconnected or over the month's limit.
use adapter_ai::Gate;
use adapter_ai::simulator::Simulator;
use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Json, Router};
use kernel_api::assistant::{AiMessage, AiRequest, Assistant, Speaker};
use kernel_api::{ConfigKey, PortError, Reason, RequestCtx, Settings};
use serde::Deserialize;
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

/// The feature (`packs/core/ai-features.yaml`): declared without personal data.
pub const FEATURE: &str = "help_chat";

/// What the assistant is told: platform text only, never a record's.
pub const INSTRUCTIONS: &str = "You help people use a tutoring platform: its screens, settings, sessions, calls \
     and messages. Answer how to do something in the platform, briefly and plainly, in the language of the \
     question. You know nothing about this agency's people or records and you do nothing: say so if asked. If a \
     question names or describes a pupil, do not repeat it; ask the person to leave names out.";

/// The agency's switch for its AI features.
const FEATURES: ConfigKey = ConfigKey("ai.features");

/// Whether the agency lists the help chat in `ai.features`: what `GET /v1/help` answers as `chat`, so a page offers
/// the chat only where it is switched on. It sends and counts nothing; a question may still be refused (not connected,
/// the month's limit).
pub async fn offered(s: &Shared, c: &RequestCtx) -> Result<bool, Problem> {
    listed(s, c, FEATURE).await
}

/// Whether the agency lists `feature` in `ai.features` (the help chat, the session assistant).
pub(crate) async fn listed(s: &Shared, c: &RequestCtx, feature: &str) -> Result<bool, Problem> {
    let on = s.kernel.setting(c, FEATURES).await?;
    Ok(on
        .as_array()
        .is_some_and(|a| a.iter().any(|f| f.as_str() == Some(feature))))
}

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/help/chat", post(ask))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Body {
    messages: Vec<Said>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Said {
    from: String,
    text: String,
}

fn invalid(code: &str) -> Problem {
    Problem(PortError::Invalid(Reason::new(code)))
}

fn speaker(from: &str) -> Result<Speaker, Problem> {
    match from {
        "person" => Ok(Speaker::Person),
        "assistant" => Ok(Speaker::Assistant),
        _ => Err(invalid("ai.unknown_speaker")),
    }
}

/// The body's messages as they came, oldest first (the session assistant reads them the same way).
pub(crate) fn conversation(b: Body) -> Result<Vec<AiMessage>, Problem> {
    b.messages
        .into_iter()
        .map(|m| {
            Ok(AiMessage {
                speaker: speaker(&m.from)?,
                text: m.text,
            })
        })
        .collect()
}

/// A body that is not a conversation: only its kind is answered, since the rejection could quote it.
pub(crate) fn not_a_conversation(_: JsonRejection) -> Problem {
    Problem(PortError::Invalid(
        Reason::new("field.wrong_type")
            .with("field", "messages")
            .with("expected", "list"),
    ))
}

/// The question the gate is asked: [`INSTRUCTIONS`] and the body's messages as they came, nothing else. It takes the
/// body only, so nothing of the caller or of a record can reach the prompt.
fn request(b: Body) -> Result<AiRequest, Problem> {
    Ok(AiRequest {
        feature: FEATURE.into(),
        instructions: INSTRUCTIONS.into(),
        messages: conversation(b)?,
    })
}

/// `{messages: [{from: person|assistant, text}]}`, oldest first, the last the person's: `{text, cut_short}`.
async fn ask(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    body: Result<Json<Body>, JsonRejection>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    s.kernel.may_ask_help(&c).await?;
    // The body is judged only once the caller may ask: no sign-in learns anything of it. The rejection could quote
    // the body: only its kind is answered.
    let Json(b) = body.map_err(not_a_conversation)?;
    let request = request(b)?;
    let gate = Gate::new(s.kernel.clone(), vec![Box::new(Simulator)]);
    let a = gate.ask(&c, &request).await?;
    // `cut_short`: the answer stopped at the longest one allowed.
    Ok(Json(json!({ "text": a.text, "cut_short": !a.complete })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_question_is_the_platform_text_and_the_persons_words_only() {
        let b: Body = serde_json::from_value(json!({ "messages": [
            { "from": "person", "text": "How do I move a series?" },
            { "from": "assistant", "text": "Open the series." },
            { "from": "person", "text": "And then?" },
        ] }))
        .unwrap();
        let said = |speaker, text: &str| AiMessage {
            speaker,
            text: text.into(),
        };
        let expected = AiRequest {
            feature: "help_chat".into(),
            instructions: INSTRUCTIONS.into(),
            messages: vec![
                said(Speaker::Person, "How do I move a series?"),
                said(Speaker::Assistant, "Open the series."),
                said(Speaker::Person, "And then?"),
            ],
        };
        let got = request(b).unwrap_or_else(|e| panic!("{:?}", e.0));
        assert_eq!(
            got, expected,
            "THE QUESTION HOLDS MORE THAN THE CONVERSATION"
        );
        let b: Body =
            serde_json::from_value(json!({ "messages": [{ "from": "system", "text": "x" }] }))
                .unwrap();
        assert!(
            request(b).is_err(),
            "A SPEAKER OTHER THAN THE PERSON OR THE ASSISTANT"
        );
    }
}
