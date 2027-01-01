//! Occurrences module: one dated delivery of a service (a lesson, a visit, a shift), the periods and series that
//! produce them, their derived status, presence and reports.
//!
//! Uses only `kernel-api` ports: the record store (`Records`, whose `Write::Deliver` puts messages in the outbox),
//! settings, timers and, for online
//! occurrences, the `VideoRooms` capability. It never sees other tenants' data, SQL, or a connection; the kernel
//! adds the tenant predicate and the caller's access filter to every call and checks every state change against
//! the blueprint's lifecycle. State names, rules and offsets come from the blueprint and declared config.
pub mod assignment;
pub mod assistant;
pub mod board;
pub mod booking;
pub mod chat;
pub mod checks;
pub mod closed;
mod commitment;
pub mod derived;
pub mod engagement;
pub mod event_guests;
pub mod groups;
pub mod guests;
pub mod holidays;
pub mod idle;
mod invites;
pub mod join;
mod open;
pub mod own_pairs;
pub mod pairs;
pub mod participants;
pub mod periods;
pub mod plan_pairs;
pub mod popularity;
pub mod rating;
pub mod recurrence;
pub mod reports;
mod seats;
pub mod series;
pub mod summaries;
mod targets;
pub mod watch;

use std::collections::BTreeSet;
use std::sync::Arc;

use kernel_api::{
    Cause, ConfigKey, DateTime, Dir, ListQuery, Op, PortError, PortResult, Reason, Record,
    RecordId, Records, RequestCtx, RoomRequest, Settings, Utc, Uuid, Value, VideoRooms, Write,
    read, settings,
};
use manifest::{Blueprint, Manifest};

/// The blueprint and table this module implements (its binding to the pack; debt H4: to come from its module
/// manifest like the commands it runs).
pub const BLUEPRINT: &str = "occurrence";
pub const ENTITY: &str = "occurrences";
/// The table of the occurrences' video rooms (`occurrence_room`: occurrence id, room id, join link): a record of its own
/// that only the flow principal may see or create, so no read of an occurrence carries the link (G11).
pub const ROOMS: &str = "occurrence_rooms";

/// The flow principal of the caller's tenant: the one that writes and reads the room link.
pub(crate) fn flow(ctx: &RequestCtx) -> RequestCtx {
    RequestCtx::system(ctx.tenant, Cause::Flow)
}

/// The ways of holding a session that take place by video (k-video-rooms-open): a session of one of them gets its call
/// room when it is planned, and the room is opened again at each join.
pub(crate) const ROOM_MODES: ConfigKey = ConfigKey("video.room_modes");

/// Whether a session held in `mode` takes place by video (`video.room_modes`).
pub(crate) async fn by_video<S: Settings>(
    settings: &S,
    ctx: &RequestCtx,
    mode: Option<&str>,
) -> PortResult<bool> {
    let Some(mode) = mode else {
        return Ok(false);
    };
    let listed = settings.setting(ctx, ROOM_MODES).await?;
    Ok(listed
        .as_array()
        .is_some_and(|l| l.iter().any(|v| v.as_str() == Some(mode))))
}

/// This module's id in the pack's module manifests (`packs/<pack>/modules/<id>.yaml`): which tenants have it on is
/// config (`modules.enabled`), and the blueprint commands it runs are bound there (`bindings`), never named here.
pub const MODULE: &str = "scheduling";

/// A blueprint command this module runs, by the slot name its manifest binds to one (`bindings`). The fitness test
/// `h4_module_slots_are_bound_and_bindings_used` checks every slot is bound and every binding is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot(pub &'static str);

/// The command that freezes a report (subject only).
pub(crate) const SEAL: Slot = Slot("seal");
/// The command that calls off one occurrence of a series.
pub(crate) const VOID_ONE: Slot = Slot("void_one");
/// The command that moves one occurrence to a new slot: a series edit runs it on an occurrence that has children
/// (a joint session), so its blueprint's command cascade moves each child with its own guards, trail and messages.
pub(crate) const MOVE_ONE: Slot = Slot("move_one");

/// The commands that take a person off a session and put them back.
pub(crate) const ROSTER_OFF: Slot = Slot("roster_off");
pub(crate) const ROSTER_BACK: Slot = Slot("roster_back");

/// What a slot is bound to: the table of the bound entity and the command name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bound {
    pub table: String,
    pub command: String,
}

