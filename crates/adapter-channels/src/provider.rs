//! The way from a channel to a tenant's outside provider, the same for every channel (c-sms-twilio, c-email-smtp).
//! A provider is one [`Service`]; a channel's gate calls it through its [`Link`] only, which reads the tenant's
//! connection and key and turns each answer into what the dispatcher does next. Nothing here logs an address or a text.
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;

use kernel_api::connections::{
    Connection, ConnectionState, Connections, Outcome, ProviderDecl, SettingValue,
};
use kernel_api::messaging::{LookupFuture, RESULT_UNKNOWN, Receipt};
use kernel_api::secrets::{SecretValue, Secrets};
use kernel_api::{PortError, PortResult, Reason, RequestCtx};

/// The agency's line with the provider.
pub struct Line<'a> {
    pub settings: &'a BTreeMap<String, SettingValue>,
    pub key: &'a SecretValue,
}

impl Line<'_> {
    /// A text setting, or nothing.
    pub fn text(&self, name: &str) -> &str {
        match self.settings.get(name) {
            Some(SettingValue::Text(v)) => v.trim(),
            _ => "",
        }
    }
}

/// Why a call did not work. Never the provider's own words: they may repeat a key, an address or the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The provider refuses the key.
    KeyRefused,
    /// The provider will never send to this address or number (unknown, blocked, unsubscribed).
    AddressRefused,
    /// The provider refuses the message itself, whoever it is for.
    MessageRefused,
    /// The provider writes messages from its own templates, and the agency named none for this one.
    NoTemplate,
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

/// What a provider implements for the messages `M` of one channel. It is called by the gate only, after every check.
pub trait Service<M>: Send + Sync {
    /// Its declaration (the channel's kind, one secret: its key).
    fn declaration(&self) -> ProviderDecl;
    /// Sends the message; the answer is the provider's reference. A provider that takes a key for repeated requests
    /// gets the message's: a message `find` says never arrived comes again with it.
    fn send<'a>(&'a self, line: Line<'a>, message: &'a M) -> Reply<'a, String>;
    /// The reference of the message with this key; `None` only when the provider certainly never got it. The key asked
    /// with may be of another account than the one that sent (the agency changed it since), and that account truly
    /// never saw the message: where the key decides whose messages are seen, the answer is [`Failure::CannotTell`].
    fn find<'a>(&'a self, line: Line<'a>, key: &'a str) -> Reply<'a, Option<String>>;
}

/// The channel's own reason codes.
pub(crate) struct Codes {
    pub not_connected: &'static str,
    pub changed: &'static str,
    pub refused: &'static str,
    pub message_refused: &'static str,
    pub no_template: &'static str,
    pub sender_refused: &'static str,
    pub unavailable: &'static str,
}

pub(crate) struct Link<P, M> {
    pub ports: P,
    pub kind: &'static str,
    pub codes: Codes,
    pub services: Vec<Box<dyn Service<M>>>,
}

fn later(code: &'static str) -> PortError {
    PortError::Unavailable(Reason::new(code))
}

impl<P: Connections + Secrets, M: Send + Sync> Link<P, M> {
    /// The connection, its provider and key. A connection in testing is used too: who may get a message then is the
    /// dispatcher's rule. It is read again after the key, so a new key never goes to the provider it replaced; the
    /// message is then tried again later.
    async fn connected(
        &self,
        ctx: &RequestCtx,
    ) -> PortResult<(Connection, &dyn Service<M>, SecretValue)> {
        let not_connected = || PortError::refused(self.codes.not_connected);
        let c = self.ports.connection(ctx, self.kind).await?;
        let c = c.ok_or_else(not_connected)?;
        if c.state == ConnectionState::Off {
            return Err(not_connected());
        }
        let service = self
            .services
            .iter()
            .find(|s| s.declaration().id == c.provider)
            .ok_or_else(not_connected)?;
        let [name] = service.declaration().secrets else {
            return Err(PortError::Internal("a service reads one key".into()));
        };
        let key = self.ports.secret_for(ctx, name).await?;
        let key = key.ok_or_else(not_connected)?;
        let again = self.ports.connection(ctx, self.kind).await?;
        if again.is_none_or(|a| a.version != c.version || a.state == ConnectionState::Off) {
            return Err(later(self.codes.changed));
        }
        Ok((c, service.as_ref(), key))
    }

    /// The answer for the dispatcher, and what it says of the connection.
    async fn settled<T>(
        &self,
        ctx: &RequestCtx,
        c: &Connection,
        reply: Result<T, Failure>,
    ) -> PortResult<T> {
        let failed = |code| Some(Outcome::Failed(Reason::new(code)));
        let outcome = match &reply {
            Ok(_) if c.state == ConnectionState::Failing => Some(Outcome::Succeeded),
            Err(Failure::KeyRefused) => failed("connection.key_refused"),
            Err(Failure::NotReached | Failure::NoAnswer) => failed("connection.no_answer"),
            Err(Failure::SenderRefused) => failed("connection.sender_refused"),
            // The connection works: this message, or this moment, does not.
            Ok(_)
            | Err(
                Failure::AddressRefused
                | Failure::MessageRefused
                | Failure::NoTemplate
                | Failure::Busy
                | Failure::CannotTell,
            ) => None,
        };
        if let Some(o) = outcome
            && let Err(e) = self.ports.report(ctx, self.kind, c.version, o).await
        {
            eprintln!(
                "{}: the connection's state was not updated: {e:?}",
                self.kind
            );
        }
        reply.map_err(|f| match f {
            Failure::AddressRefused => PortError::refused(self.codes.refused),
            Failure::MessageRefused => PortError::refused(self.codes.message_refused),
            Failure::NoTemplate => PortError::refused(self.codes.no_template),
            // It may have left: asked again, never sent again.
            Failure::NoAnswer | Failure::CannotTell => later(RESULT_UNKNOWN),
            Failure::SenderRefused => later(self.codes.sender_refused),
            Failure::KeyRefused | Failure::Busy | Failure::NotReached => {
                later(self.codes.unavailable)
            }
        })
    }

    /// Sends what `message` makes of the agency's line.
    pub async fn send(
        &self,
        ctx: &RequestCtx,
        message: impl FnOnce(&Line<'_>) -> Result<M, Failure>,
    ) -> PortResult<Receipt> {
        let (c, service, key) = self.connected(ctx).await?;
        let line = Line {
            settings: &c.settings,
            key: &key,
        };
        let reply = match message(&line) {
            Ok(m) => service.send(line, &m).await,
            Err(f) => Err(f),
        };
        let provider_ref = self.settled(ctx, &c, reply).await?;
        Ok(Receipt { provider_ref })
    }

    /// Whatever goes wrong here, it is still not known whether the message left.
    pub fn lookup<'a>(&'a self, ctx: &'a RequestCtx, key: &'a str) -> LookupFuture<'a>
    where
        P: Sync,
    {
        Box::pin(async move {
            let unknown = |_| later(RESULT_UNKNOWN);
            let (c, service, secret) = self.connected(ctx).await.map_err(unknown)?;
            let line = Line {
                settings: &c.settings,
                key: &secret,
            };
            let reply = service.find(line, key).await;
            let found = self.settled(ctx, &c, reply).await.map_err(unknown)?;
            Ok(found.map(|provider_ref| Receipt { provider_ref }))
        })
    }
}
