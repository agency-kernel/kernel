//! Sessions in a person's own calendar (ADR 049), one way: nothing comes back. The kernel says which and with what; the
//! adapter keeps what the agency lets out and calls the calendar.
use std::future::Future;

use chrono::{DateTime, Utc};

use crate::{ActorId, PortResult, RequestCtx, Uuid};

/// One session, as it could be written.
#[derive(Clone, PartialEq, Eq)]
pub struct CalendarEntry {
    /// Its id in the calendar: made for it alone, so it links to nothing, and kept for as long as it lives.
    pub key: Uuid,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    /// What kind of session it is, in the person's language.
    pub kind: String,
    /// It can name a pupil: it leaves only where the agency chose so.
    pub title: Option<String>,
    /// It tells where a child is: the same.
    pub place: Option<String>,
    /// Into the product, which asks for a sign-in.
    pub link: Option<String>,
    /// Minutes before the start.
    pub reminder: Option<u32>,
}

/// None of it reaches a log or an error.
impl std::fmt::Debug for CalendarEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CalendarEntry({})", self.key)
    }
}

/// The calendars of an agency's people. `put` and `remove` may be repeated: the result is the same.
pub trait Calendar: Send + Sync {
    /// Changes whenever the same entry would have to be written again (another connection, another choice of what is
    /// shown), or why nothing can be written.
    fn stamp(&self, ctx: &RequestCtx) -> impl Future<Output = PortResult<String>> + Send;

    /// Writes the entry in `person`'s calendar, or brings the one it has up to date.
    fn put(
        &self,
        ctx: &RequestCtx,
        person: ActorId,
        entry: &CalendarEntry,
    ) -> impl Future<Output = PortResult<()>> + Send;

    /// Takes it off; one the calendar does not have is gone already.
    fn remove(
        &self,
        ctx: &RequestCtx,
        person: ActorId,
        key: Uuid,
    ) -> impl Future<Output = PortResult<()>> + Send;
}