/// The table and command the pack binds to `slot` for this module. A pack without the module or the binding is a
/// wiring error of the host, reported as internal.
pub fn bound(m: &Manifest, slot: Slot) -> PortResult<Bound> {
    let b = m
        .module(MODULE)
        .and_then(|md| md.binding(slot.0))
        .ok_or_else(|| PortError::Internal(format!("{MODULE}: slot {} is not bound", slot.0)))?;
    let table = m
        .blueprint(&b.entity)
        .map(|bp| bp.table.clone())
        .ok_or_else(|| {
            PortError::Internal(format!("{MODULE}: slot {} has no blueprint", slot.0))
        })?;
    Ok(Bound {
        table,
        command: b.command.clone(),
    })
}

/// H11: limits are declared keys.
const SERIES_READ_MAX: ConfigKey = ConfigKey("series.read_max_occurrences");
const TITLE_MAX_LENGTH: ConfigKey = ConfigKey("record.title_max_length");
const TENANT_ZONE: ConfigKey = ConfigKey("tenant.time_zone");
const ENTRY_BACK_DAYS: ConfigKey = ConfigKey("occurrence.entry_back_days");

/// The module's view of one occurrence.
#[derive(Debug, Clone, PartialEq)]
pub struct Occurrence {
    pub id: RecordId,
    pub site_id: Uuid,
    pub provider_id: Uuid,
    /// None for a meeting or an event planned for whoever comes.
    pub beneficiary_id: Option<Uuid>,
    pub substitute_id: Option<Uuid>,
    pub status: String,
    pub title: String,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub series_id: Option<Uuid>,
    pub original_start: Option<DateTime<Utc>>,
    pub time_zone: Option<String>,
    /// Edited on its own ("this"): series-wide edits leave it alone.
    pub overridden: bool,
    /// May take place on a closed day of its site's calendar.
    pub closed_day_allowed: bool,
    /// The blueprint's kind, as stored (fixed at creation; with the delivery mode it chooses the lifecycle variant).
    pub kind: Option<String>,
    /// The joint session this occurrence is one provider's part of (planning step 8).
    pub parent_id: Option<Uuid>,
    pub classroom_id: Option<Uuid>,
    /// The kernel's version of the row: an update says which version it was computed from (GT13).
    pub version: i64,
}

