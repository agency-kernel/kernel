//! Anthropic's Messages API.
use adapter_ai::{Failure, Question, Reply, Service, ServiceSettings};
use kernel_api::ConfigKey;
use kernel_api::assistant::{AiAnswer, AiUse};
use kernel_api::connections::ProviderDecl;
use serde::Deserialize;
use serde_json::json;

use crate::{Api, given, role};

pub const ID: &str = "anthropic";
pub const KEY: ConfigKey = ConfigKey("ai.anthropic_key");
const HOST: &str = "api.anthropic.com";
const VERSION: &str = "2026-10-21";
/// How hard the model thinks. Its thinking counts as part of the answer, for the longest answer and the month alike.
const EFFORT: &str = "low";

pub const DECLARATION: ProviderDecl = crate::declaration(ID, &[KEY.0], &[HOST]);

pub struct Anthropic(pub(crate) Api);

/// What is read of an answer. A field that is not there is a lost answer: what was used must be known.
#[derive(Deserialize)]
struct Said {
    content: Vec<Block>,
    stop_reason: String,
    usage: Usage,
}

/// Thinking and other blocks have no `text`.
#[derive(Deserialize)]
struct Block {
    #[serde(default)]
    text: String,
}

#[derive(Deserialize)]
struct Usage {
    input_tokens: i64,
    output_tokens: i64,
    /// Counted beside `input_tokens`, not in it.
    #[serde(default)]
    cache_creation_input_tokens: Option<i64>,
    #[serde(default)]
    cache_read_input_tokens: Option<i64>,
}

impl Anthropic {
    pub fn new() -> Result<Self, String> {
        Api::at(HOST).map(Self)
    }

    /// A fake Anthropic on this machine, for tests.
    pub fn on_loopback(port: u16) -> Result<Self, String> {
        Api::on_loopback(port).map(Self)
    }

    async fn ask(&self, q: Question<'_>) -> Result<(AiAnswer, AiUse), Failure> {
        let said = q.request.messages.iter();
        let messages: Vec<_> = said
            .map(|m| json!({ "role": role(m.speaker), "content": m.text }))
            .collect();
        let mut body = json!({
            "model": q.model,
            "max_tokens": q.answer_max_tokens,
            "messages": messages,
            "output_config": { "effort": EFFORT },
        });
        // An empty one is refused.
        if !q.request.instructions.is_empty() {
            body["system"] = json!(q.request.instructions);
        }
        let key = ("x-api-key", q.key.expose().to_string());
        let version = [("anthropic-version", VERSION)];
        let said: Said = self.0.post("/v1/messages", key, &version, &body).await?;
        let u = said.usage;
        let cached = [u.cache_creation_input_tokens, u.cache_read_input_tokens];
        let used = AiUse {
            tokens_in: cached
                .into_iter()
                .flatten()
                .fold(u.input_tokens, i64::saturating_add),
            tokens_out: u.output_tokens,
        };
        // It declined, perhaps after a few words: those are not an answer.
        if said.stop_reason == "refusal" {
            return Err(Failure::NoText(used));
        }
        let text = said.content.into_iter().map(|b| b.text).collect();
        given(text, said.stop_reason == "end_turn", used)
    }
}

impl Service for Anthropic {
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
