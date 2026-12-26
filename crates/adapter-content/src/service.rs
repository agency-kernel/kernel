//! What a learning platform implements. It is called by the gate only, after every check.
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;

use kernel_api::connections::{ProviderDecl, SettingValue};
use kernel_api::secrets::SecretValue;
use kernel_api::{DateTime, TenantId, Utc};

/// The agency's account on the platform.
pub struct Account<'a> {
    pub tenant: TenantId,
    pub settings: &'a BTreeMap<String, SettingValue>,
    pub key: &'a SecretValue,
}

/// Why there is no link. Never the platform's own words: they may repeat a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The platform refuses the key.
    KeyRefused,
    /// The platform does not have this page.
    PageRefused,
    /// The platform has no room now: its own limit, or it is overloaded.
    Busy,
    /// No answer: the network, a timeout, an answer that cannot be read.
    NoAnswer,
}

pub type Reply<'a> = Pin<Box<dyn Future<Output = Result<String, Failure>> + Send + 'a>>;

pub trait Service: Send + Sync {
    /// Its declaration (kind `content`, one secret: its key).
    fn declaration(&self) -> ProviderDecl;
    /// The address that opens `page` until `until`, and no later.
    fn link<'a>(&'a self, account: Account<'a>, page: &'a str, until: DateTime<Utc>) -> Reply<'a>;
}
