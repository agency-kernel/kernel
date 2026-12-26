//! What an SMS provider implements. It is called by the gate only, after every check.
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;

use kernel_api::connections::{ProviderDecl, SettingValue};
use kernel_api::secrets::SecretValue;

use super::Mobile;

/// The agency's line with the provider.
pub struct Line<'a> {
    pub settings: &'a BTreeMap<String, SettingValue>,
    pub key: &'a SecretValue,
}

/// One message. No `Debug`: the text may say something about a person.
pub struct Sms<'a> {
    /// The same for every try of one message.
    pub key: &'a str,
    pub to: Mobile,
    pub text: String,
}

/// Why a call did not work. Never the provider's own words: they may repeat a key, a number or the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The provider refuses the key.
    KeyRefused,
    /// The provider will never send to this number (unknown, blocked, unsubscribed).
    NumberRefused,
    /// The provider refuses the message itself, whoever it is for.
    MessageRefused,
    /// The provider refuses who the message is from: no message of the agency leaves until its sender is corrected.
    SenderRefused,
    /// The provider has no room now: its own limit, or it is overloaded. Nothing left.
    Busy,
    /// The provider was not reached: nothing left.
    NotReached,
    /// The request was sent and no answer can be read: the message may have left.
    NoAnswer,
    /// The provider answers, and has no way to say whether it got a message (`find` only).
    CannotTell,
}

pub type Reply<'a, T> = Pin<Box<dyn Future<Output = Result<T, Failure>> + Send + 'a>>;

pub trait Service: Send + Sync {
    /// Its declaration (kind `sms`, one secret: its key).
    fn declaration(&self) -> ProviderDecl;
    /// Sends the message; the answer is the provider's reference. A provider that takes a key for repeated requests
    /// gets `sms.key`: a send that a crash cut short comes again.
    fn send<'a>(&'a self, line: Line<'a>, sms: &'a Sms<'a>) -> Reply<'a, String>;
    /// The reference of the message with this key; `None` only when the provider certainly never got it.
    fn find<'a>(&'a self, line: Line<'a>, key: &'a str) -> Reply<'a, Option<String>>;
}
