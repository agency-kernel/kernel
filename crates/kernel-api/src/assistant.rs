//! The AI assistant port (c-ai-port, ADR 010): a feature asks one question and gets text for a person to read. No
//! tools and no actions: an answer never changes anything. The provider is the tenant's connection of kind `ai`
//! (ADR 037). Every provider sits behind one gate (`adapter-ai`), which asks [`AiUsage`] before each call: the
//! feature is switched on for the tenant and the month's limit has room.
use std::future::Future;

use crate::{PortResult, RequestCtx, Uuid};

/// Who wrote a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Speaker {
    Person,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiMessage {
    pub speaker: Speaker,
    pub text: String,
}

/// One question of a declared feature (`packs/core/ai-features.yaml`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiRequest {
    pub feature: String,
    /// What the assistant is told to be: written by the platform, never by the person.
    pub instructions: String,
    /// The conversation, oldest first; the last message is the person's.
    pub messages: Vec<AiMessage>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiAnswer {
    pub text: String,
    /// False: the answer was cut at the longest answer allowed.
    pub complete: bool,
}

pub trait Assistant: Send + Sync {
    /// Refused when the feature is off, nothing is connected or the month's limit is reached: nothing is sent then.
    fn ask(
        &self,
        ctx: &RequestCtx,
        request: &AiRequest,
    ) -> impl Future<Output = PortResult<AiAnswer>> + Send;
}

impl<T: Assistant> Assistant for std::sync::Arc<T> {
    fn ask(
        &self,
        ctx: &RequestCtx,
        request: &AiRequest,
    ) -> impl Future<Output = PortResult<AiAnswer>> + Send {
        (**self).ask(ctx, request)
    }
}

/// A call about to be made. It holds no word of the question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiCall {
    pub feature: String,
    /// The provider's id and the model it is asked for.
    pub service: String,
    pub model: String,
    /// The most tokens the call can use: held against the month's limit until it is settled.
    pub most_tokens: i64,
}

/// The tokens a call used, as the provider counted them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AiUse {
    pub tokens_in: i64,
    pub tokens_out: i64,
}

/// The record of AI calls and the monthly limit, for the adapter that makes them. Not a module capability.
pub trait AiUsage: Send + Sync {
    /// Checks the call and holds its tokens, in one transaction: refused when the feature is off or carries
    /// personal data without consent, or when the month has no room. Calls at the same time cannot pass the
    /// limit together. The call's id is what [`AiUsage::settle`] takes.
    fn take(
        &self,
        ctx: &RequestCtx,
        call: &AiCall,
    ) -> impl Future<Output = PortResult<Uuid>> + Send;

    /// What the call really used, once, by the person who made it. A call never settled keeps all it held.
    fn settle(
        &self,
        ctx: &RequestCtx,
        call: Uuid,
        used: AiUse,
    ) -> impl Future<Output = PortResult<()>> + Send;
}

impl<T: AiUsage> AiUsage for std::sync::Arc<T> {
    fn take(
        &self,
        ctx: &RequestCtx,
        call: &AiCall,
    ) -> impl Future<Output = PortResult<Uuid>> + Send {
        (**self).take(ctx, call)
    }
    fn settle(
        &self,
        ctx: &RequestCtx,
        call: Uuid,
        used: AiUse,
    ) -> impl Future<Output = PortResult<()>> + Send {
        (**self).settle(ctx, call, used)
    }
}