impl Occurrence {
    pub fn from_record(r: &Record) -> PortResult<Self> {
        Ok(Self {
            id: RecordId(read::uuid(r, "id")?),
            site_id: read::uuid(r, "site_id")?,
            provider_id: read::uuid(r, "provider_id")?,
            beneficiary_id: read::opt_uuid(r, "beneficiary_id")?,
            substitute_id: read::opt_uuid(r, "substitute_id")?,
            status: read::text(r, "status")?,
            title: read::text(r, "title")?,
            starts_at: read::time(r, "starts_at")?,
            ends_at: read::time(r, "ends_at")?,
            series_id: read::opt_uuid(r, "series_id")?,
            original_start: read::opt_time(r, "original_start")?,
            time_zone: read::opt_text(r, "time_zone")?,
            overridden: matches!(r.get("overridden"), Some(Value::Bool(true))),
            closed_day_allowed: matches!(r.get("closed_day_allowed"), Some(Value::Bool(true))),
            kind: read::opt_text(r, "kind")?,
            parent_id: read::opt_uuid(r, "parent_id")?,
            classroom_id: read::opt_uuid(r, "classroom_id")?,
            version: read::int(r, manifest::VERSION)?,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewOccurrence {
    pub site_id: Uuid,
    pub provider_id: Uuid,
    pub beneficiary_id: Option<Uuid>,
    pub substitute_id: Option<Uuid>,
    /// The room it takes (a classroom): double booking of the room is refused (step 4).
    pub classroom_id: Option<Uuid>,
    pub title: String,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    /// The tenant's clock now: how far back a session may be entered counts from it (`occurrence.entry_back_days`).
    pub now: DateTime<Utc>,
    /// Open a video room through the capability port.
    pub online: bool,
    /// Take place even on a closed day of the site's calendar (otherwise refused with `occurrence.closed_day`).
    pub allow_closed_day: bool,
    /// The blueprint's kind (its default when `None`).
    pub kind: Option<String>,
    /// The joint session this occurrence is one provider's part of: the caller must see it (`ref`).
    pub parent_id: Option<Uuid>,
    /// Back-office details, delivery mode and organisers (D12, G51, G60).
    pub more: NewDetails,
}

/// The optional parts of a new occurrence a back-office form gives (D12, G51, G60).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NewDetails {
    /// Fields of [`DETAILS`], [`CONTEXT`] and `meeting_type`, as the kernel takes them (it checks types, options and ranges).
    pub details: Record,
    /// Who organises it: a participation with role `organiser` each, in the same unit of work. A field event and a
    /// collective meeting need at least one (`occurrence.organiser_required`).
    pub organisers: Vec<Uuid>,
    /// The pair it serves: its delivery mode is the pair's (one source).
    pub engagement_id: Option<Uuid>,
    /// `in_person` or `remote`; without a pair, the creator's choice (the blueprint's default when `None`).
    pub delivery_mode: Option<String>,
}

/// The back-office details of an occurrence an edit may change (D12); `meeting_type` is fixed at creation.
pub const DETAILS: [&str; 10] = [
    "audience",
    "target_situation_ids",
    "target_stages",
    "max_participants",
    "theme_id",
    "event_type_id",
    "activity_id",
    "budget_other",
    "staff_fte",
    "staff_unit_cost",
];

/// A session's teaching context (G-PCB-4), chosen when it is planned: given by `occurrences.create` and by
/// `series.create`, whose occurrences each take the series' own.
pub const CONTEXT: [&str; 5] = [
    "programme_id",
    "level_ids",
    "subject_ids",
    "specialty_ids",
    "class_name",
];

/// What the sessions of a series are (k-collective-plan), given to each like its teaching context.
pub const WHAT: [&str; 7] = [
    "kind",
    "meeting_type",
    "audience",
    "target_situation_ids",
    "target_stages",
    "max_participants",
    "theme_id",
];

/// The fields a series gives to every session it generates.
pub(crate) fn given() -> impl Iterator<Item = &'static str> {
    CONTEXT.into_iter().chain(WHAT)
}

/// Refuses a key outside [`given`] (the server's body is closed; this keeps the module's own
/// promise for a series, whose context every generated occurrence takes).
pub(crate) fn check_context(context: &Record) -> PortResult<()> {
    let bad: Vec<Reason> = context
        .keys()
        .filter(|k| !given().any(|f| f == k.as_str()))
        .map(|k| Reason::new("field.unknown").with("field", k.as_str()))
        .collect();
    match Reason::gather(bad) {
        Some(r) => Err(PortError::Invalid(r)),
        None => Ok(()),
    }
}

/// Refuses a detail name outside the list (the server's body is closed; this keeps the module's own promise).
pub(crate) fn check_details(details: &Record, create: bool) -> PortResult<()> {
    let bad: Vec<Reason> = details
        .keys()
        .filter(|k| {
            let k = k.as_str();
            !(DETAILS.contains(&k) || (create && (k == "meeting_type" || CONTEXT.contains(&k))))
        })
        .map(|k| Reason::new("field.unknown").with("field", k.as_str()))
        .collect();
    match Reason::gather(bad) {
        Some(r) => Err(PortError::Invalid(r)),
        None => Ok(()),
    }
}

/// G51: the kinds and meeting types whose occurrences someone organises (a pack's list).
const ORGANISED: ConfigKey = ConfigKey("occurrence.organiser_required_for");

/// Does a new occurrence of this kind and meeting type need an organiser? Its kind or its meeting type is listed.
pub(crate) async fn needs_organiser<S: Settings>(
    settings: &S,
    ctx: &RequestCtx,
    kind: Option<&str>,
    details: &Record,
) -> PortResult<bool> {
    let v = settings.setting(ctx, ORGANISED).await?;
    let listed = v
        .as_array()
        .ok_or_else(|| PortError::Internal(format!("{} is not a list", ORGANISED.0)))?;
    let meeting = match details.get("meeting_type") {
        Some(Value::Text(t)) => Some(t.as_str()),
        _ => None,
    };
    Ok([kind, meeting]
        .into_iter()
        .flatten()
        .any(|x| listed.iter().any(|l| l.as_str() == Some(x))))
}

/// The field naming an occurrence's or a series' pair: its reference target is the entity whose delivery mode the
/// occurrence takes (G60).
pub const PAIR_FIELD: &str = "engagement_id";

/// The table of the pairs `b` refers to (its [`PAIR_FIELD`]'s reference), if it has one.
pub fn pair_table(manifest: &Manifest, b: &Blueprint) -> Option<String> {
    let target = b.field(PAIR_FIELD)?.ref_to.as_deref()?;
    Some(manifest.blueprint(target)?.table.clone())
}

/// G60: the delivery mode of a new occurrence or series. With a pair, the pair's (read with the caller's rights: an
/// unseen or unknown pair is not found); a different mode asked is refused. Without one, the mode asked, if any
/// (none: the blueprint's default).
pub(crate) async fn delivery_mode<R: Records>(
    records: &R,
    ctx: &RequestCtx,
    pairs: Option<&str>,
    pair: Option<Uuid>,
    asked: Option<String>,
) -> PortResult<Option<String>> {
    let Some(p) = pair else {
        return Ok(asked);
    };
    let table =
        pairs.ok_or_else(|| PortError::Internal(format!("{PAIR_FIELD} names no entity")))?;
    let row = records.get(ctx, table, RecordId(p)).await?;
    let mode = read::text(&row, "delivery_mode")?;
    match asked {
        Some(a) if a != mode => Err(PortError::Invalid(
            Reason::new("occurrence.delivery_mode_mismatch")
                .with("field", "delivery_mode")
                .with("pair_mode", mode.as_str()),
        )),
        _ => Ok(Some(mode)),
    }
}

/// The participation role of an organiser (G51).
pub const ORGANISER: &str = "organiser";

/// A participation of `party` with `role` in occurrence `occurrence` (its site and provider copied, a1-4).
pub(crate) fn participation(
    occurrence: Uuid,
    site: Uuid,
    provider: Uuid,
    party: Uuid,
    role: &str,
) -> Write {
    Write::Create {
        entity: crate::derived::PARTICIPATIONS.into(),
        fields: Record::from([
            ("occurrence_id".to_string(), Value::Uuid(occurrence)),
            ("site_id".to_string(), Value::Uuid(site)),
            ("party_id".to_string(), Value::Uuid(party)),
            ("role".to_string(), Value::Text(role.into())),
            ("provider_id".to_string(), Value::Uuid(provider)),
        ]),
    }
}

/// Fields that may change. `None` leaves a field as it is.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct OccurrencePatch {
    pub status: Option<String>,
    pub title: Option<String>,
    pub starts_at: Option<DateTime<Utc>>,
    pub ends_at: Option<DateTime<Utc>>,
    pub substitute_id: Option<Option<Uuid>>,
    /// The version the patch was computed from (required by the kernel: `record.version_required`, then
    /// `record.stale` when another write came in between).
    pub version: Option<i64>,
}

pub struct Occurrences<R, V, S> {
    records: R,
    video: V,
    settings: S,
    blueprint: Arc<Blueprint>,
    /// Who reads the holidays.
    calendar: holidays::Reader,
    /// A preview (`?dry_run=true`): the same unit of work with every check, rolled back (`Records::dry_run`).
    run: Run,
    /// The roster's commands ([`participants::Roster`]); a host that changes no roster leaves them out.
    roster: Option<participants::Roster>,
    /// The pairs' table ([`pair_table`]): where a new occurrence's delivery mode comes from (G60).
    pairs: Option<String>,
    /// Where a tutor's commitment dates are read; a host that names no person record bounds nothing.
    people: Option<commitment::People>,
    /// Whether a video provider opens rooms: without one, a session held by video is planned without its room (the
    /// join then offers none), never refused.
    rooms: bool,
}

/// How a module write ends: committed, or run with every check and rolled back (a preview). A preview gives the
/// answer the write would give, refusals included (a conflict lists the clashes the caller may see and counts the
/// others, exactly as the write does), and writes, plans and sends nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Run {
    #[default]
    Commit,
    Preview,
}

