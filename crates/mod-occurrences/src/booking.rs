//! A person books their own place on a meeting (k-meeting-booking): the slots open to them, booking one, giving it back.
//!
//! The caller sees no meeting and no other booker: the module reads as the declared principal `booking` and answers
//! the slot, its places left and whether the person is on it. The person is the request's subject, so a guardian books
//! for their child by acting for them (the kernel checks that they may); who booked is kept (`booked_by`). A slot that
//! is not offered to the person (another audience or site, past, cancelled, unknown) is not found, whatever the cause.
//!
//! Every booking of a meeting writes the meeting at the version its places were counted on, so of two people racing
//! for the last one the second starts again and finds it taken.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use kernel_api::{
    Clock, ConfigKey, Dir, ListQuery, Op, PortError, PortResult, Record, RecordId, Records,
    RequestCtx, Settings, Uuid, Value, Write, read, settings,
};
use manifest::{Blueprint, Manifest};

use crate::derived::PARTICIPATIONS;
use crate::participants::{Roster, bound_command, removed};
use crate::{ENTITY, Run, participation, seats};

/// The declared principal the module reads slots and writes bookings as.
pub const PRINCIPAL: &str = "booking";
const TYPES: ConfigKey = ConfigKey("booking.types");
const AUDIENCES: ConfigKey = ConfigKey("booking.audience_roles");
const SINGLE: ConfigKey = ConfigKey("booking.single_types");
const PLACES: ConfigKey = ConfigKey("booking.default_places");
const SLOTS: ConfigKey = ConfigKey("booking.slots_max");
const READ_MAX: ConfigKey = ConfigKey("occurrence.participations_read_max");
/// Rounds of counting the places before the last refusal is answered (someone else booked meanwhile).
const ROUNDS: usize = 10;
const MEMBERSHIPS: &str = "memberships";
const UNITS: &str = "org_units";

/// A meeting as a booker sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct Slot {
    pub meeting: Record,
    pub places_left: i64,
    pub booked: bool,
    /// The person's own row on it, whatever its state.
    mine: Option<Record>,
    /// Who holds the place: the person, or the guardian acting for a child who does not book on their own.
    holder: Uuid,
    /// The holder has a place there already (for another child, or for themselves).
    shares: bool,
}

pub struct Booking<R, S> {
    pub records: R,
    pub settings: S,
    pub clock: Arc<dyn Clock>,
    pub manifest: &'static Manifest,
    pub blueprint: Arc<Blueprint>,
    /// The principal [`PRINCIPAL`] of the caller's tenant.
    pub reader: RequestCtx,
    pub run: Run,
}

impl<R: Records, S: Settings> Booking<R, S> {
    async fn texts(&self, ctx: &RequestCtx, key: ConfigKey) -> PortResult<Vec<String>> {
        let v = self.settings.setting(ctx, key).await?;
        serde_json::from_value(v)
            .map_err(|_| PortError::Internal(format!("config {}: not a list of texts", key.0)))
    }

    /// At most `occurrence.participations_read_max` rows of `table` whose `field` is `id`.
    async fn of(&self, table: &str, field: &str, id: Uuid) -> PortResult<Vec<Record>> {
        let cap = settings::int(&self.settings, &self.reader, READ_MAX).await?;
        let q = ListQuery::default()
            .filter(field, Op::Eq, Value::Uuid(id))
            .limit(u32::try_from(cap).unwrap_or(u32::MAX));
        self.records.list(&self.reader, table, q).await
    }

    /// The `memberships` that have not ended: a role that ended books nothing and acts for nobody.
    pub(crate) fn live(&self, memberships: Vec<Record>) -> PortResult<Vec<Record>> {
        let now = self.clock.now(self.reader.tenant);
        let mut out = vec![];
        for m in memberships {
            if read::opt_time(&m, "ends_at")?.is_none_or(|end| end > now) {
                out.push(m);
            }
        }
        Ok(out)
    }

    /// The slots open to the request's subject, soonest first: bookable meetings still planned and not started, for
    /// their audience, at a unit above or below one of theirs, with a place left or their own booking on it.
    pub async fn open(&self, ctx: &RequestCtx) -> PortResult<Vec<Slot>> {
        let mut all = self.slots(ctx).await?;
        all.retain(|s| s.booked || s.places_left > 0);
        Ok(all)
    }

