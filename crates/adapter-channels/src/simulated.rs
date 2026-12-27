//! A provider that calls nothing, for any channel: for demonstrations and tests. It keeps messages in memory, one line
//! per key, and fails when a test asks for it.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use kernel_api::connections::ProviderDecl;

use crate::provider::{Failure, Line, Reply, Service};

/// A channel's message, as its simulator keeps it.
pub trait Simulated: Send + Sync + 'static {
    const DECLARATION: ProviderDecl;
    /// The message as its reader got it.
    type Got: Clone + Send;
    fn key(&self) -> &str;
    fn got(&self) -> Self::Got;
}

struct State<G> {
    lines: BTreeMap<String, BTreeMap<String, G>>,
    next: Vec<Failure>,
}

/// Clones share the lines. No `Debug`: it holds addresses and texts.
pub struct Simulator<M: Simulated>(Arc<Mutex<State<M::Got>>>);

impl<M: Simulated> Clone for Simulator<M> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<M: Simulated> Default for Simulator<M> {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(State {
            lines: BTreeMap::new(),
            next: vec![],
        })))
    }
}

fn reference(key: &str) -> String {
    format!("simulated:{key}")
}

impl<M: Simulated> Simulator<M> {
    fn with<T>(&self, f: impl FnOnce(&mut State<M::Got>) -> T) -> T {
        f(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// What was sent with the line of `key`.
    pub fn messages(&self, key: &str) -> Vec<M::Got> {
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

impl<M: Simulated> Service<M> for Simulator<M> {
    fn declaration(&self) -> ProviderDecl {
        M::DECLARATION
    }

    fn send<'a>(&'a self, line: Line<'a>, message: &'a M) -> Reply<'a, String> {
        let reply = self.with(|s| {
            let failure = s.next.pop();
            if failure.is_none_or(|f| f == Failure::NoAnswer) {
                let sent = s.lines.entry(line.key.expose().to_string());
                sent.or_default()
                    .entry(message.key().to_string())
                    .or_insert_with(|| message.got());
            }
            failure.map_or_else(|| Ok(reference(message.key())), Err)
        });
        Box::pin(async { reply })
    }

    fn find<'a>(&'a self, line: Line<'a>, key: &'a str) -> Reply<'a, Option<String>> {
        let reply = self.with(|s| match s.next.pop() {
            Some(f) => Err(f),
            None => match s.lines.iter().find(|(_, m)| m.contains_key(key)) {
                None => Ok(None),
                Some((of, _)) if of.as_str() == line.key.expose() => Ok(Some(reference(key))),
                // Sent with another key: this one's account never saw it, which says nothing.
                Some(_) => Err(Failure::CannotTell),
            },
        });
        Box::pin(async { reply })
    }
}
