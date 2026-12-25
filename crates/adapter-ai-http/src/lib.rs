//! The AI providers reached over HTTPS (c-ai-port part 2): one request for each question, and what each answer means.
//! The gate of `adapter_ai` decides whether a question may leave. Tested on local fake servers only: written from
//! what is known of each provider's API, never run against one.
//!
//! No request is made twice: the gate held the tokens of one call. A provider is sent the instructions, the messages,
//! the model and the longest answer, and nothing that names the agency or the person who asks.
pub mod anthropic;
pub mod groq;

use std::time::Duration;

use adapter_ai::{Failure, KIND, ServiceSettings};
use kernel_api::assistant::{AiAnswer, AiUse, Speaker};
use kernel_api::connections::{ProviderDecl, SettingDecl, SettingType, SettingValue};
use reqwest::header::HeaderValue;
use reqwest::{StatusCode, Url};
use serde::Serialize;
use serde::de::DeserializeOwned;

pub use anthropic::Anthropic;
pub use groq::Groq;

/// The model the agency chose. It decides the price and what the provider keeps, so none is chosen for it.
pub const MODEL: &str = "model";
/// A long answer takes a while to write, and comes in one piece.
const TIMEOUT: Duration = Duration::from_secs(120);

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

    fn with_base(base: &str) -> Result<Self, String> {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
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
        let answer = answer.map_err(|_| Failure::NoAnswer)?;
        let status = answer.status();
        if !status.is_success() {
            return Err(refusal(status));
        }
        let body = answer.bytes().await.map_err(|_| Failure::NoAnswer)?;
        serde_json::from_slice(&body).map_err(|_| Failure::NoAnswer)
    }
}

/// What a refusal means. Its words are not read: they may repeat the question.
fn refusal(status: StatusCode) -> Failure {
    match status.as_u16() {
        // 402: the account cannot pay, which its owner settles as they would a key.
        401..=403 => Failure::KeyRefused,
        // 498: Groq has no room for this kind of call. 529: Anthropic is overloaded.
        429 | 498 | 529 => Failure::Busy,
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
