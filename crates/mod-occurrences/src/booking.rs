//! A person books their own place on a meeting (k-meeting-booking): the slots open to them, booking one, giving it
//! back, and the attendance that records the onboarding step (ADR 032, a step of kind `meeting`).
//!
//! The caller sees no meeting and no other booker: the module reads as the declared principal `booking` and answers
//! the slot, its places left and whether the person is on it. The person is the request's subject, so a guardian books
//! for their child by acting for them (the kernel checks that they may); who booked is kept (`booked_by`). A slot that
//! is not offered to the person (another audience or site, past, cancelled, unknown) is not found, whatever the cause.
//!
//! A family (the guardians of the same children) holds one place, whoever of them presses (`place_of`). A tutor holds
//! their own on a meeting for tutors, whoever they have a child with; someone who acts for a child without being their
//! guardian books the place of that child's family.
//!
//! Every booking of a meeting writes the meeting at the version its places were counted on, so of two people racing
//! for the last one the second starts again and finds it taken. Attendance is recorded with the caller's own rights.
use std::collections::BTreeSet;
use std::collections::btree_map::{BTreeMap, Entry};
use std::sync::Arc;

use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use kernel_api::{
    Clock, ConfigKey, Dir, ListFilter, ListQuery, Op, PortError, PortResult, Reason, Record,
    RecordId, Records, RequestCtx, Settings, Uuid, Value, Write, read, settings,
};
use manifest::{Blueprint, Manifest, StepKind};

use crate::commitment::People;
use crate::derived::PARTICIPATIONS;
use crate::participants::{Roster, bound_command, removed};
use crate::{Bound, ENTITY, Run, TENANT_ZONE, participation, recurrence, seats, texts};

/// The declared principal the module reads slots and writes bookings as.
pub const PRINCIPAL: &str = "booking";
const TYPES: ConfigKey = ConfigKey("booking.types");
pub(crate) const AUDIENCES: ConfigKey = ConfigKey("booking.audience_roles");
const SINGLE: ConfigKey = ConfigKey("booking.single_types");
const PLACES: ConfigKey = ConfigKey("booking.default_places");
const SLOTS: ConfigKey = ConfigKey("booking.slots_max");
const SEVERAL: ConfigKey = ConfigKey("booking.several_types");
const SEVERAL_CANCEL: ConfigKey = ConfigKey("booking.several_cancel");
const CLOSES: ConfigKey = ConfigKey("booking.closes_hours");
pub(crate) const READ_MAX: ConfigKey = ConfigKey("occurrence.participations_read_max");
/// The attendances of someone who came; the first is the one recorded here.
const COMING: [&str; 2] = ["present", "late"];
/// Rounds of counting the places before the last refusal is answered (someone else booked meanwhile).
pub(crate) const ROUNDS: usize = 10;
pub(crate) const MEMBERSHIPS: &str = "memberships";
const UNITS: &str = "org_units";

/// A meeting as a booker sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct Slot {
    pub meeting: Record,
    pub places_left: i64,
    pub booked: bool,
    /// When booking it closes.
    pub closes_at: DateTime<Utc>,
    /// The person may still book it, and neither they nor their family has a place on it.
    pub to_book: bool,
    /// The person's own row on it, whatever its state.
    mine: Option<Record>,
    /// Who books: the person, or whoever acts for a child who does not book on their own.
    by: Uuid,
    /// Whose place it is when nobody of the family has one yet.
    holder: Uuid,
    /// Who holds the place already: the person or someone of their family.
    held: Option<Uuid>,
    /// Booking is closed.
    closed: bool,
}

/// Who books a meeting ([`Slot::by`]), whose place it is ([`Slot::holder`]) and the family who shares it.
struct Booker {
    by: Uuid,
    holder: Uuid,
    family: BTreeSet<Uuid>,
    /// The roles the meeting admits the holder by.
    roles: BTreeSet<String>,
    /// The child a guardian acts for.
    child: Option<Uuid>,
}

