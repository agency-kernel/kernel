//! Groq's chat completions (the shape OpenAI made common).
use adapter_ai::{Failure, Question, Reply, Service, ServiceSettings};
use kernel_api::ConfigKey;
use kernel_api::assistant::{AiAnswer, AiUse};
use kernel_api::connections::ProviderDecl;
use serde::Deserialize;
use serde_json::json;

use crate::{Api, given, role};

pub const ID: &str = "groq";
pub const KEY: ConfigKey = ConfigKey("ai.groq_key");
const HOST: &str = "api.groq.com";
/// Some models write their thinking in front of the answer, between these.
const THINKING: (&str, &str) = ("<think>", "</think>");

pub const DECLARATION: ProviderDecl = crate::declaration(ID, &[KEY.0], &[HOST]);

pub struct Groq(Api);

/// What is read of an answer. A field that is not there is a lost answer: what was used must be known.
#[derive(Deserialize)]
struct Said {
    choices: Vec<Choice>,
    usage: Usage,
}

#[derive(Deserialize)]
struct Choice {
    message: Message,
    finish_reason: String,
}

#[derive(Deserialize)]
struct Message {
    /// `null` when there is none.
    #[serde(default)]
    content: Option<String>,
}

#[derive(Deserialize)]
struct Usage {
    prompt_tokens: i64,
    completion_tokens: i64,
}

/// The answer without the thinking in front of it; nothing when it never got past its thinking.
fn spoken(text: &str) -> &str {
    let Some(thought) = text.trim_start().strip_prefix(THINKING.0) else {
        return text;
    };
    let after = thought.split_once(THINKING.1);
    after.map_or("", |(_, answer)| answer.trim_start())
}

impl Groq {
    pub fn new() -> Result<Self, String> {
        Api::at(HOST).map(Self)
    }

    /// A fake Groq on this machine, for tests.
    pub fn on_loopback(port: u16) -> Result<Self, String> {
        Api::on_loopback(port).map(Self)
    }

    async fn ask(&self, q: Question<'_>) -> Result<(AiAnswer, AiUse), Failure> {
        let told = Some(&q.request.instructions).filter(|i| !i.is_empty());
        let told = told.map(|i| json!({ "role": "system", "content": i }));
        let said = q.request.messages.iter();
        let said = said.map(|m| json!({ "role": role(m.speaker), "content": m.text }));
        let messages: Vec<_> = told.into_iter().chain(said).collect();
        let body = json!({
            "model": q.model,
            "max_completion_tokens": q.answer_max_tokens,
            "messages": messages,
        });
        let key = ("authorization", format!("Bearer {}", q.key.expose()));
        let path = "/openai/v1/chat/completions";
        let said: Said = self.0.post(path, key, &[], &body).await?;
        let used = AiUse {
            tokens_in: said.usage.prompt_tokens,
            tokens_out: said.usage.completion_tokens,
        };
        let Some(choice) = said.choices.into_iter().next() else {
            return Err(Failure::NoText(used));
        };
        let text = choice.message.content.unwrap_or_default();
        let complete = choice.finish_reason == "stop";
        given(spoken(&text).to_string(), complete, used)
    }
}

impl Service for Groq {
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
