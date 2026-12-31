//! Drop-in sessions (f-permanences): video sessions nobody books, for one audience, that whoever they are for joins
//! while they are under way. Which kinds of session are drop-ins is the pack's (`queue.kinds`).
//!
//! A person is offered a drop-in only when one of the staff who follow them animates it (an organiser of it): the staff
//! person their own record names (`queue.followed_by`, a field of the people the pack's journeys are about), and for
//! a guardian those of their children. Its audience must be one of theirs (`booking.audience_roles`, as for meetings:
//! a role written with `*` counts only while someone acts for that person, never for them signed in alone).
//! The caller sees no other session and nobody else: the module reads as the declared principal `queue` and answers
//! the sessions offered. Any other session is not found, whatever the cause.
//!
//! A drop-in is under way from its start until one of its animators closes it (`closed_at`) or the clock does
//! (`queue.close_after_minutes` after its planned end); one cancelled or put away (a state the blueprint's conflicts
//! ignore) is offered to nobody.
use std::collections::BTreeSet;
use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use kernel_api::{
    Clock, ConfigKey, Dir, ListFilter, ListQuery, Op, PortError, PortResult, Record, RecordId,
    Records, RequestCtx, Settings, Uuid, Value, read, settings,
};
use manifest::{Blueprint, Manifest};

use crate::booking::{AUDIENCES, Booking, MEMBERSHIPS, READ_MAX, children};
use crate::derived::PARTICIPATIONS;
use crate::participants::ACTIVE;
use crate::{ENTITY, ORGANISER, Run, texts};

/// The declared principal the module reads drop-ins and their animators as.
pub const PRINCIPAL: &str = "queue";
const KINDS: ConfigKey = ConfigKey("queue.kinds");
const FOLLOWED_BY: ConfigKey = ConfigKey("queue.followed_by");
const CLOSE_AFTER: ConfigKey = ConfigKey("queue.close_after_minutes");
const LISTED: ConfigKey = ConfigKey("queue.listed_max");
/// The longest a drop-in lasts, for the window its sessions are looked for in.
const LONGEST: Duration = Duration::hours(24);

/// The drop-ins offered to a person: those under way, soonest first, and the next one to come.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Overview {
    pub current: Vec<Record>,
    pub next: Option<Record>,
}

/// Who a person is for drop-ins: the audiences they belong to and the staff who follow them.
#[derive(Debug, Clone, PartialEq, Default)]
struct Visitor {
    audiences: BTreeSet<String>,
    followers: BTreeSet<Uuid>,
}

pub struct DropIns<R, S> {
    pub records: R,
    pub settings: S,
    pub clock: Arc<dyn Clock>,
    pub manifest: &'static Manifest,
    pub blueprint: Arc<Blueprint>,
    /// The principal [`PRINCIPAL`] of the caller's tenant.
    pub reader: RequestCtx,
}

impl<R: Records + Clone, S: Settings + Clone> DropIns<R, S> {
    /// The booking module's reads of a person (their memberships, their records), as this module's principal.
    fn people(&self) -> Booking<R, S> {
        Booking {
            records: self.records.clone(),
            settings: self.settings.clone(),
            clock: self.clock.clone(),
            manifest: self.manifest,
            blueprint: self.blueprint.clone(),
            reader: self.reader,
            run: Run::Commit,
        }
    }

    /// The drop-ins offered to the request's subject (or the child the caller acts for).
    pub async fn overview(&self, ctx: &RequestCtx) -> PortResult<Overview> {
        let now = self.clock.now(ctx.tenant);
        let mut out = Overview::default();
        for s in self.offered(ctx, None).await? {
            if read::time(&s, "starts_at")? <= now {
                out.current.push(s);
            } else if out.next.is_none() {
                out.next = Some(s);
            }
        }
        Ok(out)
    }

    /// The drop-in `id` as the request's subject may see it; not found when it is not offered to them.
    pub async fn one(&self, ctx: &RequestCtx, id: RecordId) -> PortResult<Record> {
        let mut found = self.offered(ctx, Some(id)).await?;
        found.pop().ok_or(PortError::NotFound)
    }