/// The places taken on a meeting.
struct Taken {
    places: i64,
    /// Whose place the person would share.
    held: Option<Uuid>,
    /// The person's own row.
    mine: Option<Record>,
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
    /// At most `occurrence.participations_read_max` rows of `table` whose `field` is `id`.
    pub(crate) async fn of(&self, table: &str, field: &str, id: Uuid) -> PortResult<Vec<Record>> {
        let cap = settings::int(&self.settings, &self.reader, READ_MAX).await?;
        let q = ListQuery::default()
            .filter(field, Op::Eq, Value::Uuid(id))
            .limit(u32::try_from(cap).unwrap_or(u32::MAX));
        self.records.list(&self.reader, table, q).await
    }

    /// The `memberships` that count: a role that ended, or that its person lost with their record, books nothing and
    /// acts for nobody.
    pub(crate) async fn live(&self, memberships: Vec<Record>) -> PortResult<Vec<Record>> {
        let now = self.clock.now(self.reader.tenant);
        let (mut out, mut lost) = (vec![], BTreeMap::new());
        for m in memberships {
            if read::opt_time(&m, "ends_at")?.is_none_or(|end| end > now) {
                let who = read::uuid(&m, "actor_id")?;
                if let Entry::Vacant(e) = lost.entry(who) {
                    e.insert(self.lost_roles(who).await?);
                }
                if !lost[&who].contains(&read::text(&m, "role")?) {
                    out.push(m);
                }
            }
        }
        Ok(out)
    }

    /// The roles `who` lost (`access.person_status`): those of each kind whose records of theirs are all closed, as
    /// the kernel counts them at each call. It takes them from whoever signs in; here they are read for others too,
    /// and for someone who keeps another role.
    async fn lost_roles(&self, who: Uuid) -> PortResult<BTreeSet<String>> {
        let mut lost = BTreeSet::new();
        for b in &self.manifest.blueprints {
            let Some(a) = &b.access else { continue };
            let Some(ps) = &a.person_status else { continue };
            let Some(by) = a.attrs.get(&ps.by) else {
                continue;
            };
            let mut open = BTreeMap::new();
            for r in self.of(&b.table, &by.field, who).await? {
                let live = read::opt_text(&r, &ps.field)?.is_none_or(|s| !ps.closed.contains(&s));
                *open.entry(read::text(&r, &ps.kind)?).or_insert(false) |= live;
            }
            for (kind, open) in open {
                if !open {
                    lost.extend(ps.roles.get(&kind).into_iter().flatten().cloned());
                }
            }
        }
        Ok(lost)
    }

    /// The slots open to the request's subject, soonest first: bookable meetings still planned and not started, for
    /// their audience, at a unit above or below one of theirs, that they may still book or have booked. At most
    /// `booking.slots_max` to book of each type; those they are on already are all there.
    pub async fn open(&self, ctx: &RequestCtx) -> PortResult<Vec<Slot>> {
        let mut all = self.slots(ctx, None).await?;
        all.retain(Slot::offered);
        Ok(all)
    }

    /// The slot `meeting` as the request's subject may see it, full or closed ones too.
    pub async fn slot(&self, ctx: &RequestCtx, meeting: RecordId) -> PortResult<Slot> {
        the(&self.slots(ctx, Some(meeting)).await?, meeting).cloned()
    }

    /// The people of the family of someone who has or acts for `children`: those children and whoever has one of them.
    async fn family(&self, children: BTreeSet<Uuid>) -> PortResult<BTreeSet<Uuid>> {
        let mut all = children.clone();
        for c in children {
            let q = ListQuery::default().filter("children", Op::Has, Value::Uuid(c));
            let rows = self.records.list(&self.reader, MEMBERSHIPS, q).await?;
            for m in self.live(rows).await? {
                all.insert(read::uuid(&m, "actor_id")?);
            }
        }
        Ok(all)
    }