impl Run {
    pub fn preview(dry_run: bool) -> Self {
        if dry_run { Run::Preview } else { Run::Commit }
    }

    /// Runs `writes` as one unit of work, or previews them.
    pub(crate) async fn writes<R: Records>(
        self,
        records: &R,
        ctx: &RequestCtx,
        writes: Vec<Write>,
    ) -> PortResult<Vec<Record>> {
        match self {
            Run::Commit => records.batch(ctx, writes).await,
            Run::Preview => records.dry_run(ctx, writes).await,
        }
    }
}

impl<R: Records, V: VideoRooms, S: Settings> Occurrences<R, V, S> {
    /// `blueprint` is the pack's occurrence blueprint (states come from its lifecycle).
    pub fn new(
        records: R,
        video: V,
        settings: S,
        blueprint: Arc<Blueprint>,
        calendar: holidays::Reader,
    ) -> Self {
        Self {
            records,
            video,
            settings,
            blueprint,
            calendar,
            run: Run::Commit,
            pairs: None,
            people: None,
            roster: None,
            rooms: true,
        }
    }

    /// The commands that change who is on a session, and the records of the people put on one.
    pub fn with_roster(mut self, manifest: &Manifest) -> PortResult<Self> {
        self.roster = Some(participants::Roster::of(manifest)?);
        self.with_commitments(manifest)
    }

