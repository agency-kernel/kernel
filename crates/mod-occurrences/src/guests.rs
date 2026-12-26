//! Guest links to a session's call (row k-call-guests part 2, G-TRI-LK-4): someone without an account joins an online
//! session's call with camera and microphone only, by a link one of its organisers made.
//!
//! - **Off by default.** Nothing here works unless the agency turns `video.guests.enabled` on: the people in a call
//!   may be minors. Turned off later, every link stops working at once (each join reads it again).
//! - **Who makes, lists and revokes links.** Only an organiser of the session (an active `organiser` participation),
//!   always as themself (`ctx.actor`), only for a live session (not cancelled or archived), and only before its join
//!   window closes. Anyone else is answered as about an unknown session (`NotFound`).
//! - **The link.** It holds a secret the edge draws; only the secret's SHA-256 is kept (`occurrence_guest_link`,
//!   read and written by the flow principal only). It is valid `video.guests.valid_hours` (24 at most) and never past
//!   the window's close; an organiser can revoke it before. The hash never leaves this module.
//! - **The guest's join.** By the link alone: no account, no actor. A link that is unknown, of another secret,
//!   revoked, expired, for a session no longer live or past its window, or of an agency with guests off, is one
//!   answer: `NotFound`. Before the window opens, a valid link learns only when it opens. Inside it, an
//!   `occurrence_guest_join` record (link, session, when) is written as the flow principal before the room's link is
//!   returned: no guest in a call without its trace. Nothing in it names the guest.
use chrono::{DateTime, TimeDelta, Utc};
use kernel_api::{
    ConfigKey, Dir, ListQuery, Op, PortError, PortResult, Record, RecordId, Records, RequestCtx,
    Settings, Uuid, Value, read,
};

use crate::derived::{Derivation, instant_at};
use crate::join::{CLOSES_AT, Joiner, OPENS_AT};
use crate::{ENTITY, flow};

/// The table of guest links (the pack's `occurrence_guest_link` blueprint).
pub const LINKS: &str = "occurrence_guest_links";
/// The table of guest joins (the pack's `occurrence_guest_join` blueprint).
pub const JOINS: &str = "occurrence_guest_joins";
const ENABLED: ConfigKey = ConfigKey("video.guests.enabled");
const VALID_HOURS: ConfigKey = ConfigKey("video.guests.valid_hours");

/// A link just made: its id and until when it works. The secret is the edge's, never kept here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MadeLink {
    pub id: Uuid,
    pub expires_at: DateTime<Utc>,
}

/// One guest link of a session, as its organisers see it (never its hash).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestLink {
    pub id: Uuid,
    pub created_by: Uuid,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub revoked_at: Option<DateTime<Utc>>,
    /// How many times a guest joined with it.
    pub joins: usize,
}

/// What a guest's valid link gives inside the window: the room's link, until when the guest may be in the call (the
/// earlier of the link's end and the window's close).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestSeat {
    pub join_url: String,
    pub until: DateTime<Utc>,
}

/// The answer to a valid guest link: the seat inside the window, or the window's opening before it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuestAnswer {
    Seat(GuestSeat),
    Opens(DateTime<Utc>),
}

impl<R: Records, S: Settings> Derivation<R, S> {
    async fn guests_on(&self, ctx: &RequestCtx) -> PortResult<()> {
        if self.settings.setting(ctx, ENABLED).await?.as_bool() == Some(true) {
            Ok(())
        } else {
            Err(PortError::NotFound)
        }
    }

    /// The session, when guests are on and the person signed in behind `ctx` organises it, and it is live. Anything
    /// else is `NotFound`.
    async fn organised(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        who: &Joiner,
    ) -> PortResult<Record> {
        self.guests_on(ctx).await?;
        let seat = self.seated(ctx, occurrence, who).await?;
        if !seat.organiser || !self.live(&seat.o)? {
            return Err(PortError::NotFound);
        }
        Ok(seat.o)
    }

    async fn window(
        &self,
        ctx: &RequestCtx,
        o: &Record,
    ) -> PortResult<(DateTime<Utc>, DateTime<Utc>)> {
        let at = |name| instant_at(self.manifest, &self.settings, ctx, &self.blueprint, name, o);
        Ok((at(OPENS_AT).await?, at(CLOSES_AT).await?))
    }

    /// Makes a guest link to the call of `occurrence` for its organiser signed in behind `ctx`, keeping only
    /// `secret_hash` (the hex SHA-256 of the secret the edge drew). See the module doc.
    pub async fn make_guest_link(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        who: &Joiner,
        secret_hash: String,
    ) -> PortResult<MadeLink> {
        let o = self.organised(ctx, occurrence, who).await?;
        let (_, closes) = self.window(ctx, &o).await?;
        let now = self.clock.now(ctx.tenant);
        if now >= closes {
            return Err(PortError::NotFound);
        }
        let hours = kernel_api::settings::int(&self.settings, ctx, VALID_HOURS).await?;
        let expires_at = closes.min(now + TimeDelta::hours(hours));
        let id = Uuid::now_v7();
        let mut f = Record::new();
        f.insert("id".into(), Value::Uuid(id));
        f.insert("occurrence_id".into(), Value::Uuid(occurrence.0));
        f.insert("created_by".into(), Value::Uuid(ctx.actor.0));
        f.insert("created_at".into(), Value::Time(now));
        f.insert("expires_at".into(), Value::Time(expires_at));
        f.insert("secret_hash".into(), Value::Text(secret_hash));
        self.records.create(&flow(ctx), LINKS, f).await?;
        Ok(MadeLink { id, expires_at })
    }

