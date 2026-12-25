//! What a CRM implements. It is called by the gate only, after every check.
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;

use kernel_api::Uuid;
use kernel_api::connections::{ProviderDecl, SettingValue};
use kernel_api::secrets::SecretValue;

/// The agency's account in the CRM.
pub struct Account<'a> {
    pub settings: &'a BTreeMap<String, SettingValue>,
    pub key: &'a SecretValue,
}

/// Why a call did not work. Never the CRM's own words: they may repeat a key or a person's values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The CRM refuses the key.
    KeyRefused,
    /// The CRM refuses this person (a field it does not have, a value it does not take).
    PersonRefused,
    /// The CRM has no room now: its own limit, or it is overloaded.
    Busy,
    /// No answer: the network, a timeout, an answer that cannot be read. The CRM may have done the work.
    NoAnswer,
}

pub type Reply<'a> = Pin<Box<dyn Future<Output = Result<(), Failure>> + Send + 'a>>;

pub trait Service: Send + Sync {
    /// Its declaration (kind `crm`, one secret: its key).
    fn declaration(&self) -> ProviderDecl;
    /// Creates the person or updates it: a field with a value is set, one without is emptied, any other of the
    /// CRM's own is left alone.
    fn put<'a>(
        &'a self,
        account: Account<'a>,
        person: Uuid,
        fields: &'a BTreeMap<String, Option<String>>,
    ) -> Reply<'a>;
    /// Removes the person; one it does not have is no failure.
    fn remove<'a>(&'a self, account: Account<'a>, person: Uuid) -> Reply<'a>;
}
