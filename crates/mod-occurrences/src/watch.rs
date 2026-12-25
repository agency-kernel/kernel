//! Watching a session's call (row k-call-guests, G-TRI-LK-5): staff in scope see and hear an online session without
//! taking part, and every watch leaves a trace.
//!
//! - **Who watches.** A person who holds a role `video.watch.roles` lists (none by default: nobody watches until an
//!   agency says who) and who sees the session under their own view (their scope), always as themself (`ctx.actor`:
//!   someone acting for another watches under their own name and view). Only inside the join window, and only while
//!   the session is live (not cancelled or archived). Everything else answers as an unknown session (`NotFound`),
//!   before the window included for anyone who may not watch.
//! - **What they get.** The room's link, for the edge to give a token that subscribes only (no camera, microphone,
//!   screen or data), and whether the people in the call are shown the watcher (`video.watch.shown`, on by default).
//! - **The trace.** Each answer with a link writes an `occurrence_watch` record (session, watcher, when, shown) as the
//!   flow principal, before the link is returned: no token without its trace. A failed write gives no link. Nothing
//!   renews a watcher's pass by itself: when it ends, the watcher asks again, which leaves another trace.
//! - **Who reads the traces.** The same people who may watch the session (a watch role, the session in their scope),
//!   at any time, newest first. Nobody reads them through the generic records API (the flow principal only).
use chrono::{DateTime, Utc};
use kernel_api::{
    Cause, ConfigKey, Dir, ListQuery, Op, PortError, PortResult, Record, RecordId, Records,
    RequestCtx, Settings, Uuid, Value, read,
};

use crate::derived::{Derivation, instant_at};
use crate::join::{CLOSES_AT, Joiner, OPENS_AT};
use crate::{ENTITY, flow};

/// The table of call watches (the pack's `occurrence_watch` blueprint).
pub const WATCHES: &str = "occurrence_watches";
const ROLES: ConfigKey = ConfigKey("video.watch.roles");
const SHOWN: ConfigKey = ConfigKey("video.watch.shown");

/// What a person who may watch gets inside the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchLink {
    pub join_url: String,
    pub closes_at: DateTime<Utc>,
    /// Whether the people in the call are shown this watcher.
    pub shown: bool,
}

/// The answer to a person who may watch: the link inside the window, or the window's opening before it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchAnswer {
    Link(WatchLink),
    Opens(DateTime<Utc>),
}

/// One recorded watch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Watched {
    pub watcher: Uuid,
    pub at: DateTime<Utc>,
    pub shown: bool,
}

impl<R: Records, S: Settings> Derivation<R, S> {
    /// The session, when the person signed in behind `ctx` may watch it: a person, holding a watch role, who sees it
    /// under their own view. Anything else is `NotFound`.
    pub(crate) async fn watchable(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        who: &Joiner,
    ) -> PortResult<Record> {
        // only a person watches: a timer, a webhook or an import never does
        if ctx.cause != Cause::User {
            return Err(PortError::NotFound);
        }
        let roles = self.settings.setting(ctx, ROLES).await?;
        let holds = roles.as_array().is_some_and(|l| {
            l.iter()
                .any(|r| r.as_str().is_some_and(|r| who.roles.contains(r)))
        });
        if !holds {
            return Err(PortError::NotFound);
        }
        // always as themself, under their own view: their scope decides which sessions they may watch
        let own = RequestCtx::user(ctx.tenant, ctx.actor);
        let o = self.records.get(&own, ENTITY, occurrence).await?;
        // read only through the agency's list (`people.read_scopes`): a record to read, not a call to watch
        if !who.in_scope {
            return Err(PortError::NotFound);
        }
        Ok(o)
    }

    /// The watch answer of `occurrence` for the person signed in behind `ctx`: see the module doc. `usable` says
    /// whether the edge can give a watcher's token for a room's link (one that subscribes only): a link it cannot is
    /// `NotFound`, before any trace. The trace is written before the link is returned.
    pub async fn watch(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        no_room: Option<String>,
        who: &Joiner,
        usable: impl Fn(&str) -> bool,
    ) -> PortResult<WatchAnswer> {
        let o = self.watchable(ctx, occurrence, who).await?;
        // a session that is not live (the states the blueprint's conflicts ignore: cancelled, archived) has no room
        if let (Some(l), Some(c)) = (&self.blueprint.lifecycle, &self.blueprint.conflicts) {
            let state = read::opt_text(&o, &l.field)?;
            if state.is_some_and(|st| c.ignore_states.contains(&st)) {
                return Err(PortError::NotFound);
            }
        }
        let now = self.clock.now(ctx.tenant);
        let opens = instant_at(
            self.manifest,
            &self.settings,
            ctx,
            &self.blueprint,
            OPENS_AT,
            &o,
        )
        .await?;
        let closes = instant_at(
            self.manifest,
            &self.settings,
            ctx,
            &self.blueprint,
            CLOSES_AT,
            &o,
        )
        .await?;
        // at closes_at exactly the edge gives no token any more (it would end now), so no trace either
        if now >= closes {
            return Err(PortError::NotFound);
        }
        if now < opens {
            return Ok(WatchAnswer::Opens(opens));
        }
        let join_url = crate::room_link(&self.records, ctx, occurrence)
            .await?
            .or(no_room)
            .filter(|l| usable(l))
            .ok_or(PortError::NotFound)?;
        let shown = self.settings.setting(ctx, SHOWN).await?.as_bool() != Some(false);
        // the trace first: no link (so no token) without it
        let mut f = Record::new();
        f.insert("id".into(), Value::Uuid(Uuid::now_v7()));
        f.insert("occurrence_id".into(), Value::Uuid(occurrence.0));
        f.insert("watcher_id".into(), Value::Uuid(ctx.actor.0));
        f.insert("watched_at".into(), Value::Time(now));
        f.insert("shown".into(), Value::Bool(shown));
        self.records.create(&flow(ctx), WATCHES, f).await?;
        Ok(WatchAnswer::Link(WatchLink {
            join_url,
            closes_at: closes,
            shown,
        }))
    }

    /// The recorded watches of `occurrence`, newest first (at most the kernel's list default,
    /// `kernel.list_limit_default`), for a person who may watch it
    /// (any time, not only inside the window). Anything else is `NotFound`.
    pub async fn watches(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        who: &Joiner,
    ) -> PortResult<Vec<Watched>> {
        self.watchable(ctx, occurrence, who).await?;
        let q = ListQuery::default()
            .filter("occurrence_id", Op::Eq, Value::Uuid(occurrence.0))
            .order("watched_at", Dir::Desc);
        self.records
            .list(&flow(ctx), WATCHES, q)
            .await?
            .iter()
            .map(|r| {
                Ok(Watched {
                    watcher: read::uuid(r, "watcher_id")?,
                    at: read::time(r, "watched_at")?,
                    shown: !matches!(r.get("shown"), Some(Value::Bool(false))),
                })
            })
            .collect()
    }
}