    /// The audiences of the subject and the staff who follow them (the module doc).
    async fn visitor(&self, ctx: &RequestCtx) -> PortResult<Visitor> {
        // The caller's own read: refused here when they may not act for the subject.
        self.records
            .list(ctx, MEMBERSHIPS, ListQuery::default().limit(1))
            .await?;
        let people = self.people();
        let mut roles = BTreeSet::new();
        let mut followed = BTreeSet::from([ctx.subject.0]);
        let own = people.of(MEMBERSHIPS, "actor_id", ctx.subject.0).await?;
        for m in people.live(own).await? {
            roles.insert(read::text(&m, "role")?);
            followed.extend(children(&m));
        }
        let mut audiences = BTreeSet::new();
        for pair in texts(&self.settings, ctx, AUDIENCES).await? {
            let (audience, role) = pair.split_once(':').ok_or_else(|| {
                PortError::Internal(format!("config {}: not `audience:role`", AUDIENCES.0))
            })?;
            let counts = match role.strip_suffix('*') {
                None => roles.contains(role),
                // only while someone acts for them (booking.rs reads it so)
                Some(r) => roles.contains(r) && ctx.actor != ctx.subject,
            };
            if counts {
                audiences.insert(audience.to_string());
            }
        }
        let field = settings::text(&self.settings, ctx, FOLLOWED_BY).await?;
        let mut followers = BTreeSet::new();
        if !field.is_empty() {
            let (blueprint, actor) = people.people()?;
            let mut staff = BTreeSet::new();
            for who in followed {
                for r in people.of(&blueprint.table, &actor, who).await? {
                    staff.extend(read::opt_uuid(&r, &field)?);
                }
            }
            for s in staff {
                let r = self
                    .records
                    .get(&self.reader, &blueprint.table, RecordId(s));
                match r.await {
                    Ok(r) => followers.extend(read::opt_uuid(&r, &actor)?),
                    Err(PortError::NotFound) => {}
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(Visitor {
            audiences,
            followers,
        })
    }

    /// The drop-ins offered to the subject, soonest first (only `wanted` when given): live ones not closed, under way
    /// or to come, for one of their audiences, animated by someone who follows them. At most `queue.listed_max` of
    /// them, cut after the filters: the read takes up to `occurrence.participations_read_max` of the agency's.
    async fn offered(&self, ctx: &RequestCtx, wanted: Option<RecordId>) -> PortResult<Vec<Record>> {
        let visitor = self.visitor(ctx).await?;
        let kinds = texts(&self.settings, ctx, KINDS).await?;
        if kinds.is_empty() || visitor.followers.is_empty() || visitor.audiences.is_empty() {
            return Ok(vec![]);
        }
        let now = self.clock.now(ctx.tenant);
        let after = Duration::minutes(settings::int(&self.settings, ctx, CLOSE_AFTER).await?);
        let cap = usize::try_from(settings::int(&self.settings, ctx, LISTED).await?).unwrap_or(0);
        let read_max = settings::int(&self.settings, &self.reader, READ_MAX).await?;
        let kinds = kinds.into_iter().map(Value::Text).collect();
        let mut q = ListQuery::default()
            .typed(ListFilter::In("kind".into(), kinds))
            .typed(ListFilter::Range(
                "starts_at".into(),
                Some(Value::Time(now - after - LONGEST)),
                None,
            ))
            .order("starts_at", Dir::Asc)
            .limit(u32::try_from(read_max).unwrap_or(u32::MAX));
        if let Some(id) = wanted {
            q = q.filter("id", Op::Eq, Value::Uuid(id.0));
        }
        let mut open = vec![];
        for s in self.records.list(&self.reader, ENTITY, q).await? {
            if self.open(&s, now, after)?
                && visitor.audiences.contains(&read::text(&s, "audience")?)
            {
                open.push(s);
            }
        }
        let animated = self.animated_by(&open, &visitor.followers).await?;
        let mut out = vec![];
        for s in open {
            if out.len() < cap && animated.contains(&read::uuid(&s, "id")?) {
                out.push(s);
            }
        }
        Ok(out)
    }

    /// Live (not in a state the blueprint's conflicts ignore), not closed, and not past the clock's close.
    fn open(&self, s: &Record, now: DateTime<Utc>, after: Duration) -> PortResult<bool> {
        if let (Some(l), Some(c)) = (&self.blueprint.lifecycle, &self.blueprint.conflicts) {
            let state = read::opt_text(s, &l.field)?;
            if state.is_some_and(|st| c.ignore_states.contains(&st)) {
                return Ok(false);
            }
        }
        Ok(read::opt_time(s, "closed_at")?.is_none() && now < read::time(s, "ends_at")? + after)
    }

    /// The ids of `sessions` that one of `followers` animates (an active organiser of it).
    async fn animated_by(
        &self,
        sessions: &[Record],
        followers: &BTreeSet<Uuid>,
    ) -> PortResult<BTreeSet<Uuid>> {
        let ids = sessions
            .iter()
            .map(|s| read::uuid(s, "id").map(Value::Uuid))
            .collect::<PortResult<Vec<_>>>()?;
        if ids.is_empty() {
            return Ok(BTreeSet::new());
        }
        let cap = settings::int(&self.settings, &self.reader, READ_MAX).await?;
        let q = ListQuery::default()
            .typed(ListFilter::In("occurrence_id".into(), ids))
            .typed(ListFilter::In(
                "party_id".into(),
                followers.iter().map(|f| Value::Uuid(*f)).collect(),
            ))
            .filter("role", Op::Eq, Value::Text(ORGANISER.into()))
            .filter("status", Op::Eq, Value::Text(ACTIVE.into()))
            .limit(u32::try_from(cap).unwrap_or(u32::MAX));
        let rows = self.records.list(&self.reader, PARTICIPATIONS, q).await?;
        rows.iter()
            .map(|p| read::uuid(p, "occurrence_id"))
            .collect()
    }
}
