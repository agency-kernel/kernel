//! The chat of a session's call (row k-call-chat-files, part 1: text only). Each message is a record of its own
//! (`call_message`) that only the flow principal sees, like the room and the board: a person reads and writes it
//! through these calls only, which the edge serves at the session's chat route.
//!
//! - **Who writes.** A person in the call under the join rules (crate::join), always as themself (`ctx.actor`:
//!   someone acting for another writes under their own name), inside the join window, while the session is live and
//!   has a call (a room). Staff who only watch do not write.
//! - **Who reads.** The same people, at the same times; and staff in scope (a role `video.watch.roles` lists, the
//!   session under their own view, as for watching) at any time, since adults and minors talk here. Anyone else, or
//!   at any other time: the answer an unknown session gets (`NotFound`), whether the session has messages or not.
//!   A read leaves no trace, unlike a watch (crate::watch records each one): a choice of this row, put to the
//!   orchestrator (kvid #209, review rev9 #208 point 3); a trace per read would be a row of its own.
//! - **One session's messages.** A read holds the messages of that session only, the newest
//!   `video.chat.read_max` of them, in sending order.
//! - **Settings.** `video.chat.enabled` turns the chat on or off (off: nobody reads or writes, as an unknown session);
//!   `video.chat.max_chars` bounds a message; `video.chat.keep_days` is how long a message is shown. A tenant can
//!   only lower the platform's numbers.
//! - **Kept for a while.** A message older than `video.chat.keep_days` is shown to nobody, as the inbox does with
//!   `messaging.inbox_keep_days`. The row itself stays until the platform can delete rows after a period (a kernel
//!   retention capability, its own row): no module can delete a record today.
//! - **The call hears of a message** (row k-call-chat-trace, part 2). `send_message` also answers the session's room
//!   link, so that the edge tells the people in the room that a message came (`Sent`); the notice holds the
//!   message's id and time, never its text, and a page reads the chat again to see it, under the rules above.
use chrono::{DateTime, TimeDelta, Utc};
use kernel_api::{
    ConfigKey, Dir, ListQuery, Op, PortError, PortResult, Reason, Record, RecordId, Records,
    RequestCtx, Settings, Uuid, Value, read, settings,
};

use crate::derived::{Derivation, instant_at};
use crate::flow;
use crate::join::{CLOSES_AT, Joiner, OPENS_AT};

/// The call messages (blueprint `call_message`).
pub const MESSAGES: &str = "call_messages";
const ENABLED: ConfigKey = ConfigKey("video.chat.enabled");
const MAX_CHARS: ConfigKey = ConfigKey("video.chat.max_chars");
const KEEP_DAYS: ConfigKey = ConfigKey("video.chat.keep_days");
/// The most messages one read returns: the newest, in sending order.
const READ_MAX: ConfigKey = ConfigKey("video.chat.read_max");

/// One message as a reader sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub id: Uuid,
    pub by: Uuid,
    pub body: String,
    pub sent_at: DateTime<Utc>,
}

/// A message just sent, and the room of the call it was sent in (the edge tells that room).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sent {
    pub message: Message,
    pub room_link: String,
}

/// The chat of a session as one person sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chat {
    /// The messages still shown, oldest first (at most `video.chat.read_max`, the newest ones).
    pub messages: Vec<Message>,
    /// Whether this person may write now.
    pub may_write: bool,
    pub max_chars: i64,
}

/// A stored message as a reader sees it.
fn message(r: &Record) -> PortResult<Message> {
    Ok(Message {
        id: read::uuid(r, "id")?,
        by: read::uuid(r, "author_id")?,
        body: read::text(r, "body")?,
        sent_at: read::time(r, "sent_at")?,
    })
}