    /// The same module planning by the records of the people: their commitment dates and their modes.
    pub fn with_commitments(mut self, manifest: &Manifest) -> PortResult<Self> {
        self.people = Some(commitment::People::of(manifest)?);
        Ok(self)
    }

    /// Refuses a session at `at` outside the commitment of its tutor or its pair, on its day in the site's zone.
    async fn within(
        &self,
        ctx: &RequestCtx,
        whose: commitment::Whose,
        at: DateTime<Utc>,
    ) -> PortResult<()> {
        let Some(people) = &self.people else {
            return Ok(());
        };
        let zone = settings::text_at(&self.settings, ctx, TENANT_ZONE, whose.site).await?;
        let day = recurrence::local(at, recurrence::zone(&zone)?).date();
        let with = (&self.records, &self.settings);
        people.check(with, ctx, whose, &BTreeSet::from([day])).await
    }

    /// [`open::in_mode`] over the records of [`Self::people`].
    pub(crate) async fn in_mode(
        &self,
        ctx: &RequestCtx,
        of: (&str, &str),
        named: &[(&str, Uuid)],
    ) -> PortResult<()> {
        match &self.people {
            Some(p) => open::in_mode(p, (&self.records, &self.settings), ctx, of, named).await,
            None => Ok(()),
        }
    }

    /// The same module, with a video provider that opens rooms or without one.
    pub fn with_rooms(self, rooms: bool) -> Self {
        Self { rooms, ..self }
    }

    /// The same module reading pairs from `pairs` ([`pair_table`]).
    pub fn with_pairs(self, pairs: Option<String>) -> Self {
        Self { pairs, ..self }
    }

    /// The same module with its writes previewed (or committed).
    pub fn with_run(self, run: Run) -> Self {
        Self { run, ..self }
    }

    /// Occurrences starting before `before`, latest first. Only what the caller may see is returned.
    pub async fn list(
        &self,
        ctx: &RequestCtx,
        before: DateTime<Utc>,
        limit: u32,
    ) -> PortResult<Vec<Occurrence>> {
        Ok(self
            .list_rows(ctx, before, limit)
            .await?
            .into_iter()
            .map(|(o, _)| o)
            .collect())
    }

    /// [`Occurrences::list`] with each stored row (for the kernel's row flags).
    pub async fn list_rows(
        &self,
        ctx: &RequestCtx,
        before: DateTime<Utc>,
        limit: u32,
    ) -> PortResult<Vec<(Occurrence, Record)>> {
        let q = ListQuery::default()
            .filter("starts_at", Op::Lt, Value::Time(before))
            .order("starts_at", Dir::Desc)
            .limit(limit.max(1));
        self.records
            .list(ctx, ENTITY, q)
            .await?
            .into_iter()
            .map(|r| Ok((Occurrence::from_record(&r)?, r)))
            .collect()
    }

    pub async fn detail(&self, ctx: &RequestCtx, id: RecordId) -> PortResult<Occurrence> {
        Occurrence::from_record(&self.records.get(ctx, ENTITY, id).await?)
    }

