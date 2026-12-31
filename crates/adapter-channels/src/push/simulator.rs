//! `push-simulator` (ADR 045 decision 3): a push provider that calls nothing, for tests and demonstrations. It keeps
//! what it was sent, one push per key, and answers like a push provider: a token the phone gave up (the app was
//! removed) is refused as [`Failure::DeviceGone`], which the dispatcher settles by deleting that device.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use kernel_api::connections::{Connection, ConnectionTester, Outcome, ProviderDecl, Tested, Trial};
use kernel_api::secrets::OpenedSecrets;

use super::Push;
use super::service::{Failure, Line, Reply, Service};

pub const ID: &str = "push-simulator";

pub const DECLARATION: ProviderDecl = ProviderDecl {
    kind: super::KIND,
    id: ID,
    settings: &[],
    secrets: &[],
    hosts: &[],
    templates: None,
};

/// A push as the phone got it.
#[derive(Clone, PartialEq, Eq)]
pub struct Got {
    pub token: String,
    pub title: String,
    pub text: String,
    pub delivery: String,
}

#[derive(Default)]
struct State {
    sent: BTreeMap<String, Got>,
    gone: BTreeSet<String>,
    next: Vec<Failure>,
}

/// Clones share what was sent. No `Debug`: it holds tokens and texts.
#[derive(Default, Clone)]
pub struct Simulator(Arc<Mutex<State>>);

fn reference(key: &str) -> String {
    format!("{ID}:{key}")
}

impl Simulator {
    /// The one of this process: a dispatcher is made for each round, and what was sent outlives it.
    pub fn shared() -> Self {
        static ONE: LazyLock<Simulator> = LazyLock::new(Simulator::default);
        ONE.clone()
    }

    fn with<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        f(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// The phone gave up `token` (the app was removed): every later push to it is refused as gone.
    pub fn forget(&self, token: &str) {
        self.with(|s| s.gone.insert(token.to_string()));
    }

    /// What was pushed, one per key, in key order.
    pub fn sent(&self) -> Vec<Got> {
        self.with(|s| s.sent.values().cloned().collect())
    }

    /// The next call answers `failure`, in the order queued. With `NoAnswer` the push leaves all the same.
    pub fn fail_next(&self, failure: Failure) {
        self.with(|s| s.next.push(failure));
    }
}

impl Service for Simulator {
    fn declaration(&self) -> ProviderDecl {
        DECLARATION
    }

    fn send<'a>(&'a self, _: Line<'a>, push: &'a Push<'a>) -> Reply<'a, String> {
        let reply = self.with(|s| {
            if s.gone.contains(push.token) {
                return Err(Failure::DeviceGone);
            }
            let failure = (!s.next.is_empty()).then(|| s.next.remove(0));
            if failure.is_none_or(|f| f == Failure::NoAnswer) {
                s.sent.entry(push.key.to_string()).or_insert_with(|| Got {
                    token: push.token.to_string(),
                    title: push.title.clone(),
                    text: push.text.clone(),
                    delivery: push.delivery.clone(),
                });
            }
            failure.map_or_else(|| Ok(reference(push.key)), Err)
        });
        Box::pin(async { reply })
    }

    fn find<'a>(&'a self, _: Line<'a>, key: &'a str) -> Reply<'a, Option<String>> {
        let reply = self.with(|s| match (!s.next.is_empty()).then(|| s.next.remove(0)) {
            Some(f) => Err(f),
            None => Ok(s.sent.contains_key(key).then(|| reference(key))),
        });
        Box::pin(async { reply })
    }
}

impl ConnectionTester for Simulator {
    fn provider(&self) -> &'static str {
        ID
    }

    fn test<'a>(
        &'a self,
        _: &'a Connection,
        _: &'a OpenedSecrets,
        _: Option<&'a Trial>,
    ) -> Tested<'a> {
        Box::pin(async { Outcome::Succeeded })
    }
}
