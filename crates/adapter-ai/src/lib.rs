//! The AI assistant (c-ai-port): [`Gate`] is the only way to a provider. It asks nothing unless the tenant's `ai`
//! connection is proven, its key is set, the feature is switched on and the month's limit has room
//! (`kernel_api::assistant::AiUsage`); then it holds the most the call can use, makes the call, and records what it
//! used. A provider is one [`Service`]. Nothing here logs or keeps a word of a question or an answer.
mod service;
pub mod simulator;

use kernel_api::assistant::{AiAnswer, AiCall, AiRequest, AiUsage, AiUse, Assistant, Speaker};
use kernel_api::connections::{Connection, ConnectionState, Connections, Outcome};
use kernel_api::secrets::{SecretValue, Secrets};
use kernel_api::{ConfigKey, PortError, PortResult, Reason, RequestCtx, Settings, settings};

pub use service::{Failure, Question, Reply, Service, ServiceSettings};

/// The connection kind (`packs/core/connections.yaml`).
pub const KIND: &str = "ai";
const ANSWER_MAX_TOKENS: ConfigKey = ConfigKey("ai.answer_max_tokens");
const REQUEST_MAX_BYTES: ConfigKey = ConfigKey("ai.request_max_bytes");
/// What a message counts besides its text, in bytes: a provider also counts a few tokens for each message, an empty
/// one included. A [`Service`] sends nothing else a provider counts.
const MESSAGE_BYTES: usize = 16;

pub struct Gate<P> {
    ports: P,
    services: Vec<Box<dyn Service>>,
}

fn not_connected() -> PortError {
    PortError::refused("ai.not_connected")
}

impl<P: Connections + Secrets + Settings + AiUsage> Gate<P> {
    pub fn new(ports: P, services: Vec<Box<dyn Service>>) -> Self {
        Self { ports, services }
    }

    /// The proven connection, its provider and key. The connection is read again after the key: a key replaced in
    /// between is not proven, and is not used.
    async fn connected(
        &self,
        ctx: &RequestCtx,
    ) -> PortResult<(Connection, &dyn Service, SecretValue)> {
        let c = self.ports.connection(ctx, KIND).await?;
        let c = c.ok_or_else(not_connected)?;
        if !matches!(c.state, ConnectionState::On | ConnectionState::Failing) {
            return Err(not_connected());
        }
        let service = self
            .services
            .iter()
            .find(|s| s.declaration().id == c.provider)
            .ok_or_else(not_connected)?;
        let [name] = service.declaration().secrets else {
            return Err(PortError::Internal("an AI service reads one key".into()));
        };
        let key = self.ports.secret_for(ctx, name).await?;
        let key = key.ok_or_else(not_connected)?;
        let again = self.ports.connection(ctx, KIND).await?;
        if again.is_none_or(|a| a.version != c.version || a.state == ConnectionState::Off) {
            return Err(not_connected());
        }
        Ok((c, service.as_ref(), key))
    }
}

/// The question's size in bytes, each message and the instructions with [`MESSAGE_BYTES`] more, or its refusal: it
/// ends with something the person wrote and is not over `max`.
fn size(request: &AiRequest, max: i64) -> PortResult<i64> {
    let asked = request
        .messages
        .last()
        .is_some_and(|m| m.speaker == Speaker::Person && !m.text.trim().is_empty());
    if !asked {
        return Err(PortError::invalid("ai.no_question"));
    }
    let texts = request
        .messages
        .iter()
        .map(|m| m.text.len() + MESSAGE_BYTES);
    let bytes = texts.sum::<usize>() + request.instructions.len() + MESSAGE_BYTES;
    match i64::try_from(bytes) {
        Ok(n) if n <= max => Ok(n),
        _ => Err(PortError::Invalid(
            Reason::new("ai.question_too_long").with("max", max),
        )),
    }
}

impl<P: Connections + Secrets + Settings + AiUsage> Assistant for Gate<P> {
    async fn ask(&self, ctx: &RequestCtx, request: &AiRequest) -> PortResult<AiAnswer> {
        let max = settings::int(&self.ports, ctx, REQUEST_MAX_BYTES).await?;
        let bytes = size(request, max)?;
        let answer_max_tokens = settings::int(&self.ports, ctx, ANSWER_MAX_TOKENS).await?;
        let (c, service, key) = self.connected(ctx).await?;
        let model = service.model(&c.settings);
        let call = AiCall {
            feature: request.feature.clone(),
            service: c.provider.clone(),
            model: model.clone(),
            // A token is at least one byte of text, and what surrounds a message is counted with it.
            most_tokens: bytes.saturating_add(answer_max_tokens),
        };
        let id = self.ports.take(ctx, &call).await?;
        let reply = service
            .answer(Question {
                request,
                settings: &c.settings,
                model: &model,
                answer_max_tokens,
                key: &key,
            })
            .await;
        // The person gets the provider's answer or refusal whatever becomes of its record: a call that is not
        // settled keeps all it held, so the limit still holds. The log names the call, never its words.
        let settle = async |used: AiUse| {
            if let Err(e) = self.ports.settle(ctx, id, used).await {
                eprintln!("AI call {id} not settled: {e:?}");
            }
        };
        let report = async |o: Outcome| {
            if let Err(e) = self.ports.report(ctx, KIND, c.version, o).await {
                eprintln!("AI call {id}: the connection's state was not updated: {e:?}");
            }
        };
        let failed = |code| Outcome::Failed(Reason::new(code));
        // Refused before any work: nothing was used. No answer: it may have been, so the hold stays.
        match &reply {
            Ok((_, used)) | Err(Failure::NoText(used)) => {
                settle(*used).await;
                if c.state == ConnectionState::Failing {
                    report(Outcome::Succeeded).await;
                }
            }
            Err(Failure::NoAnswer) => {}
            Err(_) => settle(AiUse::default()).await,
        }
        let failure = match reply {
            Ok((answer, _)) => return Ok(answer),
            Err(f) => f,
        };
        match failure {
            Failure::KeyRefused => report(failed("connection.key_refused")).await,
            Failure::NotReached | Failure::NoAnswer => report(failed("connection.no_answer")).await,
            // The connection works: this question, or this moment, does not.
            Failure::QuestionRefused | Failure::Busy | Failure::NoText(_) => {}
        }
        Err(match failure {
            Failure::QuestionRefused | Failure::NoText(_) => {
                PortError::refused("ai.question_refused")
            }
            _ => PortError::Unavailable(Reason::new("ai.unavailable")),
        })
    }
}