    /// Those slots, full ones included.
    async fn slots(&self, ctx: &RequestCtx) -> PortResult<Vec<Slot>> {
        // The caller's own read: refused here when they may not act for the subject.
        self.records
            .list(ctx, MEMBERSHIPS, ListQuery::default().limit(1))
            .await?;
        let mut roles = BTreeSet::new();
        let mut units = BTreeSet::new();
        for m in self.live(self.of(MEMBERSHIPS, "actor_id", ctx.subject.0).await?)? {
            roles.insert(read::text(&m, "role")?);
            units.insert(read::uuid(&m, "org_unit_id")?);
        }
        let mut lines = BTreeMap::new();
        for u in &units {
            self.line(&mut lines, *u).await?;
        }
        let audiences = self.texts(ctx, AUDIENCES).await?;
        // Who holds the place when a meeting for `a` is open to the person: themselves, or for a `role*` (someone who
        // does not book on their own) whoever acts for them.
        let holder = |a: Option<&str>| {
            let mut acting = None;
            for (who, role) in audiences.iter().filter_map(|x| x.split_once(':')) {
                if a.is_some_and(|a| a != who) {
                    continue;
                }
                match role.strip_suffix('*') {
                    None if roles.contains(role) => return Some(ctx.subject.0),
                    Some(r) if roles.contains(r) && ctx.actor != ctx.subject => {
                        acting = Some(ctx.actor.0);
                    }
                    _ => {}
                }
            }
            acting
        };
        let single = self.texts(ctx, SINGLE).await?;
        let default = settings::int(&self.settings, ctx, PLACES).await?;
        let now = self.clock.now(ctx.tenant);
        let max = settings::int(&self.settings, ctx, SLOTS).await?;
        let page_size = settings::int(&self.settings, &self.reader, READ_MAX).await?;
        let page_size = u32::try_from(page_size).unwrap_or(u32::MAX).max(1);
        let mut out = vec![];
        for kind in self.texts(ctx, TYPES).await? {
            let mut q = ListQuery::default()
                .filter("meeting_type", Op::Eq, Value::Text(kind.clone()))
                .filter("starts_at", Op::Gt, Value::Time(now))
                .order("starts_at", Dir::Asc)
                .limit(page_size);
            if let Some(l) = &self.blueprint.lifecycle {
                q = q.filter("status", Op::Eq, Value::Text(l.initial.clone()));
            }
            // Page after page: the meetings of other schools and full ones take none of the places on the list.
            let (mut offered, mut page) = (0, 0);
            while offered < max {
                q.offset = Some(page * page_size);
                let meetings = self.records.list(&self.reader, ENTITY, q.clone()).await?;
                let last = meetings.len() < page_size as usize;
                for meeting in meetings {
                    if offered >= max {
                        break;
                    }
                    let site = read::uuid(&meeting, "site_id")?;
                    self.line(&mut lines, site).await?;
                    let near = units
                        .iter()
                        .any(|u| lines[&site].contains(u) || lines[u].contains(&site));
                    let audience = read::opt_text(&meeting, "audience")?;
                    let Some(holder) = holder(audience.as_deref()).filter(|_| near) else {
                        continue;
                    };
                    let places = match seats::places(&meeting) {
                        Some(n) => n,
                        None if single.contains(&kind) => 1,
                        None => default,
                    };
                    let (holders, mine) = self.holders(ctx, &meeting).await?;
                    // Someone staff took off a meeting does not book their way back onto it.
                    if mine.as_ref().map_or(Ok(false), taken_off)? {
                        continue;
                    }
                    let slot = Slot {
                        meeting,
                        places_left: (places - holders.0).max(0),
                        booked: mine
                            .as_ref()
                            .map_or(Ok(false), |p| removed(p).map(|r| !r))?,
                        mine,
                        holder,
                        shares: holders.1.contains(&holder),
                    };
                    offered += i64::from(slot.booked || slot.places_left > 0);
                    out.push(slot);
                }
                if last {
                    break;
                }
                page += 1;
            }
        }
        out.sort_by_key(|s| read::time(&s.meeting, "starts_at").ok());
        Ok(out)
    }

    /// Keeps in `lines` the units from `unit` up to its root, `unit` first.
    async fn line(&self, lines: &mut BTreeMap<Uuid, Vec<Uuid>>, unit: Uuid) -> PortResult<()> {
        if lines.contains_key(&unit) {
            return Ok(());
        }
        let mut line = vec![];
        let mut next = Some(unit);
        while let Some(at) = next.filter(|at| !line.contains(at)) {
            line.push(at);
            let u = self.records.get(&self.reader, UNITS, RecordId(at)).await?;
            next = read::opt_uuid(&u, "parent_id")?;
        }
        lines.insert(unit, line);
        Ok(())
    }

