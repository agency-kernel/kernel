//! Learning content of an outside platform (ADR 043): a short-lived link that opens the page of a person's class. The
//! platform learns the page alone, never who opens it.
use std::future::Future;

use crate::{DateTime, PortResult, RequestCtx, Utc};

/// Who asks, and for which class.
#[derive(Debug, Clone, Copy)]
pub struct Reader<'a> {
    /// The roles the signed-in person holds themself.
    pub roles: &'a [String],
    /// The code of the class; `None`: the person has none, or the reader may not see it.
    pub class: Option<&'a str>,
}

/// Whoever holds it opens the page until it expires.
#[derive(Clone, PartialEq, Eq)]
pub struct ContentLink {
    pub url: String,
    pub expires_at: DateTime<Utc>,
}

/// The address opens the page, so it reaches no log.
impl std::fmt::Debug for ContentLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ContentLink(until {})", self.expires_at)
    }
}

pub trait LearningContent: Send + Sync {
    /// A new link for `reader`, valid from `now` for the time the agency chose.
    fn link(
        &self,
        ctx: &RequestCtx,
        reader: Reader<'_>,
        now: DateTime<Utc>,
    ) -> impl Future<Output = PortResult<ContentLink>> + Send;

    /// Whether `reader` would get a link now, or why not. The platform is not called, so a page asks it to know if it
    /// shows the button.
    fn offered(
        &self,
        ctx: &RequestCtx,
        reader: Reader<'_>,
    ) -> impl Future<Output = PortResult<()>> + Send;
}
