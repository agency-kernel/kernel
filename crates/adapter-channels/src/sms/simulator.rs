//! An SMS provider that calls nothing: for demonstrations and tests. It keeps messages in memory, one line per key,
//! and fails when a test asks for it.
use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use kernel_api::ConfigKey;
use kernel_api::connections::ProviderDecl;

use super::service::{Failure, Line, Reply, Service, Sms};

pub const ID: &str = "sms-simulator";
pub const KEY: ConfigKey = ConfigKey("sms.simulator_key");

pub const DECLARATION: ProviderDecl = ProviderDecl {
    kind: super::KIND,
    id: ID,
    settings: &[],
    secrets: &[KEY.0],
    hosts: &[],
};

/// A message as the phone got it.
#[derive(Clone, PartialEq, Eq)]
pub struct Got {
    pub to: String,
    pub text: String,
}

type Messages = BTreeMap<String, Got>;

#[derive(Default)]
struct State {
    lines: BTreeMap<String, Messages>,
    next: Vec<Failure>,
}

/// Clones share the lines. No `Debug`: it holds numbers and texts.
#[derive(Default, Clone)]
pub struct Simulator(Arc<Mutex<State>>);

fn reference(key: &str) -> String {
    format!("simulated:{key}")
}

impl Simulator {
    /// The one of this process: a dispatcher is made for each round, and the lines outlive it.
    pub fn shared() -> Self {
        static ONE: LazyLock<Simulator> = LazyLock::new(Simulator::default);
        ONE.clone()
    }

    fn with<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        f(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// What was sent with the line of `key`.
    pub fn messages(&self, key: &str) -> Vec<Got> {
        self.with(|s| {
            let sent = s.lines.get(key);
            sent.map(|m| m.values().cloned().collect())
                .unwrap_or_default()
        })
    }

    /// The next call answers `failure`. With `NoAnswer` the message leaves all the same.
    pub fn fail_next(&self, failure: Failure) {
        self.with(|s| s.next.push(failure));
    }
}

impl Service for Simulator {
    fn declaration(&self) -> ProviderDecl {
        DECLARATION
    }

    fn send<'a>(&'a self, line: Line<'a>, sms: &'a Sms<'a>) -> Reply<'a, String> {
        let reply = self.with(|s| {
            let failure = s.next.pop();
            if failure.is_none_or(|f| f == Failure::NoAnswer) {
                let sent = s.lines.entry(line.key.expose().to_string());
                sent.or_default()
                    .entry(sms.key.to_string())
                    .or_insert_with(|| Got {
                        to: sms.to.expose().to_string(),
                        text: sms.text.clone(),
                    });
            }
            failure.map_or_else(|| Ok(reference(sms.key)), Err)
        });
        Box::pin(async { reply })
    }

    fn find<'a>(&'a self, line: Line<'a>, key: &'a str) -> Reply<'a, Option<String>> {
        let reply = self.with(|s| match s.next.pop() {
            Some(f) => Err(f),
            None => {
                let sent = s.lines.get(line.key.expose());
                Ok(sent
                    .is_some_and(|m| m.contains_key(key))
                    .then(|| reference(key)))
            }
        });
        Box::pin(async { reply })
    }
}