    /// The places taken on `meeting` with who holds them (a guardian and their children share one), and the row of the
    /// request's subject. A meeting with more people than one read takes is full.
    async fn holders(
        &self,
        ctx: &RequestCtx,
        meeting: &Record,
    ) -> PortResult<((i64, BTreeSet<Uuid>), Option<Record>)> {
        let roles = seats::seated_roles(&self.blueprint);
        let cap = settings::int(&self.settings, &self.reader, READ_MAX).await?;
        let (mut who, mut mine) = (BTreeSet::new(), None);
        let rows = self
            .of(PARTICIPATIONS, "occurrence_id", read::uuid(meeting, "id")?)
            .await?;
        let cut = i64::try_from(rows.len()).unwrap_or(i64::MAX) >= cap;
        for p in rows {
            let party = read::uuid(&p, "party_id")?;
            if roles.contains(&read::text(&p, "role")?) && !removed(&p)? {
                who.insert(read::opt_uuid(&p, "booked_by")?.unwrap_or(party));
            }
            if party == ctx.subject.0 {
                mine = Some(p);
            }
        }
        let taken = i64::try_from(who.len()).unwrap_or(i64::MAX);
        Ok(((if cut { i64::MAX } else { taken }, who), mine))
    }

    /// Books `meeting` for the request's subject. Booked already: nothing changes. One upcoming meeting of a type at
    /// a time; one that is cancelled is no longer upcoming, so its bookers are free.
    pub async fn book(&self, ctx: &RequestCtx, meeting: RecordId) -> PortResult<()> {
        let mut round = 1;
        loop {
            match self.book_once(ctx, meeting).await {
                Err(PortError::Refused(r))
                    if round < ROUNDS
                        && ["record.stale", "record.duplicate"].contains(&r.code.as_str()) =>
                {
                    round += 1;
                }
                done => return done,
            }
        }
    }

    async fn book_once(&self, ctx: &RequestCtx, meeting: RecordId) -> PortResult<()> {
        let all = self.slots(ctx).await?;
        let slot = the(&all, meeting)?;
        if slot.booked {
            return Ok(());
        }
        let kind = slot.meeting.get("meeting_type");
        if all
            .iter()
            .any(|s| s.booked && s.meeting.get("meeting_type") == kind)
        {
            return Err(PortError::refused("booking.already_booked"));
        }
        if slot.places_left == 0 && !slot.shares {
            return Err(PortError::refused("booking.full"));
        }
        let role = seats::seated_roles(&self.blueprint)
            .pop_first()
            .ok_or_else(|| PortError::Internal("no seated role".into()))?;
        let by = ("booked_by".to_string(), Value::Uuid(slot.holder));
        let m = &slot.meeting;
        let place = match &slot.mine {
            Some(p) => bound_command(
                p,
                &Roster::of(self.manifest)?.back,
                Record::from([("role".to_string(), Value::Text(role)), by]),
            )?,
            None => {
                let (site, provider) = (read::uuid(m, "site_id")?, read::uuid(m, "provider_id")?);
                match participation(meeting.0, site, provider, ctx.subject.0, &role) {
                    Write::Create { entity, mut fields } => {
                        fields.extend([by]);
                        Write::Create { entity, fields }
                    }
                    w => w,
                }
            }
        };
        // The meeting as it was counted: someone who booked meanwhile makes this write stale.
        let held = Record::from([("title".to_string(), Value::Text(read::text(m, "title")?))]);
        let held = crate::series::update(ENTITY, meeting, read::int(m, manifest::VERSION)?, held);
        self.run
            .writes(&self.records, &self.reader, vec![held, place])
            .await?;
        Ok(())
    }

    /// Gives the subject's place on `meeting` back, before it starts. Not booked: nothing changes.
    pub async fn cancel(&self, ctx: &RequestCtx, meeting: RecordId) -> PortResult<()> {
        let all = self.slots(ctx).await?;
        let slot = the(&all, meeting)?;
        if let (true, Some(p)) = (slot.booked, &slot.mine) {
            let back = Record::from([("given_back".to_string(), Value::Bool(true))]);
            let w = bound_command(p, &Roster::of(self.manifest)?.off, back)?;
            self.run
                .writes(&self.records, &self.reader, vec![w])
                .await?;
        }
        Ok(())
    }
}

/// Whether someone else than the person (or whoever acts for them) took them off: their place was not given back.
pub(crate) fn taken_off(p: &Record) -> PortResult<bool> {
    Ok(removed(p)? && p.get("given_back") != Some(&Value::Bool(true)))
}

fn the(all: &[Slot], meeting: RecordId) -> PortResult<&Slot> {
    all.iter()
        .find(|s| s.meeting.get("id") == Some(&Value::Uuid(meeting.0)))
        .ok_or(PortError::NotFound)
}