    /// Those slots, full ones included, and `wanted` however many come before it.
    async fn slots(&self, ctx: &RequestCtx, wanted: Option<RecordId>) -> PortResult<Vec<Slot>> {
        // The caller's own read: refused here when they may not act for the subject.
        self.records
            .list(ctx, MEMBERSHIPS, ListQuery::default().limit(1))
            .await?;
        let mut roles = BTreeSet::new();
        let mut units = BTreeSet::new();
        let mut kids = BTreeMap::<String, BTreeSet<Uuid>>::new();
        let mine = self.of(MEMBERSHIPS, "actor_id", ctx.subject.0).await?;
        for m in self.live(mine).await? {
            let role = read::text(&m, "role")?;
            kids.entry(role.clone()).or_default().extend(children(&m));
            roles.insert(role);
            units.insert(read::uuid(&m, "org_unit_id")?);
        }
        let mut lines = BTreeMap::new();
        let audiences = texts(&self.settings, ctx, AUDIENCES).await?;
        // The family each role gives the person: a guardian's, none for a tutor's.
        let mut families = BTreeMap::new();
        for (role, of) in kids {
            families.insert(role, self.family(of).await?);
        }
        let acted_for = self.family(BTreeSet::from([ctx.subject.0])).await?;
        // Who books when a meeting for `a` is open to the person: themselves, sharing the place with the family of every
        // role it admits; or for a `role*` (someone who does not book on their own) whoever acts for them.
        let booker = |a: Option<&str>| {
            let (mut own, mut acting) = (None, None);
            for (who, role) in audiences.iter().filter_map(|x| x.split_once(':')) {
                if a.is_some_and(|a| a != who) {
                    continue;
                }
                match role.strip_suffix('*') {
                    None if roles.contains(role) => {
                        let b = own.get_or_insert_with(|| Booker {
                            by: ctx.subject.0,
                            holder: ctx.subject.0,
                            family: BTreeSet::new(),
                            roles: BTreeSet::new(),
                            child: None,
                        });
                        b.family.extend(families.get(role).into_iter().flatten());
                        b.roles.insert(role.to_string());
                    }
                    Some(r) if roles.contains(r) && ctx.actor != ctx.subject => {
                        let guardian = acted_for.contains(&ctx.actor.0);
                        // The roles that book on their own are the guardian's; the child's is this one.
                        let alone = audiences.iter().filter_map(|x| x.split_once(':'));
                        let alone = alone.filter(|(w, r)| *w == who && !r.ends_with('*'));
                        acting = Some(Booker {
                            by: ctx.actor.0,
                            holder: if guardian { ctx.actor.0 } else { ctx.subject.0 },
                            family: acted_for.clone(),
                            roles: match guardian {
                                true => alone.map(|(_, r)| r.to_string()).collect(),
                                false => BTreeSet::from([r.to_string()]),
                            },
                            child: guardian.then_some(ctx.subject.0),
                        });
                    }
                    _ => {}
                }
            }
            own.or(acting)
        };
        let targets = self.targets(ctx).await?;
        let mut people = BTreeMap::new();
        let single = texts(&self.settings, ctx, SINGLE).await?;
        let several = texts(&self.settings, ctx, SEVERAL).await?;
        let closes = Duration::hours(settings::int(&self.settings, ctx, CLOSES).await?);
        let default = settings::int(&self.settings, ctx, PLACES).await?;
        let now = self.clock.now(ctx.tenant);
        let max = settings::int(&self.settings, ctx, SLOTS).await?;
        let page_size = self.page().await?;
        let mut out = vec![];
        for kind in texts(&self.settings, ctx, TYPES).await? {
            let mut q = ListQuery::default()
                .filter("meeting_type", Op::Eq, Value::Text(kind.clone()))
                .filter("starts_at", Op::Gt, Value::Time(now))
                .order("starts_at", Dir::Asc)
                .limit(page_size);
            if let Some(l) = &self.blueprint.lifecycle {
                q = q.filter("status", Op::Eq, Value::Text(l.initial.clone()));
            }
            let first = out.len();
            // Page after page: the meetings of other schools and full ones take none of the places on the list.
            let (mut offered, mut page) = (0, 0);
            loop {
                q.offset = Some(page * page_size);
                let meetings = self.records.list(&self.reader, ENTITY, q.clone()).await?;
                let last = meetings.len() < page_size as usize;
                let mut ids = vec![];
                for m in &meetings {
                    ids.push(Value::Uuid(read::uuid(m, "id")?));
                }
                let mut on = None;
                for meeting in meetings {
                    // Past the list's length: only what was asked for and those the person is on.
                    let id = read::uuid(&meeting, "id")?;
                    if offered >= max && wanted != Some(RecordId(id)) {
                        if on.is_none() {
                            on = Some(self.on(ctx.subject.0, &ids).await?);
                        }
                        if !on.as_ref().is_some_and(|on| on.contains(&id)) {
                            continue;
                        }
                    }
                    let site = read::uuid(&meeting, "site_id")?;
                    let mut near = false;
                    for u in &units {
                        near = near || self.near(&mut lines, *u, site).await?;
                    }
                    let audience = read::opt_text(&meeting, "audience")?;
                    let Some(booker) = booker(audience.as_deref()).filter(|_| near) else {
                        continue;
                    };
                    let places = match seats::places(&meeting) {
                        Some(n) => n,
                        None if single.contains(&kind) => 1,
                        None => default,
                    };
                    let taken = self.taken(ctx, &meeting, &booker).await?;
                    // Someone staff took off a meeting does not book their way back onto it.
                    if taken.mine.as_ref().map_or(Ok(false), taken_off)? {
                        continue;
                    }
                    let on = taken
                        .mine
                        .as_ref()
                        .map_or(Ok(false), |p| removed(p).map(|r| !r))?;
                    // Its provider runs it: a duty, not a place, like an organiser's.
                    if !on && read::opt_uuid(&meeting, "provider_id")? == Some(booker.holder) {
                        continue;
                    }
                    // Who it is meant for, by their record as it is now; whoever is on it stays, and their family.
                    if !on && taken.held.is_none() && targets.asked(&meeting) {
                        let staged = targets.staged(&meeting);
                        let key = (booker.holder, booker.roles, booker.child, staged);
                        if !people.contains_key(&key) {
                            let person = self
                                .profile(&targets, &meeting, key.0, &key.1, key.2)
                                .await?;
                            people.insert(key.clone(), person);
                        }
                        if !targets.meant(&meeting, &people[&key]) {
                            continue;
                        }
                    }
                    let closes_at = read::time(&meeting, "starts_at")? - closes;
                    let slot = Slot {
                        meeting,
                        places_left: (places - taken.places).max(0),
                        booked: on,
                        closes_at,
                        to_book: false,
                        mine: taken.mine,
                        by: booker.by,
                        holder: booker.holder,
                        held: taken.held,
                        closed: closes_at <= now,
                    };
                    if offered >= max && !slot.booked && wanted != Some(RecordId(id)) {
                        continue;
                    }
                    // Those the person is on already leave the list as long.
                    offered += i64::from(slot.offered() && !slot.booked);
                    out.push(slot);
                }
                if last {
                    break;
                }
                page += 1;
            }
            // One upcoming meeting of a type at a time, unless the type is one people book several of.
            let has = !several.contains(&kind) && out[first..].iter().any(|s| s.booked);
            for s in &mut out[first..] {
                s.to_book = s.offered() && !s.booked && s.held.is_none() && !has;
            }
        }
        out.sort_by_key(|s| read::time(&s.meeting, "starts_at").ok());
        Ok(out)
    }