    pub async fn create(&self, ctx: &RequestCtx, mut new: NewOccurrence) -> PortResult<Occurrence> {
        check_title(&self.settings, ctx, &new.title).await?;
        check_details(&new.more.details, true)?;
        if new.more.organisers.is_empty()
            && needs_organiser(&self.settings, ctx, new.kind.as_deref(), &new.more.details).await?
        {
            return Err(PortError::Invalid(
                Reason::new("occurrence.organiser_required").with("field", "organisers"),
            ));
        }
        let mode = delivery_mode(
            &self.records,
            ctx,
            self.pairs.as_deref(),
            new.more.engagement_id,
            new.more.delivery_mode.clone(),
        )
        .await?;
        // Checked before a video room is opened; the kernel checks the same blueprint rule on the stored row.
        check_window(new.starts_at, new.ends_at)?;
        self.check_entry(ctx, &new).await?;
        let whose = commitment::Whose {
            site: new.site_id,
            tutor: new.provider_id,
            pair: new.more.engagement_id,
        };
        let (r, s, b) = (&self.records, &self.settings, &self.blueprint);
        let or_default = |v: Option<&String>, field| {
            (v.cloned().or_else(|| default_text(b, field))).unwrap_or_default()
        };
        let kind = or_default(new.kind.as_ref(), "kind");
        let held = or_default(mode.as_ref(), "delivery_mode");
        let named = [
            ("provider_id", Some(new.provider_id)),
            ("substitute_id", new.substitute_id),
            ("beneficiary_id", new.beneficiary_id),
        ];
        let named: Vec<_> = named
            .into_iter()
            .filter_map(|(f, id)| Some((f, id?)))
            .chain(new.more.organisers.iter().map(|o| ("organisers", *o)))
            .collect();
        let outside = async {
            open::check(r, s, self.calendar, ctx, (new.site_id, &kind)).await?;
            self.in_mode(ctx, (&kind, &held), &named).await?;
            self.within(ctx, whose, new.starts_at).await
        }
        .await;
        let id = |v: Option<Uuid>| v.map_or(Value::Null, Value::Uuid);
        let mut session = new.more.details.clone();
        session.insert("site_id".into(), Value::Uuid(new.site_id));
        session.insert("beneficiary_id".into(), id(new.beneficiary_id));
        session.insert("classroom_id".into(), id(new.classroom_id));
        session.insert("parent_id".into(), id(new.parent_id));
        seats::check_session(r, s, ctx, b, &session, None).await?;
        // One holiday rule for one-offs and series: the site's closed days and holidays (`holidays`), in the
        // site's zone.
        let mut closed = None;
        if !new.allow_closed_day {
            let zone = settings::text_at(&self.settings, ctx, TENANT_ZONE, new.site_id).await?;
            let day = recurrence::local(new.starts_at, recurrence::zone(&zone)?).date();
            let (at, of) = (new.site_id, (day, day));
            closed = match holidays::closed_days(r, s, self.calendar, ctx, at, of).await {
                Ok(days) => days.contains(&day).then(|| {
                    PortError::Refused(
                        Reason::new("occurrence.closed_day").with("day", day.to_string()),
                    )
                }),
                Err(e) => Some(e),
            };
        }
        let id = Uuid::now_v7();
        let data = serde_json::json!({});
        let mut r = Record::new();
        r.insert("id".into(), Value::Uuid(id));
        r.insert("site_id".into(), Value::Uuid(new.site_id));
        r.insert("provider_id".into(), Value::Uuid(new.provider_id));
        r.insert(
            "beneficiary_id".into(),
            new.beneficiary_id.map_or(Value::Null, Value::Uuid),
        );
        r.insert(
            "substitute_id".into(),
            new.substitute_id.map_or(Value::Null, Value::Uuid),
        );
        if let Some(room) = new.classroom_id {
            r.insert("classroom_id".into(), Value::Uuid(room));
        }
        r.insert("title".into(), Value::Text(new.title));
        r.insert("starts_at".into(), Value::Time(new.starts_at));
        r.insert("ends_at".into(), Value::Time(new.ends_at));
        r.insert("data".into(), Value::Json(data));
        r.insert(
            "closed_day_allowed".into(),
            Value::Bool(new.allow_closed_day),
        );
        if let Some(k) = new.kind {
            r.insert("kind".into(), Value::Text(k));
        }
        if let Some(p) = new.parent_id {
            r.insert("parent_id".into(), Value::Uuid(p));
        }
        r.extend(new.more.details.clone());
        if let Some(e) = new.more.engagement_id {
            r.insert(PAIR_FIELD.into(), Value::Uuid(e));
        }
        if let Some(m) = &mode {
            r.insert("delivery_mode".into(), Value::Text(m.clone()));
        }
        // The occurrence and its organisers are one unit of work.
        let mut writes = vec![Write::Create {
            entity: ENTITY.into(),
            fields: r,
        }];
        // In one order: every row locks its person, so events with the same people never wait in a circle.
        new.more.organisers.sort_unstable();
        let mut seen = BTreeSet::new();
        for party in new.more.organisers.iter().filter(|p| seen.insert(**p)) {
            writes.push(participation(
                id,
                new.site_id,
                new.provider_id,
                *party,
                ORGANISER,
            ));
        }
        // Told only to whoever may plan there: the settings read are the school's own and the calendar sees every school, so
        // neither refusal may tell a hidden school from an unknown one.
        if let Some(why) = outside.err().or(closed) {
            self.records.dry_run(ctx, writes).await?;
            return Err(why);
        }
        // A preview opens no room: the capability is an outside effect a rollback cannot undo. Opened before the
        // create, so an adapter that cannot open one refuses the occurrence.
        let held_by_video = self.rooms && by_video(&self.settings, ctx, mode.as_deref()).await?;
        let room = if (new.online || held_by_video) && self.run == Run::Commit {
            let opened = self
                .video
                .open_room(
                    ctx,
                    RoomRequest {
                        occurrence: RecordId(id),
                        starts_at: new.starts_at,
                        ends_at: new.ends_at,
                    },
                )
                .await;
            match opened {
                Ok(room) => Some(room),
                // A session held by video has its call from its first join all the same (`Derivation::call_link`,
                // the join opens its room): a video server that does not answer now does not stop the planning.
                Err(_) if held_by_video && !new.online => None,
                Err(e) => return Err(e),
            }
        } else {
            None
        };
        let created = match (self.run, writes.len()) {
            (Run::Commit, 1) => {
                let Some(Write::Create { fields, .. }) = writes.pop() else {
                    unreachable!("one create")
                };
                self.records.create(ctx, ENTITY, fields).await
            }
            _ => self
                .run
                .writes(&self.records, ctx, writes)
                .await
                .and_then(|v| v.into_iter().next().ok_or(PortError::NotFound)),
        };
        let rec = match created {
            Ok(rec) => rec,
            Err(e) => {
                // Do not leave a room behind for an occurrence that was refused.
                if let Some(room) = &room {
                    let _ = self.video.close_room(ctx, &room.room_id).await;
                }
                return Err(e);
            }
        };
        if let Some(room) = room {
            // The link is a record of its own, created as the flow principal, the only one that may see it (G11).
            // If that write fails, the room is closed and the occurrence stays without one.
            let mut fields = Record::new();
            fields.insert("id".into(), Value::Uuid(Uuid::now_v7()));
            fields.insert("occurrence_id".into(), Value::Uuid(id));
            fields.insert("room_id".into(), Value::Text(room.room_id.clone()));
            fields.insert("join_url".into(), Value::Text(room.join_url));
            if let Err(e) = self.records.create(&flow(ctx), ROOMS, fields).await {
                let _ = self.video.close_room(ctx, &room.room_id).await;
                return Err(e);
            }
        }
        Occurrence::from_record(&rec)
    }

