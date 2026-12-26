//! What a push provider implements. It is called by the gate only, after every check.
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;

use kernel_api::connections::{ProviderDecl, SettingValue};
use kernel_api::secrets::SecretValue;

/// The agency's line with the provider. `key` is `None` for a provider that declares no secret (the simulator).
pub struct Line<'a> {
    pub settings: &'a BTreeMap<String, SettingValue>,
    pub key: Option<&'a SecretValue>,
}

/// One push (ADR 045 decision 5): the template's title and text, and the delivery id. No record data. No `Debug`: it
/// holds the device's token and a text.
pub struct Push<'a> {
    /// The same for every try of one message.
    pub key: &'a str,
    pub token: &'a str,
    pub title: String,
    pub text: String,
    /// The outbox row, so the app can say it was opened.
    pub delivery: String,
}

/// Why a call did not work. Never the provider's own words: they may repeat a key, a token or the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The provider refuses the key.
    KeyRefused,
    /// The provider no longer knows the token: that device is gone (the app was removed).
    DeviceGone,
    /// The provider will not take this push (too long, malformed for it). Trying again would not help.
    Refused,
    /// The provider has no room now: its own limit, or it is overloaded. Nothing left.
    Busy,
    /// The provider was not reached: nothing left.
    NotReached,
    /// The request was sent and no answer can be read: the push may have left.
    NoAnswer,
}

pub type Reply<'a, T> = Pin<Box<dyn Future<Output = Result<T, Failure>> + Send + 'a>>;

pub trait Service: Send + Sync {
    /// Its declaration (kind `push`; no secret, or one).
    fn declaration(&self) -> ProviderDecl;
    /// Sends the push once, however often its key comes; the answer is the provider's reference.
    fn send<'a>(&'a self, line: Line<'a>, push: &'a Push<'a>) -> Reply<'a, String>;
    /// The reference of the push with this key; `None` only when the provider certainly never got it.
    fn find<'a>(&'a self, line: Line<'a>, key: &'a str) -> Reply<'a, Option<String>>;
}
