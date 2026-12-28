//! The AI providers reached over HTTPS (c-ai-port part 2): one request for each question, and what each answer means.
//! The gate of `adapter_ai` decides whether a question may leave. Tested on local fake servers only: written from
//! what is known of each provider's API, never run against one.
//!
//! No request is made twice: the gate held the tokens of one call. A provider is sent the instructions, the messages,
//! the model and the longest answer, and nothing that names the agency or the person who asks.
pub mod anthropic;
mod chat;
pub mod gemini;
pub mod groq;
pub mod openai;

use std::time::Duration;

use adapter_ai::{Failure, KIND, ServiceSettings};
use kernel_api::Json;
use kernel_api::assistant::{AiAnswer, AiUse, Speaker};
use kernel_api::connections::{ProviderDecl, SettingDecl, SettingType, SettingValue};
use reqwest::header::HeaderValue;
use reqwest::{StatusCode, Url};
use serde::Serialize;
use serde::de::DeserializeOwned;

pub use anthropic::Anthropic;
pub use gemini::Gemini;
pub use groq::Groq;
pub use openai::OpenAi;

/// The model the agency chose. It decides the price and what the provider keeps, so none is chosen for it.
pub const MODEL: &str = "model";
/// Until the connection is there: past it, no question left and nobody waits.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// A long answer takes a while to write, and comes in one piece.
const TIMEOUT: Duration = Duration::from_secs(120);

/// The most of an answer that is read, in bytes.
const ANSWER_MAX: usize = 4 * 1024 * 1024;

const NO_SUCH_KEY: &str = "API_KEY_INVALID";
const NO_MONEY: &str = "insufficient_quota";

const SETTINGS: &[SettingDecl] = &[SettingDecl {
    name: MODEL,
    ty: SettingType::Text,
    required: true,
    routes_credential: false,
    // A model the account does not have answers nothing.
    retest: true,
}];

const fn declaration(
    id: &'static str,
    secrets: &'static [&'static str],
    hosts: &'static [&'static str],
) -> ProviderDecl {
    ProviderDecl {
        kind: KIND,
        id,
        settings: SETTINGS,
        secrets,
        hosts,
        templates: None,
    }
}

fn model(settings: &ServiceSettings) -> String {
    match settings.get(MODEL) {
        Some(SettingValue::Text(m)) => m.clone(),
        _ => String::new(),
    }
}

fn role(speaker: Speaker) -> &'static str {
    match speaker {
        Speaker::Person => "user",
        Speaker::Assistant => "assistant",
    }
}

/// One provider's address.
struct Api {
    base: Url,
    http: reqwest::Client,
}

impl Api {
    fn at(host: &str) -> Result<Self, String> {
        Self::with_base(&format!("https://{host}"))
    }

    /// A fake provider on this machine, for tests. Any other address is refused: it would get the agency's key.
    fn on_loopback(port: u16) -> Result<Self, String> {
        Self::with_base(&format!("http://127.0.0.1:{port}"))
    }

    /// A proxy the operator of the server sets in its environment is used: over HTTPS it learns the host, not the key.
    fn with_base(base: &str) -> Result<Self, String> {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(TIMEOUT)
            .build()
            .map_err(|e| format!("AI: HTTP client: {e}"))?;
        let base = Url::parse(base).map_err(|e| format!("AI: address: {e}"))?;
        Ok(Self { base, http })
    }

    /// One request, and its answer once the provider took it. `key` is the header's name and value.
    async fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        key: (&'static str, String),
        more: &[(&'static str, &'static str)],
        body: &impl Serialize,
    ) -> Result<T, Failure> {
        let mut secret = HeaderValue::try_from(key.1).map_err(|_| Failure::KeyRefused)?;
        secret.set_sensitive(true);
        let body = serde_json::to_vec(body).map_err(|_| Failure::QuestionRefused)?;
        let mut url = self.base.clone();
        url.set_path(path);
        let mut request = self
            .http
            .post(url)
            .header(key.0, secret)
            .header("content-type", "application/json");
        for (name, value) in more {
            request = request.header(*name, *value);
        }
        let answer = request.body(body).send().await;
        let answer = answer.map_err(|e| match e.is_connect() {
            true => Failure::NotReached,
            false => Failure::NoAnswer,
        })?;
        let status = answer.status();
        let body = read(answer).await;
        if !status.is_success() {
            return Err(refusal(status, &body.unwrap_or_default()));
        }
        let body = body.ok_or(Failure::NoAnswer)?;
        serde_json::from_slice(&body).map_err(|_| Failure::NoAnswer)
    }
}

/// The whole body, or `None` when it is cut or longer than [`ANSWER_MAX`].
async fn read(mut answer: reqwest::Response) -> Option<Vec<u8>> {
    let mut all = Vec::new();
    while let Some(part) = answer.chunk().await.ok()? {
        if all.len() + part.len() > ANSWER_MAX {
            return None;
        }
        all.extend_from_slice(&part);
    }
    Some(all)
}

/// Only codes are read of a refusal, never its words, which may repeat the question.
fn refusal(status: StatusCode, body: &[u8]) -> Failure {
    let said: Json = serde_json::from_slice(body).unwrap_or_default();
    let error = &said["error"];
    let mut details = error["details"].as_array().into_iter().flatten();
    match status.as_u16() {
        // Gemini answers 400 to a key it does not know.
        400 if details.any(|d| d["reason"] == NO_SUCH_KEY) => Failure::KeyRefused,
        // 402: the account cannot pay, which its owner settles as they would a key.
        401..=403 => Failure::KeyRefused,
        // OpenAI says so in a code of its own.
        429 if error["code"] == NO_MONEY => Failure::KeyRefused,
        // 498: Groq has no room for this kind of call. 529: Anthropic is overloaded.
        425 | 429 | 498 | 529 => Failure::Busy,
        // It waited for the rest of a question that had begun.
        408 => Failure::NoAnswer,
        400..=499 => Failure::QuestionRefused,
        // A server error, or a redirect: nobody knows how far the question got.
        _ => Failure::NoAnswer,
    }
}

/// The answer, when the provider gave any text for what it used.
fn given(text: String, complete: bool, used: AiUse) -> Result<(AiAnswer, AiUse), Failure> {
    if text.trim().is_empty() {
        return Err(Failure::NoText(used));
    }
    Ok((AiAnswer { text, complete }, used))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ADR 037 decision 5: only the declared host, over HTTPS.
    #[test]
    fn each_key_goes_to_its_own_provider() {
        let at = [
            (
                Anthropic::new().unwrap().0,
                anthropic::DECLARATION,
                "api.anthropic.com",
            ),
            (Groq::new().unwrap().0, groq::DECLARATION, "api.groq.com"),
            (
                OpenAi::new().unwrap().0,
                openai::DECLARATION,
                "api.openai.com",
            ),
            (
                Gemini::new().unwrap().0,
                gemini::DECLARATION,
                "generativelanguage.googleapis.com",
            ),
        ];
        for (api, declared, host) in at {
            let want = format!("https://{host}/");
            assert_eq!(api.base.as_str(), want, "A KEY GOES SOMEWHERE ELSE");
            assert_eq!(declared.hosts, [host]);
        }
    }
}