    /// Which of `meetings` `who` has a row on.
    async fn on(&self, who: Uuid, meetings: &[Value]) -> PortResult<BTreeSet<Uuid>> {
        let q = ListQuery::default()
            .filter("party_id", Op::Eq, Value::Uuid(who))
            .typed(ListFilter::In("occurrence_id".into(), meetings.to_vec()))
            .limit(self.page().await?);
        let rows = self.records.list(&self.reader, PARTICIPATIONS, q).await?;
        rows.iter()
            .map(|p| read::uuid(p, "occurrence_id"))
            .collect()
    }

    /// Is `unit` above or below `site`, or the same?
    pub(crate) async fn near(
        &self,
        lines: &mut BTreeMap<Uuid, Vec<Uuid>>,
        unit: Uuid,
        site: Uuid,
    ) -> PortResult<bool> {
        self.line(lines, unit).await?;
        self.line(lines, site).await?;
        Ok(lines[&site].contains(&unit) || lines[&unit].contains(&site))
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

    /// The places taken on `meeting`, whether `booker` or someone of their family holds one, and the row of the request's
    /// subject. A meeting with more people than one read takes is full.
    async fn taken(
        &self,
        ctx: &RequestCtx,
        meeting: &Record,
        booker: &Booker,
    ) -> PortResult<Taken> {
        let roles = seats::seated_roles(&self.blueprint);
        let cap = settings::int(&self.settings, &self.reader, READ_MAX).await?;
        let (mut who, mut held, mut mine) = (BTreeSet::new(), None, None);
        let rows = self
            .of(PARTICIPATIONS, "occurrence_id", read::uuid(meeting, "id")?)
            .await?;
        let cut = i64::try_from(rows.len()).unwrap_or(i64::MAX) >= cap;
        for p in rows {
            let party = read::uuid(&p, "party_id")?;
            if roles.contains(&read::text(&p, "role")?) && !removed(&p)? {
                let of = match read::opt_uuid(&p, "place_of")? {
                    Some(of) => of,
                    None => read::opt_uuid(&p, "booked_by")?.unwrap_or(party),
                };
                let shares = |x: &Uuid| *x == booker.holder || booker.family.contains(x);
                if shares(&party) || shares(&of) {
                    held = Some(of);
                }
                who.insert(of);
            }
            if party == ctx.subject.0 {
                mine = Some(p);
            }
        }
        let taken = i64::try_from(who.len()).unwrap_or(i64::MAX);
        Ok(Taken {
            places: if cut { i64::MAX } else { taken },
            held,
            mine,
        })
    }

    /// Books `meeting` for the request's subject. Booked already: nothing changes. One upcoming meeting of a type at
    /// a time, but for `booking.several_types`; one that is cancelled is no longer upcoming, so its bookers are free.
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
        let all = self.slots(ctx, Some(meeting)).await?;
        let slot = the(&all, meeting)?;
        if slot.booked {
            return Ok(());
        }
        if slot.closed {
            return Err(PortError::refused("booking.closed"));
        }
        let kind = slot.meeting.get("meeting_type");
        if !self.several(ctx, slot).await?
            && all
                .iter()
                .any(|s| s.booked && s.meeting.get("meeting_type") == kind)
        {
            return Err(PortError::refused("booking.already_booked"));
        }
        if slot.places_left == 0 && slot.held.is_none() {
            return Err(PortError::refused("booking.full"));
        }
        let (of, m) = (People::of(self.manifest)?, &slot.meeting);
        let held = (read::text(m, "kind")?, read::text(m, "delivery_mode")?);
        let (with, who) = (
            (&self.records, &self.settings),
            [("party_id", ctx.subject.0)],
        );
        crate::open::in_mode(&of, with, &self.reader, (&held.0, &held.1), &who).await?;
        let role = seats::seated_roles(&self.blueprint)
            .pop_first()
            .ok_or_else(|| PortError::Internal("no seated role".into()))?;
        let place_of = slot.held.unwrap_or(slot.holder);
        let by = [("booked_by", slot.by), ("place_of", place_of)]
            .map(|(f, who)| (f.to_string(), Value::Uuid(who)));
        let place = match &slot.mine {
            Some(p) => bound_command(
                p,
                &Roster::of(self.manifest)?.back,
                Record::from_iter(
                    by.into_iter()
                        .chain([("role".to_string(), Value::Text(role))]),
                ),
            )?,
            None => {
                let (site, provider) = (read::uuid(m, "site_id")?, read::uuid(m, "provider_id")?);
                match participation(meeting.0, site, provider, ctx.subject.0, &role) {
                    Write::Create { entity, mut fields } => {
                        fields.extend(by);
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

    /// Whether people book several meetings of the slot's type.
    async fn several(&self, ctx: &RequestCtx, slot: &Slot) -> PortResult<bool> {
        let kind = read::opt_text(&slot.meeting, "meeting_type")?.unwrap_or_default();
        Ok(texts(&self.settings, ctx, SEVERAL).await?.contains(&kind))
    }

    /// Gives the subject's place on `meeting` back, before it starts. Not booked: nothing changes. A place on a meeting
    /// of a type people book several of is theirs to give back only where the tenant says so; what else staff put them
    /// on it for (as an organiser) never is.
    pub async fn cancel(&self, ctx: &RequestCtx, meeting: RecordId) -> PortResult<()> {
        let all = self.slots(ctx, Some(meeting)).await?;
        let slot = the(&all, meeting)?;
        if let (true, Some(p)) = (slot.booked, &slot.mine) {
            let seated = seats::seated_roles(&self.blueprint).contains(&read::text(p, "role")?);
            if !seated {
                return Err(PortError::refused("booking.not_undone"));
            }
            if self.several(ctx, slot).await?
                && !settings::bool_at(
                    &self.settings,
                    ctx,
                    SEVERAL_CANCEL,
                    read::uuid(&slot.meeting, "site_id")?,
                )
                .await?
            {
                return Err(PortError::refused("booking.not_undone"));
            }
            let back = Record::from([("given_back".to_string(), Value::Bool(true))]);
            let w = bound_command(p, &Roster::of(self.manifest)?.off, back)?;
            self.run
                .writes(&self.records, &self.reader, vec![w])
                .await?;
        }
        Ok(())
    }

    /// Records that `party` attended `meeting` and, on the booker's own record, the day of their onboarding step: this
    /// year's, and never one to come. `held` false takes the attendance back, unless the pack holds it (`locks`); the
    /// day then falls back to the booker's latest other meeting, and stays when this meeting did not give it.
    pub async fn attendance(
        &self,
        ctx: &RequestCtx,
        meeting: RecordId,
        party: Uuid,
        held: bool,
    ) -> PortResult<Option<NaiveDate>> {
        let m = self.records.get(ctx, ENTITY, meeting).await?;
        let kind = read::opt_text(&m, "meeting_type")?.unwrap_or_default();
        if !self.dating(ctx).await?.contains(&kind) {
            return Err(PortError::refused("booking.not_bookable"));
        }
        self.check_live(&m)?;
        let q = ListQuery::default()
            .filter("occurrence_id", Op::Eq, Value::Uuid(meeting.0))
            .filter("party_id", Op::Eq, Value::Uuid(party))
            .limit(1);
        let rows = self.records.list(ctx, PARTICIPATIONS, q).await?;
        let p = rows.first().ok_or(PortError::NotFound)?;
        if removed(p)? {
            return Err(PortError::NotFound);
        }
        let came = COMING.contains(
            &read::opt_text(p, "attendance")?
                .unwrap_or_default()
                .as_str(),
        );
        // Nobody confirmed them here: the date, if any, comes from elsewhere and stays.
        if !held && !came {
            return Ok(None);
        }
        let (now, start) = (self.clock.now(ctx.tenant), read::time(&m, "starts_at")?);
        let day = self.day(&m, start).await?;
        if start > now || day.year() != self.day(&m, now).await?.year() {
            return Err(PortError::refused("booking.attendance_day"));
        }
        let (step, actor, done) = self.step()?;
        let who = read::opt_uuid(p, "booked_by")?.unwrap_or(party);
        let q = ListQuery::default()
            .filter(&actor, Op::Eq, Value::Uuid(who))
            .limit(self.page().await?);
        let people = self.records.list(ctx, &step.table, q).await?;
        let person = match people.as_slice() {
            [one] => one,
            [] => return Err(PortError::refused("booking.no_person_record")),
            _ => return Err(PortError::refused("booking.several_person_records")),
        };
        let on = match crate::checks::opt_date(person, &done)? {
            _ if held => Some(day),
            Some(d) if d == day => self.last_came(who, read::uuid(p, "id")?).await?,
            other => other,
        };
        // The attendance first: whoever may not record it is told so, not what their own record refuses.
        let mut writes = vec![];
        if held != came {
            let seen = if held {
                Value::Text(COMING[0].into())
            } else {
                Value::Null
            };
            // The reason of an absence noted before goes with it.
            let mut fields = Record::from([("attendance".to_string(), seen)]);
            for f in ["absence_reason", "absence_reason_id"] {
                fields.insert(f.into(), Value::Null);
            }
            let (id, version) = (read::uuid(p, "id")?, read::int(p, manifest::VERSION)?);
            writes.push(crate::series::update(
                PARTICIPATIONS,
                RecordId(id),
                version,
                fields,
            ));
        }
        // Written even when it stays: of two attendances taken back at once, the second starts from the first's day.
        let done_on = on.map_or(Value::Null, Value::Date);
        let fields = Record::from([(done, done_on)]);
        writes.push(bound_command(person, &step, fields)?);
        self.run.writes(&self.records, ctx, writes).await?;
        Ok(on)
    }

    /// The day of the latest bookable meeting `who` came to, for themselves or for a child they booked for, leaving
    /// the row `but` out. Read as the module's principal: the staff taking one back may not see another school's.
    async fn last_came(&self, who: Uuid, but: Uuid) -> PortResult<Option<NaiveDate>> {
        let types = self.dating(&self.reader).await?;
        let size = self.page().await?;
        let mut meetings = BTreeSet::new();
        // Someone staff put on a meeting booked nothing: they are found by their own row.
        for by in ["booked_by", "party_id"] {
            for came in COMING {
                let mut q = ListQuery::default()
                    .filter(by, Op::Eq, Value::Uuid(who))
                    .filter("attendance", Op::Eq, Value::Text(came.into()))
                    .order("id", Dir::Asc)
                    .limit(size);
                for page in 0.. {
                    q.offset = Some(page * size);
                    let rows = self
                        .records
                        .list(&self.reader, PARTICIPATIONS, q.clone())
                        .await?;
                    for p in &rows {
                        let holder = read::opt_uuid(p, "booked_by")?.unwrap_or(who);
                        if holder == who && read::uuid(p, "id")? != but && !removed(p)? {
                            meetings.insert(read::uuid(p, "occurrence_id")?);
                        }
                    }
                    if rows.len() < size as usize {
                        break;
                    }
                }
            }
        }
        let mut last = None;
        for m in meetings {
            let m = self.records.get(&self.reader, ENTITY, RecordId(m)).await?;
            let kind = read::opt_text(&m, "meeting_type")?.unwrap_or_default();
            if types.contains(&kind) && self.check_live(&m).is_ok() {
                last = last.max(Some(self.day(&m, read::time(&m, "starts_at")?).await?));
            }
        }
        Ok(last)
    }

    /// The types of meeting whose attendance dates a step: those people book, but the ones they book several of.
    async fn dating(&self, ctx: &RequestCtx) -> PortResult<Vec<String>> {
        let several = texts(&self.settings, ctx, SEVERAL).await?;
        let mut types = texts(&self.settings, ctx, TYPES).await?;
        types.retain(|t| !several.contains(t));
        Ok(types)
    }

    /// The rows one read takes.
    async fn page(&self) -> PortResult<u32> {
        let n = settings::int(&self.settings, &self.reader, READ_MAX).await?;
        Ok(u32::try_from(n).unwrap_or(u32::MAX).max(1))
    }

    /// The day `t` is on where `m` takes place.
    async fn day(&self, m: &Record, t: DateTime<Utc>) -> PortResult<NaiveDate> {
        let zone = match read::opt_text(m, "time_zone")? {
            Some(z) => z,
            None => settings::text(&self.settings, &self.reader, TENANT_ZONE).await?,
        };
        Ok(recurrence::local(t, recurrence::zone(&zone)?).date())
    }

    /// Refuses a session people do not book, and one that is no longer to come.
    pub(crate) async fn check_bookable(&self, ctx: &RequestCtx, m: &Record) -> PortResult<()> {
        let kind = read::opt_text(m, "meeting_type")?.unwrap_or_default();
        if !texts(&self.settings, ctx, TYPES).await?.contains(&kind)
            || read::time(m, "starts_at")? <= self.clock.now(ctx.tenant)
        {
            return Err(PortError::refused("booking.not_bookable"));
        }
        self.check_live(m)
    }

    /// A cancelled meeting was attended by nobody.
    pub(crate) fn check_live(&self, m: &Record) -> PortResult<()> {
        if let (Some(l), Some(c)) = (&self.blueprint.lifecycle, &self.blueprint.conflicts) {
            let state = read::text(m, &l.field)?;
            if c.ignore_states.contains(&state) {
                return Err(PortError::Refused(
                    Reason::new("occurrence.not_open").with("status", state),
                ));
            }
        }
        Ok(())
    }

    /// Where the pack's journeys record a meeting: the person's command that dates it (the only writer of a step's
    /// date, ADR 032), their user field and the date field.
    fn step(&self) -> PortResult<(Bound, String, String)> {
        let mut found = BTreeSet::new();
        for j in &self.manifest.onboarding.journeys {
            let Some(b) = self.manifest.blueprint(&j.subject) else {
                continue;
            };
            for s in j.steps.iter().filter(|s| s.kind == StepKind::Meeting) {
                let mut writers = b.commands.iter();
                if let Some((c, _)) =
                    writers.find(|(_, c)| c.module_only && c.fields.contains(&s.done))
                {
                    found.insert((b.table.clone(), c.clone(), j.actor.clone(), s.done.clone()));
                }
            }
        }
        match (found.pop_first(), found.is_empty()) {
            (Some((table, command, actor, done)), true) => {
                Ok((Bound { table, command }, actor, done))
            }
            _ => Err(PortError::Internal(
                "the journeys date the booked step by no command, or by several".into(),
            )),
        }
    }
}

/// Whether someone else than the person (or whoever acts for them) took them off: their place was not given back.
pub(crate) fn taken_off(p: &Record) -> PortResult<bool> {
    Ok(removed(p)? && p.get("given_back") != Some(&Value::Bool(true)))
}

/// The children a membership gives its person.
pub(crate) fn children(membership: &Record) -> impl Iterator<Item = Uuid> {
    let list = match membership.get("children") {
        Some(Value::Json(serde_json::Value::Array(l))) => l.as_slice(),
        _ => &[],
    };
    list.iter().filter_map(|c| c.as_str()?.parse().ok())
}

impl Slot {
    /// On the person's list: theirs already, or still to be had.
    fn offered(&self) -> bool {
        self.booked || (self.places_left > 0 || self.held.is_some()) && !self.closed
    }
}

fn the(all: &[Slot], meeting: RecordId) -> PortResult<&Slot> {
    all.iter()
        .find(|s| s.meeting.get("id") == Some(&Value::Uuid(meeting.0)))
        .ok_or(PortError::NotFound)
}
