//! A tenant's provider connections as adapters see them (ADR 037): which provider the tenant chose for a kind, its
//! settings, its state and version, and the adapter's report of what it saw. kernel-api names no kind: kinds are
//! declared in the core pack (`packs/core/connections.yaml`). Providers are declared by their adapter
//! ([`ProviderDecl`]); the kernel checks every write against the declaration. Only adapters use this port.
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;

use crate::secrets::OpenedSecrets;
use crate::{ConfigKey, Json, PortResult, Reason, RequestCtx};

pub mod host;

/// Where a connection stands (ADR 037 decision 1). Only `On` and `Failing` send to anyone; `Testing` sends only to
/// the tenant's test recipients; `Off` sends nothing and accepts no inbound message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ConnectionState {
    Off,
    Testing,
    On,
    Failing,
}

impl ConnectionState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Testing => "testing",
            Self::On => "on",
            Self::Failing => "failing",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "off" => Self::Off,
            "testing" => Self::Testing,
            "on" => Self::On,
            "failing" => Self::Failing,
            _ => return None,
        })
    }
}

/// The type of one provider setting. `Host` is a host name or address that is tenant input (an SMTP server):
/// private, loopback, link-local and internal addresses are refused at write (ADR 037 decision 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingType {
    Text,
    Int,
    Bool,
    Host,
    /// What the admin must have read and said yes to before the provider is used (ADR 037 decision 3): only `true` is
    /// taken. Without it the connection is refused unless it stays `off`, and a stored one reads as `off`. Its words
    /// are the label `connection.confirm.<name>`, in every language of the pack.
    Confirmed,
}

/// A setting's value: never a secret (a secret key is refused in settings).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingValue {
    Text(String),
    Int(i64),
    Bool(bool),
}

/// One setting a provider reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingDecl {
    pub name: &'static str,
    pub ty: SettingType,
    pub required: bool,
    /// It decides where a credential goes or how it travels (a host, a port, an endpoint, a TLS or authentication
    /// mode): changing it deletes the provider's secrets (ADR 037 decision 3).
    pub routes_credential: bool,
    /// Changing it needs a new test (a sender address).
    pub retest: bool,
}

/// A provider, as its adapter declares it: one kind, its settings, the secret keys it reads (registry keys
/// `secret: true`) and the hosts it calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProviderDecl {
    pub kind: &'static str,
    pub id: &'static str,
    pub settings: &'static [SettingDecl],
    pub secrets: &'static [&'static str],
    pub hosts: &'static [&'static str],
    /// It writes messages from templates of its own, and where an agency names them: without one for a message, that
    /// message is refused.
    pub templates: Option<TemplateNames>,
}

/// The setting (a list of `message=template` pairs) in which an agency names a provider's templates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TemplateNames {
    pub key: &'static str,
    /// The provider's templates are numbered: any other name is one it cannot use.
    pub numbered: bool,
}

impl TemplateNames {
    /// Can the provider use a template named `name`?
    pub fn usable(&self, name: &str) -> bool {
        !name.is_empty() && (!self.numbered || template_number(name).is_some())
    }
}

/// The number a template is named by: digits only, no sign.
pub fn template_number(name: &str) -> Option<u64> {
    let digits = name.bytes().all(|b| b.is_ascii_digit());
    digits.then(|| name.parse().ok()).flatten()
}

/// A tenant's connection for one kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection {
    pub kind: String,
    pub provider: String,
    pub state: ConnectionState,
    /// Bumped by every change a test must prove (provider, a `retest` or `routes_credential` setting, a secret
    /// set or replaced, back from `off`): a report names the version it is about.
    pub version: i64,
    pub settings: BTreeMap<String, SettingValue>,
}

/// What an adapter saw when it used a connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Succeeded,
    /// A declared reason code, never provider text (it may echo a credential).
    Failed(Reason),
}

/// What a test saw.
pub type Tested<'a> = Pin<Box<dyn Future<Output = Outcome> + Send + 'a>>;

/// The test of one provider (ADR 037 decision 3), given by its adapter. The kernel calls it for a tenant-wide admin,
/// outside any transaction, with the connection and its secrets read together.
pub trait ConnectionTester: Send + Sync {
    /// The provider's id ([`ProviderDecl`]).
    fn provider(&self) -> &'static str;

    /// The settings its test message is made from, for a provider whose test sends one. `None`: it asks about the account
    /// and sends nothing.
    fn sends(&self) -> Option<&'static [ConfigKey]> {
        None
    }

    /// Asks the provider whether it accepts this account, with `trial` when it [`sends`](Self::sends). No person's data
    /// leaves, and it ends in bounded time: an admin waits for it.
    fn test<'a>(
        &'a self,
        connection: &'a Connection,
        secrets: &'a OpenedSecrets,
        trial: Option<&'a Trial>,
    ) -> Tested<'a>;
}

/// Settings a test reads, by key.
pub type TrialSettings = BTreeMap<&'static str, Json>;

/// The message a test sends, to the agency's own test recipients only (`messaging.test_recipients`).
#[derive(Debug, Clone, PartialEq)]
pub struct Trial {
    /// New for each test.
    pub key: String,
    /// In the agency's language.
    pub subject: String,
    pub text: String,
    /// What [`ConnectionTester::sends`] named.
    pub settings: TrialSettings,
}

/// The tenant's connections, read by adapters; the tenant is always `ctx`'s.
pub trait Connections: Send + Sync {
    /// The connection for `kind`; `None`: no provider is set ("not connected", nothing fails).
    fn connection(
        &self,
        ctx: &RequestCtx,
        kind: &str,
    ) -> impl Future<Output = PortResult<Option<Connection>>> + Send;

    /// Every connection of the tenant, `off` included.
    fn connections(
        &self,
        ctx: &RequestCtx,
    ) -> impl Future<Output = PortResult<Vec<Connection>>> + Send;

    /// What the adapter saw on `version` of the connection for `kind`. A report on an older version changes
    /// nothing, so a slow failure cannot mark a newer connection failing.
    fn report(
        &self,
        ctx: &RequestCtx,
        kind: &str,
        version: i64,
        outcome: Outcome,
    ) -> impl Future<Output = PortResult<()>> + Send;
}

impl<T: Connections> Connections for std::sync::Arc<T> {
    fn connection(
        &self,
        ctx: &RequestCtx,
        kind: &str,
    ) -> impl Future<Output = PortResult<Option<Connection>>> + Send {
        (**self).connection(ctx, kind)
    }
    fn connections(
        &self,
        ctx: &RequestCtx,
    ) -> impl Future<Output = PortResult<Vec<Connection>>> + Send {
        (**self).connections(ctx)
    }
    fn report(
        &self,
        ctx: &RequestCtx,
        kind: &str,
        version: i64,
        outcome: Outcome,
    ) -> impl Future<Output = PortResult<()>> + Send {
        (**self).report(ctx, kind, version, outcome)
    }
}
