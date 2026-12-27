//! What a provider implements. It is called by the gate only, after every check.
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;

use kernel_api::assistant::{AiAnswer, AiRequest, AiUse};
use kernel_api::connections::{ProviderDecl, SettingValue};
use kernel_api::secrets::SecretValue;

/// The connection's settings by name.
pub type ServiceSettings = BTreeMap<String, SettingValue>;

/// One checked question. Only the gate makes one, so nothing else can ask a provider:
///
/// ```compile_fail,E0639
/// use adapter_ai::{Question, ServiceSettings};
/// fn ask(request: &kernel_api::assistant::AiRequest, key: &kernel_api::secrets::SecretValue) {
///     let settings = &ServiceSettings::new();
///     let _ = Question { request, settings, model: "m", answer_max_tokens: 1, key };
/// }
/// ```
#[non_exhaustive]
pub struct Question<'a> {
    pub request: &'a AiRequest,
    pub settings: &'a ServiceSettings,
    pub model: &'a str,
    /// The longest answer, in tokens. A provider is always told it.
    pub answer_max_tokens: i64,
    pub key: &'a SecretValue,
}

/// Why no answer came. Never the provider's own words: they may repeat a key or the question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The provider refuses the key.
    KeyRefused,
    /// The provider refuses this question (a model it does not have, a question too long for it).
    QuestionRefused,
    /// The provider has no room now: its own limit, or it is overloaded.
    Busy,
    /// The provider was not reached: no work was done.
    NotReached,
    /// No answer: a timeout, a cut connection, an answer that cannot be read. The provider may have done the work.
    NoAnswer,
    /// It answered without a text for the person, and this is what it used: it declined, or spent the longest answer
    /// on its thinking.
    NoText(AiUse),
}

pub type Reply<'a> = Pin<Box<dyn Future<Output = Result<(AiAnswer, AiUse), Failure>> + Send + 'a>>;

pub trait Service: Send + Sync {
    /// Its declaration (kind `ai`, one secret: its key).
    fn declaration(&self) -> ProviderDecl;
    /// The model the tenant chose, or the provider's own.
    fn model(&self, settings: &ServiceSettings) -> String;
    fn answer<'a>(&'a self, question: Question<'a>) -> Reply<'a>;
}