    /// A session is entered after the fact back to `occurrence.entry_back_days` at its site: from the start of the
    /// local day that many days before today (0: today). A series only plans ahead, so this is a one-off's.
    async fn check_entry(&self, ctx: &RequestCtx, new: &NewOccurrence) -> PortResult<()> {
        if new.starts_at >= new.now {
            return Ok(());
        }
        let days = settings::int_at(&self.settings, ctx, ENTRY_BACK_DAYS, new.site_id).await?;
        let zone = settings::text_at(&self.settings, ctx, TENANT_ZONE, new.site_id).await?;
        let tz = recurrence::zone(&zone)?;
        let first = recurrence::local(new.now, tz).date() - chrono::TimeDelta::days(days.max(0));
        if new.starts_at >= recurrence::day_start(first, tz) {
            return Ok(());
        }
        Err(PortError::Refused(
            Reason::new("occurrence.entered_too_late").with("earliest", first.to_string()),
        ))
    }

    pub async fn update(
        &self,
        ctx: &RequestCtx,
        id: RecordId,
        patch: OccurrencePatch,
    ) -> PortResult<Occurrence> {
        let mut r = Record::new();
        if let Some(s) = patch.status {
            let known = self
                .blueprint
                .lifecycle
                .as_ref()
                .is_some_and(|l| l.has_state(&s));
            if !known {
                return Err(PortError::Invalid(
                    Reason::new("occurrence.unknown_status").with("status", s),
                ));
            }
            r.insert("status".into(), Value::Text(s));
        }
        if let Some(t) = patch.title {
            check_title(&self.settings, ctx, &t).await?;
            r.insert("title".into(), Value::Text(t));
        }
        // The window rule (end after start) is the blueprint's record rule, checked by the kernel on the row as
        // written for every writer; the module no longer reads the record to check it.
        if let Some(s) = patch.starts_at {
            r.insert("starts_at".into(), Value::Time(s));
        }
        if let Some(e) = patch.ends_at {
            r.insert("ends_at".into(), Value::Time(e));
        }
        if let Some(sub) = patch.substitute_id {
            r.insert("substitute_id".into(), sub.map_or(Value::Null, Value::Uuid));
        }
        if r.is_empty() {
            return Err(PortError::invalid("record.nothing_to_change"));
        }
        if let Some(v) = patch.version {
            r.insert(manifest::VERSION.into(), Value::Int(v));
        }
        let write = |fields: &Record| Write::Update {
            entity: ENTITY.into(),
            id,
            fields: fields.clone(),
        };
        if let Some(Some(who)) = patch.substitute_id {
            let o = self.records.get(ctx, ENTITY, id).await?;
            let (kind, mode) = (read::text(&o, "kind")?, read::text(&o, "delivery_mode")?);
            let who = [("substitute_id", who)];
            // Told only to whoever may change the session.
            if let Err(why) = self.in_mode(ctx, (&kind, &mode), &who).await {
                self.records.dry_run(ctx, vec![write(&r)]).await?;
                return Err(why);
            }
        }
        if self.run == Run::Preview {
            let out = self.run.writes(&self.records, ctx, vec![write(&r)]).await?;
            return Occurrence::from_record(out.first().ok_or(PortError::NotFound)?);
        }
        Occurrence::from_record(&self.records.update(ctx, ENTITY, id, r).await?)
    }
}

