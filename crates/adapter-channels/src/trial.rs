//! The test of a provider that sends to people (ADR 037 decision 3): one message, to a test recipient of the agency, by
//! the same [`Service`] that sends the others. So it proves the key, the sender and the provider's templates at once,
//! and a new provider needs no test of its own.
use std::marker::PhantomData;

use kernel_api::connections::{
    Connection, ConnectionTester, Outcome, ProviderDecl, Tested, Trial, TrialSettings,
};
use kernel_api::secrets::OpenedSecrets;
use kernel_api::{ConfigKey, Reason};

use crate::provider::{Failure, Line, Service};

/// The people and addresses a connection in testing may send to.
pub(crate) const RECIPIENTS: ConfigKey = ConfigKey("messaging.test_recipients");

/// A message a test can send.
pub trait Tried: Sized + Send + Sync + 'static {
    /// The settings it is made from.
    const READS: &'static [ConfigKey];
    /// The message, to the first test recipient this channel reaches.
    fn tried(trial: &Trial, line: &Line<'_>) -> Result<Self, NotTried>;
}

/// Why there is no message to send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotTried {
    /// None of the test recipients is one of this channel.
    NoRecipient,
    /// The connection names no sender.
    NoSender,
}

/// The texts of a list setting.
pub(crate) fn list(s: &TrialSettings, key: ConfigKey) -> impl Iterator<Item = &str> {
    let all = s.get(key.0).and_then(|v| v.as_array());
    all.into_iter().flatten().filter_map(|v| v.as_str())
}

/// The test of the provider `S`, which sends messages `M`.
pub struct TestSend<M, S>(S, PhantomData<fn() -> M>);

impl<M, S> TestSend<M, S> {
    pub fn new(service: S) -> Self {
        Self(service, PhantomData)
    }
}

/// What the agency is told. Never the provider's own words.
fn code(f: Failure) -> &'static str {
    match f {
        Failure::KeyRefused => "connection.key_refused",
        Failure::SenderRefused => "connection.sender_refused",
        Failure::NoTemplate => "connection.no_template",
        Failure::AddressRefused | Failure::MessageRefused => "connection.test_refused",
        Failure::Busy | Failure::NotReached | Failure::NoAnswer | Failure::CannotTell => {
            "connection.no_answer"
        }
    }
}

impl<M: Tried, S: Service<M>> TestSend<M, S> {
    async fn sent(
        &self,
        c: &Connection,
        secrets: &OpenedSecrets,
        trial: &Trial,
    ) -> Result<(), &'static str> {
        let ProviderDecl { secrets: names, .. } = self.0.declaration();
        let key = names.first().and_then(|n| secrets.get(n));
        let line = Line {
            settings: &c.settings,
            key: key.ok_or("connection.key_refused")?,
        };
        let message = M::tried(trial, &line).map_err(|why| match why {
            NotTried::NoRecipient => "connection.no_test_recipient",
            NotTried::NoSender => "connection.sender_refused",
        })?;
        self.0.send(line, &message).await.map(drop).map_err(code)
    }
}

impl<M: Tried, S: Service<M>> ConnectionTester for TestSend<M, S> {
    fn provider(&self) -> &'static str {
        self.0.declaration().id
    }

    fn sends(&self) -> Option<&'static [ConfigKey]> {
        Some(M::READS)
    }

    fn test<'a>(
        &'a self,
        c: &'a Connection,
        secrets: &'a OpenedSecrets,
        trial: Option<&'a Trial>,
    ) -> Tested<'a> {
        Box::pin(async move {
            let done = match trial {
                Some(t) => self.sent(c, secrets, t).await,
                None => Err("connection.no_test_recipient"),
            };
            match done {
                Ok(()) => Outcome::Succeeded,
                Err(code) => Outcome::Failed(Reason::new(code)),
            }
        })
    }
}

#[cfg(test)]
mod tests;
