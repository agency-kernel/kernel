//! Google's Gemini API.
use adapter_ai::{Failure, Question, Reply, Service, ServiceSettings};
use kernel_api::ConfigKey;
use kernel_api::assistant::{AiAnswer, AiUse, Speaker};
use kernel_api::connections::ProviderDecl;
use serde::Deserialize;
use serde_json::json;

use crate::{Api, given};

pub const ID: &str = "gemini";
pub const KEY: ConfigKey = ConfigKey("ai.gemini_key");
const HOST: &str = "generativelanguage.googleapis.com";

pub const DECLARATION: ProviderDecl = crate::declaration(ID, &[KEY.0], &[HOST]);

pub struct Gemini(pub(crate) Api);

/// What is read of an answer. No `usageMetadata` is a lost answer: what was used must be known.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Said {
    /// None when the question itself was declined.
    #[serde(default)]
    candidates: Vec<Candidate>,
    usage_metadata: Usage,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Candidate {
    #[serde(default)]
    content: Content,
    finish_reason: String,
}

#[derive(Default, Deserialize)]
struct Content {
    #[serde(default)]
    parts: Vec<Part>,
}

#[derive(Deserialize)]
struct Part {
    #[serde(default)]
    text: String,
    /// It is the model's thinking, not its answer.
    #[serde(default)]
    thought: bool,
}

/// A count of nothing is left out: of the answer when there is none, of the thinking when there was none.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Usage {
    prompt_token_count: i64,
    candidates_token_count: Option<i64>,
    /// Counted beside the answer, not in it.
    #[serde(default)]
    thoughts_token_count: i64,
}

/// The model is a part of the address, so it is a plain name.
fn is_name(model: &str) -> bool {
    let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_');
    model.bytes().all(plain) && model.bytes().any(|b| b.is_ascii_alphanumeric())
}

impl Gemini {
    pub fn new() -> Result<Self, String> {
        Api::at(HOST).map(Self)
    }

    /// A fake Gemini on this machine, for tests.
    pub fn on_loopback(port: u16) -> Result<Self, String> {
        Api::on_loopback(port).map(Self)
    }

    async fn ask(&self, q: Question<'_>) -> Result<(AiAnswer, AiUse), Failure> {
        if !is_name(q.model) {
            return Err(Failure::QuestionRefused);
        }
        let said = q.request.messages.iter();
        let contents: Vec<_> = said
            .map(|m| {
                let role = match m.speaker {
                    Speaker::Person => "user",
                    Speaker::Assistant => "model",
                };
                json!({ "role": role, "parts": [{ "text": m.text }] })
            })
            .collect();
        let mut body = json!({
            "contents": contents,
            "generationConfig": { "maxOutputTokens": q.answer_max_tokens },
        });
        if !q.request.instructions.is_empty() {
            body["systemInstruction"] = json!({ "parts": [{ "text": q.request.instructions }] });
        }
        let path = format!("/v1beta/models/{}:generateContent", q.model);
        let key = ("x-goog-api-key", q.key.expose().to_string());
        let said: Said = self.0.post(&path, key, &[], &body).await?;
        let u = said.usage_metadata;
        let used = AiUse {
            tokens_in: u.prompt_token_count,
            tokens_out: u
                .candidates_token_count
                .unwrap_or_default()
                .saturating_add(u.thoughts_token_count),
        };
        // Any end but these two is a refusal (safety, a recitation, a blocked word), perhaps after a few words.
        let first = said.candidates.into_iter().next();
        let Some(first) =
            first.filter(|c| matches!(c.finish_reason.as_str(), "STOP" | "MAX_TOKENS"))
        else {
            return Err(Failure::NoText(used));
        };
        let parts = first.content.parts.into_iter();
        let text: String = parts.filter(|p| !p.thought).map(|p| p.text).collect();
        // A text that says not what it used: all that was held counts.
        if !text.is_empty() && u.candidates_token_count.is_none() {
            return Err(Failure::NoAnswer);
        }
        given(text, first.finish_reason == "STOP", used)
    }
}

impl Service for Gemini {
    fn declaration(&self) -> ProviderDecl {
        DECLARATION
    }

    fn model(&self, settings: &ServiceSettings) -> String {
        crate::model(settings)
    }

    fn answer<'a>(&'a self, question: Question<'a>) -> Reply<'a> {
        Box::pin(self.ask(question))
    }
}
