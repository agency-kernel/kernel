//! Capability port for outside lookups (ADR 010, ADR 035 decision 9): suggestions for a text typed in a form.
use std::fmt;
use std::future::Future;
use std::time::Duration;

use crate::PortResult;

/// What is looked up: the closed list of connectors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LookupKind {
    /// Postal addresses by free text.
    Address,
    /// Towns by postcode.
    Town,
}

/// One question. Its text may be personal data: `Debug` never shows it.
#[derive(Clone, PartialEq, Eq)]
pub struct LookupQuery {
    pub kind: LookupKind,
    pub text: String,
    /// Suggestions wanted, at most.
    pub limit: usize,
    /// The whole call, the answer's body included.
    pub timeout: Duration,
    /// Longest answer read.
    pub max_bytes: usize,
}

impl fmt::Debug for LookupQuery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LookupQuery")
            .field("kind", &self.kind)
            .field("limit", &self.limit)
            .finish_non_exhaustive()
    }
}

/// One suggestion: what the person reads, and the parts a form may fill. No id of the outside service: the text is
/// what is saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub label: String,
    pub street: Option<String>,
    pub postcode: Option<String>,
    pub town: Option<String>,
}

/// An adapter. It names no tenant and no person to the service, and its errors never carry the text.
pub trait Lookup: Send + Sync {
    fn suggest(&self, q: &LookupQuery) -> impl Future<Output = PortResult<Vec<Suggestion>>> + Send;
}