impl<R: Records, S: Settings> Derivation<R, S> {
    /// Whether the person signed in behind `ctx` may read the chat of `occurrence`, and write in it: see the module
    /// doc. Anyone else is `NotFound`.
    async fn chat_reader(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        who: &Joiner,
    ) -> PortResult<bool> {
        if self.settings.setting(ctx, ENABLED).await?.as_bool() != Some(true) {
            return Err(PortError::NotFound);
        }
        if let Ok(seat) = self.seated(ctx, occurrence, who).await
            && self.live(&seat.o)?
            && self.in_window(ctx, &seat.o).await?
            && crate::room_link(&self.records, ctx, occurrence)
                .await?
                .is_some()
        {
            return Ok(true);
        }
        // staff in scope read at any time, and never write as a watcher
        self.watchable(ctx, occurrence, who).await?;
        Ok(false)
    }

    /// Whether now is inside the join window of the session `o`.
    async fn in_window(&self, ctx: &RequestCtx, o: &Record) -> PortResult<bool> {
        let now = self.clock.now(ctx.tenant);
        let opens = instant_at(
            self.manifest,
            &self.settings,
            ctx,
            &self.blueprint,
            OPENS_AT,
            o,
        )
        .await?;
        let closes = instant_at(
            self.manifest,
            &self.settings,
            ctx,
            &self.blueprint,
            CLOSES_AT,
            o,
        )
        .await?;
        Ok(now >= opens && now <= closes)
    }

    /// The chat of `occurrence` for the person signed in behind `ctx`: see the module doc.
    pub async fn chat(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        who: &Joiner,
    ) -> PortResult<Chat> {
        let may_write = self.chat_reader(ctx, occurrence, who).await?;
        let keep = settings::int(&self.settings, ctx, KEEP_DAYS).await?;
        let since = self.clock.now(ctx.tenant) - TimeDelta::days(keep);
        let cap = settings::int(&self.settings, ctx, READ_MAX).await?;
        let q = ListQuery::default()
            .filter("occurrence_id", Op::Eq, Value::Uuid(occurrence.0))
            .filter("sent_at", Op::Ge, Value::Time(since))
            // the id is a UUIDv7 made when the message is sent: its order is the sending order, ties of `sent_at`
            // (the same second) included
            .order("id", Dir::Desc)
            .limit(u32::try_from(cap).unwrap_or(u32::MAX));
        let mut messages = self
            .records
            .list(&flow(ctx), MESSAGES, q)
            .await?
            .iter()
            .map(message)
            .collect::<PortResult<Vec<_>>>()?;
        messages.reverse();
        Ok(Chat {
            messages,
            may_write,
            max_chars: settings::int(&self.settings, ctx, MAX_CHARS).await?,
        })
    }

    /// Sends `body` to the chat of `occurrence` as the person signed in behind `ctx`: see the module doc. An empty
    /// message (only spaces) is refused (`call.chat_empty`), a longer one than `video.chat.max_chars` too
    /// (`call.chat_too_long`).
    pub async fn send_message(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        who: &Joiner,
        body: &str,
    ) -> PortResult<Sent> {
        if !self.chat_reader(ctx, occurrence, who).await? {
            return Err(PortError::NotFound);
        }
        let body = body.trim();
        if body.is_empty() {
            return Err(PortError::refused("call.chat_empty"));
        }
        let max = settings::int(&self.settings, ctx, MAX_CHARS).await?;
        if i64::try_from(body.chars().count()).unwrap_or(i64::MAX) > max {
            return Err(PortError::Refused(
                Reason::new("call.chat_too_long").with("max", max),
            ));
        }
        // the room the call hears in, read before the message is kept: a failed read keeps nothing, so a send
        // tried again never leaves the message twice (review rev9 #236 point 1); a writer is in a call with a room
        let room_link = crate::room_link(&self.records, ctx, occurrence)
            .await?
            .unwrap_or_default();
        let now = self.clock.now(ctx.tenant);
        let mut f = Record::new();
        f.insert("id".into(), Value::Uuid(Uuid::now_v7()));
        f.insert("occurrence_id".into(), Value::Uuid(occurrence.0));
        // always the signed-in person, never someone they act for
        f.insert("author_id".into(), Value::Uuid(ctx.actor.0));
        f.insert("body".into(), Value::Text(body.into()));
        f.insert("sent_at".into(), Value::Time(now));
        // the answer is the message as stored
        let message = message(&self.records.create(&flow(ctx), MESSAGES, f).await?)?;
        Ok(Sent { message, room_link })
    }
}
