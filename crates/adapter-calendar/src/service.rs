//! What a calendar provider implements. It is called by the gate only, after every check.
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;

use kernel_api::connections::{ProviderDecl, SettingValue};
use kernel_api::secrets::SecretValue;
use kernel_api::{ActorId, DateTime, Utc, Uuid};

/// The agency's account at the provider, and whose calendar is meant.
pub struct Account<'a> {
    pub settings: &'a BTreeMap<String, SettingValue>,
    pub key: &'a SecretValue,
    /// To find their own connection by. It never leaves.
    pub person: ActorId,
}

/// What is written, no more than the agency lets out. No `Debug`: it holds personal values.
#[derive(Clone, PartialEq, Eq)]
pub struct Event {
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub summary: String,
    pub place: Option<String>,
    pub link: Option<String>,
    /// Minutes before the start.
    pub reminder: Option<u32>,
}

/// Why a call did not work. Never the provider's own words: they may repeat a key or a title.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The provider refuses the agency's key.
    KeyRefused,
    /// The person took their yes back, or their calendar is gone. They connect again.
    PersonDisconnected,
    /// The provider refuses this entry.
    EntryRefused,
    /// The provider has no room now: its own limit, or it is overloaded.
    Busy,
    /// No answer: the network, a timeout, an answer that cannot be read. The provider may have done the work.
    NoAnswer,
}

pub type Reply<'a> = Pin<Box<dyn Future<Output = Result<(), Failure>> + Send + 'a>>;

pub trait Service: Send + Sync {
    /// Its declaration (kind `calendar`, one secret: its key).
    fn declaration(&self) -> ProviderDecl;
    /// Creates the event under `key`, or replaces the one there.
    fn put<'a>(&'a self, account: Account<'a>, key: Uuid, event: &'a Event) -> Reply<'a>;
    /// Removes it; one the calendar does not have is no failure.
    fn remove<'a>(&'a self, account: Account<'a>, key: Uuid) -> Reply<'a>;
}