    /// The guest links of `occurrence`, newest first (at most the kernel's list default), with how many times each
    /// was used, for its organiser signed in behind `ctx`. Anything else is `NotFound`.
    pub async fn guest_links(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        who: &Joiner,
    ) -> PortResult<Vec<GuestLink>> {
        self.organised(ctx, occurrence, who).await?;
        let on = |q: ListQuery| q.filter("occurrence_id", Op::Eq, Value::Uuid(occurrence.0));
        let links = self
            .records
            .list(
                &flow(ctx),
                LINKS,
                on(ListQuery::default()).order("id", Dir::Desc),
            )
            .await?;
        let joins = self
            .records
            .list(&flow(ctx), JOINS, on(ListQuery::default()))
            .await?;
        links
            .iter()
            .map(|l| {
                let id = read::uuid(l, "id")?;
                Ok(GuestLink {
                    id,
                    created_by: read::uuid(l, "created_by")?,
                    created_at: read::time(l, "created_at")?,
                    expires_at: read::time(l, "expires_at")?,
                    revoked_at: read::opt_time(l, "revoked_at")?,
                    joins: joins
                        .iter()
                        .filter(|j| read::uuid(j, "link_id").is_ok_and(|x| x == id))
                        .count(),
                })
            })
            .collect()
    }

    /// Revokes the guest link `link` of `occurrence` for its organiser signed in behind `ctx`: no guest joins with it
    /// any more (a guest already in the call stays until their token ends). A link of another session is `NotFound`;
    /// one revoked already stays as it was.
    pub async fn revoke_guest_link(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        link: Uuid,
        who: &Joiner,
    ) -> PortResult<()> {
        self.organised(ctx, occurrence, who).await?;
        let l = self.records.get(&flow(ctx), LINKS, RecordId(link)).await?;
        if read::uuid(&l, "occurrence_id")? != occurrence.0 {
            return Err(PortError::NotFound);
        }
        if read::opt_time(&l, "revoked_at")?.is_some() {
            return Ok(());
        }
        let mut f = Record::new();
        f.insert("revoked_at".into(), Value::Time(self.clock.now(ctx.tenant)));
        f.insert("revoked_by".into(), Value::Uuid(ctx.actor.0));
        // the version read: a revocation racing another one changes nothing it did not see
        f.insert(
            "version".into(),
            l.get("version").cloned().unwrap_or(Value::Null),
        );
        self.records
            .update(&flow(ctx), LINKS, RecordId(link), f)
            .await?;
        Ok(())
    }

    /// A guest's join with the link `link` of the tenant behind `ctx` (nobody in it: the edge's ctx for a caller
    /// without an account). `matches` says whether a kept hash is the one of the secret the guest gave (the edge
    /// compares in constant time); `usable` whether the edge can give a guest's token for a room's link. See the
    /// module doc: every refusal is `NotFound`, and the trace is written before the room's link is returned.
    pub async fn guest_join(
        &self,
        ctx: &RequestCtx,
        link: Uuid,
        no_room: Option<String>,
        matches: impl Fn(&str) -> bool,
        usable: impl Fn(&str) -> bool,
    ) -> PortResult<GuestAnswer> {
        self.guests_on(ctx).await?;
        let l = self.records.get(&flow(ctx), LINKS, RecordId(link)).await?;
        if !matches(&read::text(&l, "secret_hash")?) {
            return Err(PortError::NotFound);
        }
        let now = self.clock.now(ctx.tenant);
        let expires_at = read::time(&l, "expires_at")?;
        if read::opt_time(&l, "revoked_at")?.is_some() || now >= expires_at {
            return Err(PortError::NotFound);
        }
        let occurrence = RecordId(read::uuid(&l, "occurrence_id")?);
        let o = self.records.get(&flow(ctx), ENTITY, occurrence).await?;
        if !self.live(&o)? {
            return Err(PortError::NotFound);
        }
        let (opens, closes) = self.window(ctx, &o).await?;
        if now >= closes {
            return Err(PortError::NotFound);
        }
        if now < opens {
            return Ok(GuestAnswer::Opens(opens));
        }
        let join_url = crate::room_link(&self.records, ctx, occurrence)
            .await?
            .or(no_room)
            .filter(|u| usable(u))
            .ok_or(PortError::NotFound)?;
        // the trace first: no room's link (so no token) without it
        let mut f = Record::new();
        f.insert("id".into(), Value::Uuid(Uuid::now_v7()));
        f.insert("link_id".into(), Value::Uuid(link));
        f.insert("occurrence_id".into(), Value::Uuid(occurrence.0));
        f.insert("joined_at".into(), Value::Time(now));
        self.records.create(&flow(ctx), JOINS, f).await?;
        Ok(GuestAnswer::Seat(GuestSeat {
            join_url,
            until: expires_at.min(closes),
        }))
    }
}