pub(crate) async fn check_title<S: Settings>(s: &S, ctx: &RequestCtx, t: &str) -> PortResult<()> {
    let max = settings::int(s, ctx, TITLE_MAX_LENGTH).await?;
    if t.trim().is_empty() || i64::try_from(t.len()).map_or(true, |n| n > max) {
        return Err(PortError::Invalid(
            Reason::new("record.title_length")
                .with("min", 1)
                .with("max", max),
        ));
    }
    Ok(())
}

pub(crate) fn check_window(s: DateTime<Utc>, e: DateTime<Utc>) -> PortResult<()> {
    if e <= s {
        return Err(PortError::invalid("occurrence.ends_before_start"));
    }
    Ok(())
}

/// Occurrences of one series, any status (regeneration and edits need the cancelled ones too).
pub(crate) async fn of_series<R: Records, S: Settings>(
    records: &R,
    settings: &S,
    ctx: &RequestCtx,
    series: Uuid,
) -> PortResult<Vec<Occurrence>> {
    let max = settings::int(settings, ctx, SERIES_READ_MAX).await?;
    let q = ListQuery::default()
        .filter("series_id", Op::Eq, Value::Uuid(series))
        .order("starts_at", Dir::Asc)
        .limit(u32::try_from(max).unwrap_or(u32::MAX));
    records
        .list(ctx, ENTITY, q)
        .await?
        .iter()
        .map(Occurrence::from_record)
        .collect()
}

/// The text a new record holds in `field` when nobody gives one.
pub(crate) fn default_text(b: &Blueprint, field: &str) -> Option<String> {
    Some(b.field(field)?.default.as_ref()?.as_str()?.to_string())
}

/// A setting that lists texts.
pub(crate) async fn texts<S: Settings>(
    s: &S,
    ctx: &RequestCtx,
    key: ConfigKey,
) -> PortResult<Vec<String>> {
    serde_json::from_value(s.setting(ctx, key).await?)
        .map_err(|_| PortError::Internal(format!("config {}: not a list of texts", key.0)))
}

#[cfg(test)]
mod tests;
