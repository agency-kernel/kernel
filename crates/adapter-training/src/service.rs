//! What a training platform implements. It is called by the gate only, after every check.
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::pin::Pin;

use kernel_api::Uuid;
use kernel_api::connections::{ProviderDecl, SettingValue};
use kernel_api::secrets::SecretValue;
use kernel_api::training::Trainee;

/// The agency's account on the platform.
pub struct Account<'a> {
    pub settings: &'a BTreeMap<String, SettingValue>,
    pub key: &'a SecretValue,
}

/// Why a call did not work. Never the platform's own words: they may repeat a key or a person's values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The platform refuses the key.
    KeyRefused,
    /// The platform refuses this person, or has no such group.
    PersonRefused,
    /// The platform has no room now: its own limit, or it is overloaded.
    Busy,
    /// No answer: the network, a timeout, an answer that cannot be read. The platform may have done the work.
    NoAnswer,
}

pub type Reply<'a> = Pin<Box<dyn Future<Output = Result<(), Failure>> + Send + 'a>>;

/// The groups a person belongs in, by the platform's names.
pub struct Groups<'a> {
    pub joins: &'a BTreeSet<String>,
    /// The agency's other groups: the person is taken out of them. Any other group of the platform is left alone.
    pub leaves: &'a BTreeSet<String>,
}

pub trait Service: Send + Sync {
    /// Its declaration (kind `training`, one secret: its key).
    fn declaration(&self) -> ProviderDecl;
    /// Creates the person or updates it.
    fn enrol<'a>(
        &'a self,
        account: Account<'a>,
        person: &'a Trainee,
        groups: Groups<'a>,
    ) -> Reply<'a>;
    /// Removes the person; one it does not have is no failure.
    fn withdraw<'a>(&'a self, account: Account<'a>, person: Uuid) -> Reply<'a>;
}
