//! Series: a recurring set of occurrences (RFC 5545 rule set: a rule, more rules each from its own first day,
//! explicit dates; IANA zone, exceptions), bounded by its period (ADR 021) and its own last day (`until_on`, a
//! provider commitment's end; a later date extends the series). Closed days of the site's calendar (config
//! `calendar.closed_days`, inherited down the org tree) and of the period are skipped unless the series allows
//! them. Each generated occurrence gets the series' roster of participants. Regeneration is keyed by (series id, original start), unique in the database, so it only ever adds
//! the missing future occurrences, under concurrent saves too. Edits apply to this one, this and following (the
//! series is split; following occurrences keep their ids and move to the new series), or all.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use chrono::{DateTime, Datelike, NaiveDate, NaiveTime, TimeDelta, Utc};
use kernel_api::{
    Clock, ConfigKey, Dir, ListQuery, PortError, PortResult, Reason, Record, RecordId, Records,
    RequestCtx, Settings, Uuid, Value, Write, read, settings,
};
use manifest::Manifest;

use crate::periods::{Period, Periods};
use crate::recurrence::{self, Expansion, ShortMonth};
use crate::{Occurrence, check_title, of_series, seats};

pub const ENTITY: &str = "series";
pub const BLUEPRINT: &str = "series";
const MAX_OCCURRENCES: ConfigKey = ConfigKey("series.max_occurrences");
const SHORT_MONTH: ConfigKey = ConfigKey("series.monthly_short_month");
const FREQUENCIES: ConfigKey = ConfigKey("series.frequencies");
const TENANT_ZONE: ConfigKey = ConfigKey("tenant.time_zone");
const CLOSED_DAY_POLICY: ConfigKey = ConfigKey("series.closed_day_policy");
const RETRO_DAYS: ConfigKey = ConfigKey("series.retro_edit_days");
const GROUP_KINDS: ConfigKey = ConfigKey("series.group_kinds");

/// One more rule of a series' set. RFC 5545 runs every rule of a set from one DTSTART; here each extra rule runs
/// from its own first local day at the series' local time, so A/B weeks are two weekly rules a week apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtraRule {
    /// `FREQ=...;...` (RFC 5545, without DTSTART).
    pub rrule: String,
    pub starts_on: NaiveDate,
}

/// What a series does on a closed day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClosedDays {
    Skip,
    Allow,
}

impl ClosedDays {
    pub fn parse(s: &str) -> PortResult<Self> {
        match s {
            "skip" => Ok(ClosedDays::Skip),
            "allow" => Ok(ClosedDays::Allow),
            _ => Err(PortError::Invalid(
                Reason::new("series.closed_day_policy_unknown").with("policy", s),
            )),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            ClosedDays::Skip => "skip",
            ClosedDays::Allow => "allow",
        }
    }
}

/// A participant every generated occurrence of a series gets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RosterEntry {
    pub party_id: Uuid,
    pub role: String,
}

/// The optional parts of a new series.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SeriesOptions {
    /// The room every occurrence takes (a classroom).
    pub classroom_id: Option<Uuid>,
    pub rules: Vec<ExtraRule>,
    pub rdates: BTreeSet<NaiveDate>,
    /// `None`: the site's `series.closed_day_policy`.
    pub closed_days: Option<ClosedDays>,
    /// Last local day the series may run.
    pub until_on: Option<NaiveDate>,
    pub roster: Vec<RosterEntry>,
    /// The pair it serves (G60): its delivery mode is the pair's.
    pub engagement_id: Option<Uuid>,
    /// `in_person` or `remote` without a pair (default in person); with one, it must be the pair's.
    pub delivery_mode: Option<String>,
    /// What its sessions are and their teaching context (fields of [`crate::given`], as the kernel takes them), given to
    /// every occurrence.
    pub context: Record,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Series {
    pub id: RecordId,
    pub site_id: Uuid,
    pub provider_id: Uuid,
    pub beneficiary_id: Option<Uuid>,
    pub period_id: Uuid,
    pub title: String,
    pub status: String,
    pub starts_at: DateTime<Utc>,
    pub time_zone: String,
    pub rrule: String,
    pub duration_minutes: i64,
    pub exdates: BTreeSet<DateTime<Utc>>,
    pub horizon_end: DateTime<Utc>,
    pub split_from: Option<Uuid>,
    /// The room every occurrence takes.
    pub classroom_id: Option<Uuid>,
    pub rules: Vec<ExtraRule>,
    pub rdates: BTreeSet<NaiveDate>,
    pub closed_days: ClosedDays,
    pub until_on: Option<NaiveDate>,
    pub roster: Vec<RosterEntry>,
    /// The pair it serves and its delivery mode, fixed at creation and given to every occurrence (G60); no mode:
    /// the blueprints' default, for the series and its occurrences.
    pub engagement_id: Option<Uuid>,
    pub delivery_mode: Option<String>,
    /// What its sessions are and their teaching context (G-PCB-4): the set fields of [`crate::given`], given to every occurrence it generates.
    pub context: Record,
    /// The kernel's version of the row (GT13).
    pub version: i64,
}

fn json_list(r: &Record, f: &str) -> PortResult<Vec<serde_json::Value>> {
    Ok(match r.get(f) {
        None | Some(Value::Null) => vec![],
        _ => read::json(r, f)?.as_array().cloned().unwrap_or_default(),
    })
}

impl Series {
    pub fn from_record(r: &Record) -> PortResult<Self> {
        let exdates = read::json(r, "exdates")?
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|d| {
                        d.as_str()
                            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                    })
                    .map(|d| d.with_timezone(&Utc))
                    .collect()
            })
            .unwrap_or_default();
        Ok(Self {
            id: RecordId(read::uuid(r, "id")?),
            site_id: read::uuid(r, "site_id")?,
            provider_id: read::uuid(r, "provider_id")?,
            beneficiary_id: read::opt_uuid(r, "beneficiary_id")?,
            period_id: read::uuid(r, "period_id")?,
            title: read::text(r, "title")?,
            status: read::text(r, "status")?,
            starts_at: read::time(r, "starts_at")?,
            time_zone: read::text(r, "time_zone")?,
            rrule: read::text(r, "rrule")?,
            duration_minutes: read::int(r, "duration_minutes")?,
            exdates,
            horizon_end: read::time(r, "horizon_end")?,
            split_from: read::opt_uuid(r, "split_from")?,
            classroom_id: read::opt_uuid(r, "classroom_id")?,
            engagement_id: read::opt_uuid(r, crate::PAIR_FIELD)?,
            delivery_mode: read::opt_text(r, "delivery_mode")?,
            context: crate::given()
                .filter_map(|f| match r.get(f) {
                    None | Some(Value::Null) => None,
                    Some(v) => Some((f.to_string(), v.clone())),
                })
                .collect(),
            rules: json_list(r, "rules")?
                .iter()
                .filter_map(|x| {
                    Some(ExtraRule {
                        rrule: x.get("rrule")?.as_str()?.to_string(),
                        starts_on: x.get("starts_on")?.as_str()?.parse().ok()?,
                    })
                })
                .collect(),
            rdates: json_list(r, "rdates")?
                .iter()
                .filter_map(|d| d.as_str().and_then(|s| s.parse().ok()))
                .collect(),
            closed_days: match r.get("closed_day_policy") {
                Some(Value::Text(t)) => ClosedDays::parse(t)?,
                _ => ClosedDays::Skip,
            },
            until_on: match r.get("until_on") {
                None | Some(Value::Null) => None,
                _ => Some(read::date(r, "until_on")?),
            },
            roster: json_list(r, "roster")?
                .iter()
                .filter_map(|x| {
                    Some(RosterEntry {
                        party_id: x.get("party_id")?.as_str()?.parse().ok()?,
                        role: x.get("role")?.as_str()?.to_string(),
                    })
                })
                .collect(),
            version: read::int(r, manifest::VERSION)?,
        })
    }

    /// The first instant after `until_on`, in the series' zone.
    /// The start of the local day after `until_on`, in the series' zone (gap-tolerant: never refused).
    /// A day beyond year 9999 is read as that year's end: the calendar's own last day has no day after it.
    fn until_end(&self, tz: chrono_tz::Tz) -> Option<DateTime<Utc>> {
        let last = NaiveDate::from_ymd_opt(9999, 12, 30).unwrap_or_default();
        self.until_on
            .map(|d| recurrence::day_start(d.min(last) + TimeDelta::days(1), tz))
    }
}

fn rules_json(v: &[ExtraRule]) -> Value {
    Value::Json(serde_json::Value::Array(
        v.iter()
            .map(|r| serde_json::json!({"rrule": r.rrule, "starts_on": r.starts_on.to_string()}))
            .collect(),
    ))
}

fn dates_json<'a>(v: impl IntoIterator<Item = &'a NaiveDate>) -> Value {
    Value::Json(serde_json::Value::Array(
        v.into_iter()
            .map(|d| serde_json::Value::String(d.to_string()))
            .collect(),
    ))
}

fn roster_json(v: &[RosterEntry]) -> Value {
    Value::Json(serde_json::Value::Array(
        v.iter()
            .map(|r| serde_json::json!({"party_id": r.party_id.to_string(), "role": r.role}))
            .collect(),
    ))
}

/// Starts of a series' whole set before `horizon_end`, oldest first, at most `max`: the rule, each extra rule
/// from its own first day and each explicit date, at the series' local time, minus exceptions and `closed` (local
/// dates), and never before the series' first local day (the part after a split owns the days from its anchor).
fn set_starts(
    s: &Series,
    short: ShortMonth,
    horizon_end: DateTime<Utc>,
    closed: &BTreeSet<NaiveDate>,
    max: usize,
) -> PortResult<Vec<DateTime<Utc>>> {
    let tz = recurrence::zone(&s.time_zone)?;
    let local = recurrence::local(s.starts_at, tz);
    // Wall starts: no conversion to an instant here, so a start on a DST change day is the gap policy's to place.
    let mut parts = vec![(local, s.rrule.as_str())];
    for r in &s.rules {
        parts.push((r.starts_on.and_time(local.time()), r.rrule.as_str()));
    }
    let mut all = BTreeSet::new();
    for (start, text) in parts {
        let rule = recurrence::normalise(text, start.day(), short)?;
        all.extend(recurrence::expand(&Expansion {
            start,
            tz,
            rule: &rule,
            horizon_end,
            exdates: &s.exdates,
            closed_days: closed,
            max,
        })?);
    }
    for d in &s.rdates {
        let st = recurrence::wall_instant(*d, local.time(), tz);
        if st < horizon_end && !s.exdates.contains(&st) && !closed.contains(d) {
            all.insert(st);
        }
    }
    Ok(all
        .into_iter()
        .filter(|st| recurrence::local(*st, tz).date() >= local.date())
        .take(max)
        .collect())
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewSeries {
    pub site_id: Uuid,
    pub provider_id: Uuid,
    pub beneficiary_id: Option<Uuid>,
    pub period_id: Uuid,
    pub title: String,
    /// First occurrence, as an instant: the device's own zone does not matter. Its wall time in `time_zone` is
    /// the series' local time.
    pub starts_at: DateTime<Utc>,
    /// IANA zone of the series; the tenant's zone when absent.
    pub time_zone: Option<String>,
    /// `FREQ=...;...` (RFC 5545, without DTSTART).
    pub rrule: String,
    pub duration_minutes: i64,
    pub options: SeriesOptions,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditScope {
    This,
    Following,
    All,
}

/// What the caller may write for a series edit from one occurrence row, as the kernel's own row flags say (each one
/// read only as the caller sees the record: a series the caller may not see is one they may not edit).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EditRights {
    /// The occurrence's `edit` flag.
    pub occurrence: bool,
    /// The series' `edit` flag (false when the caller does not see the series).
    pub series: bool,
    /// The caller may create a series (a split from "this and following" makes one).
    pub split: bool,
}

/// The scopes of the series edit the caller may use on `o` (row flag `can["occurrences.edit"]`), mirroring the
/// edit's own refusals: none outside a series (`series.not_in_series`); "this" while the occurrence may be edited
/// and starts after the retro floor (`series.edit_past`); "this and following" for a future occurrence when the
/// series may be edited and split; "all" when the series and this occurrence may be edited (no scope on a row the
/// caller may not edit). Checks the write makes on other records
/// (each following occurrence, lifecycles, conflicts) stay with the write: a flag may be on where the write is
/// refused, never off where it would succeed on these grounds.
pub fn edit_scopes(
    o: &Occurrence,
    rights: EditRights,
    now: DateTime<Utc>,
    floor: Option<DateTime<Utc>>,
) -> Vec<EditScope> {
    if o.series_id.is_none() || o.original_start.is_none() {
        return vec![];
    }
    let mut out = vec![];
    if rights.occurrence && floor.is_some_and(|f| o.starts_at > f) {
        out.push(EditScope::This);
    }
    if rights.occurrence && rights.series && rights.split && o.starts_at > now {
        out.push(EditScope::Following);
    }
    if rights.occurrence && rights.series {
        out.push(EditScope::All);
    }
    out
}

impl EditScope {
    pub fn as_str(self) -> &'static str {
        match self {
            EditScope::This => "this",
            EditScope::Following => "following",
            EditScope::All => "all",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "this" => EditScope::This,
            "following" => EditScope::Following,
            "all" => EditScope::All,
            _ => return None,
        })
    }
}

/// What an edit changes. Times are wall times in the series' zone.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SeriesChange {
    pub local_time: Option<NaiveTime>,
    /// "This" only: move to another day.
    pub date: Option<NaiveDate>,
    pub duration_minutes: Option<i64>,
    pub title: Option<String>,
    /// "This" only: cancel the occurrence with these inputs (the blueprint's `cancel` command declares them). It
    /// stays, with its key, so regeneration never brings it back.
    pub cancel: Option<Record>,
    /// The move command's inputs other than the slot (a reason, say), for each occurrence with children (a joint
    /// session) whose slot the edit changes: such an occurrence is moved by the bound move command, whose cascade
    /// moves its children with their guards, trail and messages, instead of having its times copied to them.
    /// Without them that move is refused with the command's own `command.input_required`.
    pub moved: Option<Record>,
    /// "This" only: back-office details of the occurrence ([`crate::DETAILS`], D12). Alone, they are written to the
    /// occurrence as they are, series or one-off, its slot and its `overridden` untouched.
    pub details: Record,
}

pub struct Planner<R, S> {
    pub(crate) records: R,
    pub(crate) settings: S,
    clock: Arc<dyn Clock>,
    pub(crate) manifest: &'static Manifest,
    /// Who reads the holidays.
    calendar: crate::holidays::Reader,
    /// The command bound to the module's `void_one` slot ("this" cancellations).
    void_one: crate::Bound,
    /// The command bound to the module's `move_one` slot (an occurrence with children changing slot).
    move_one: crate::Bound,
    /// Committed, or previewed (`?dry_run=true`): the same unit of work, rolled back.
    run: crate::Run,
}

/// What a series' occurrences add up to (the recurrence preview a form shows before saving): how many, the first
/// and last start, and the last local day in the series' zone.
#[derive(Debug, Clone, PartialEq)]
pub struct Outline {
    pub count: usize,
    pub first: Option<DateTime<Utc>>,
    pub last: Option<DateTime<Utc>>,
    pub last_on: Option<NaiveDate>,
}

impl Outline {
    pub fn of(occ: &[Occurrence], zone: &str) -> PortResult<Self> {
        let tz = recurrence::zone(zone)?;
        let first = occ.iter().map(|o| o.starts_at).min();
        let last = occ.iter().map(|o| o.starts_at).max();
        Ok(Self {
            count: occ.len(),
            first,
            last,
            last_on: last.map(|l| recurrence::local(l, tz).date()),
        })
    }
}

fn duration(min: i64) -> PortResult<TimeDelta> {
    if !(1..=24 * 60).contains(&min) {
        return Err(PortError::Invalid(
            Reason::new("series.duration_range")
                .with("min", 1)
                .with("max", 24 * 60),
        ));
    }
    Ok(TimeDelta::minutes(min))
}

impl<R: Records, S: Settings> Planner<R, S> {
    /// `manifest` is the tenant's pack (lifecycles, timers and derived instants come from its blueprints).
    pub fn new(
        records: R,
        settings: S,
        clock: Arc<dyn Clock>,
        manifest: &'static Manifest,
        calendar: crate::holidays::Reader,
    ) -> PortResult<Self> {
        manifest
            .blueprint(crate::BLUEPRINT)
            .ok_or_else(|| PortError::Internal("pack has no occurrence blueprint".into()))?;
        Ok(Self {
            records,
            settings,
            clock,
            manifest,
            calendar,
            void_one: crate::bound(manifest, crate::VOID_ONE)?,
            move_one: crate::bound(manifest, crate::MOVE_ONE)?,
            run: crate::Run::Commit,
        })
    }

    /// The same planner with its writes previewed (or committed).
    pub fn with_run(self, run: crate::Run) -> Self {
        Self { run, ..self }
    }

    pub(crate) fn periods(&self) -> Periods<&R, &S> {
        Periods::new(&self.records, &self.settings)
    }

    pub async fn get(&self, ctx: &RequestCtx, id: RecordId) -> PortResult<Series> {
        Series::from_record(&self.records.get(ctx, ENTITY, id).await?)
    }

    pub async fn list(&self, ctx: &RequestCtx, limit: u32) -> PortResult<Vec<Series>> {
        let q = ListQuery::default()
            .order("starts_at", Dir::Desc)
            .limit(limit.max(1));
        self.records
            .list(ctx, ENTITY, q)
            .await?
            .iter()
            .map(Series::from_record)
            .collect()
    }

    /// Creates the series and its occurrences up to the period end. A series starting after the period end is
    /// refused with `series.after_period_end {period_end}`.
    pub async fn create(
        &self,
        ctx: &RequestCtx,
        new: NewSeries,
    ) -> PortResult<(Series, Vec<Occurrence>)> {
        check_title(&self.settings, ctx, &new.title).await?;
        duration(new.duration_minutes)?;
        let zone_name = match new.time_zone {
            Some(z) => z,
            None => settings::text(&self.settings, ctx, TENANT_ZONE).await?,
        };
        recurrence::zone(&zone_name)?;
        let period = self.periods().get(ctx, RecordId(new.period_id)).await?;
        check_period(self.manifest, &period, new.starts_at)?;
        let horizon_end = period.end_instant()?;
        let short = ShortMonth::parse(&settings::text(&self.settings, ctx, SHORT_MONTH).await?);
        let o = new.options;
        crate::check_context(&o.context)?;
        self.check_frequency(ctx, &new.rrule, &o.rules).await?;
        let kind = match o.context.get("kind") {
            Some(Value::Text(k)) => Some(k.as_str()),
            _ => None,
        };
        if !o.roster.iter().any(|r| r.role == crate::ORGANISER)
            && crate::needs_organiser(&self.settings, ctx, kind, &o.context).await?
        {
            return Err(PortError::Invalid(
                Reason::new("occurrence.organiser_required").with("field", "organisers"),
            ));
        }
        let closed_days = match o.closed_days {
            Some(p) => p,
            None => ClosedDays::parse(
                &settings::text_at(&self.settings, ctx, CLOSED_DAY_POLICY, new.site_id).await?,
            )?,
        };
        let draft = Series {
            id: RecordId(Uuid::nil()),
            site_id: new.site_id,
            provider_id: new.provider_id,
            beneficiary_id: new.beneficiary_id,
            period_id: new.period_id,
            title: new.title.clone(),
            status: String::new(),
            starts_at: new.starts_at,
            time_zone: zone_name.clone(),
            rrule: new.rrule.trim().to_string(),
            duration_minutes: new.duration_minutes,
            exdates: BTreeSet::new(),
            horizon_end,
            split_from: None,
            classroom_id: o.classroom_id,
            engagement_id: o.engagement_id,
            delivery_mode: crate::delivery_mode(
                &self.records,
                ctx,
                self.manifest
                    .blueprint(BLUEPRINT)
                    .and_then(|b| crate::pair_table(self.manifest, b))
                    .as_deref(),
                o.engagement_id,
                o.delivery_mode,
            )
            .await?,
            context: o.context,
            rules: o.rules,
            rdates: o.rdates,
            closed_days,
            until_on: o.until_on,
            roster: o.roster,
            version: 0,
        };
        // Every session seats the series' learner and those of its roster.
        let roles = self.seated_roles();
        let seated = draft.roster.iter().filter(|r| roles.contains(&r.role));
        let mut people: BTreeSet<Uuid> = seated.map(|r| r.party_id).collect();
        people.extend(draft.beneficiary_id);
        let people = i64::try_from(people.len()).unwrap_or(i64::MAX);
        let people = people.max(seats::places(&draft.context).unwrap_or(0));
        let at = (draft.site_id, draft.classroom_id);
        seats::check(&self.records, &self.settings, ctx, at, people).await?;
        // Refuse a rule that does not parse, and a set with no date left once its site's and its period's closed
        // days are taken out (`series.no_occurrence`), before anything is stored.
        let horizon = self.horizon(&draft, &period)?;
        let closed = self.closed_days(ctx, &draft, &period, None).await;
        let first = closed.and_then(|c| set_starts(&draft, short, horizon, &c, 1));
        let none = match first {
            Ok(first) => first
                .is_empty()
                .then(|| PortError::refused("series.no_occurrence")),
            Err(e) => Some(e),
        };
        // The series and its occurrences are one unit of work: a refusal of any occurrence (a conflict, step 4)
        // keeps nothing, the series included.
        let draft = Series {
            id: RecordId(Uuid::now_v7()),
            status: self
                .blueprint_series_initial()
                .unwrap_or_default()
                .to_string(),
            ..draft
        };
        let mut writes = vec![Write::Create {
            entity: ENTITY.into(),
            fields: series_record(&draft),
        }];
        // Told only to whoever may plan there, as for one session (`Occurrences::create`).
        if let Some(why) = none {
            self.records.dry_run(ctx, writes).await?;
            return Err(why);
        }
        writes.extend(with_roster(
            &draft,
            self.fresh(ctx, &draft, &BTreeSet::new(), 0).await?,
        ));
        // Told only to whoever may plan there, as for one session (`Occurrences::create`).
        if let Err(why) = self.within(ctx, &draft, &[], &writes).await {
            self.records.dry_run(ctx, writes).await?;
            return Err(why);
        }
        // The series is the row the unit of work stored (or would store, for a preview): one source for both, never
        // a read back, which a caller who may create but not view a series would be refused.
        let (first, occ) = self.commit_all(ctx, writes).await?;
        let s = Series::from_record(first.as_ref().ok_or(PortError::NotFound)?)?;
        Ok((s, occ))
    }

    /// Refuses a repeat the agency does not plan (`series.frequencies`). A series already planned goes on.
    async fn check_frequency(
        &self,
        ctx: &RequestCtx,
        rrule: &str,
        more: &[ExtraRule],
    ) -> PortResult<()> {
        let allowed = crate::texts(&self.settings, ctx, FREQUENCIES).await?;
        for text in [rrule]
            .into_iter()
            .chain(more.iter().map(|r| r.rrule.as_str()))
        {
            // A rule without one, or with one no series takes, is refused where the rule is read.
            if let Some(f) = recurrence::frequency(text)
                && !allowed.contains(&f)
            {
                return Err(PortError::Invalid(
                    Reason::new("series.frequency_not_allowed").with("freq", f),
                ));
            }
        }
        Ok(())
    }

    /// Adds the missing future occurrences (key: series id + original start), up to the horizon and the declared
    /// maximum for the whole series (its earlier parts before splits count too). Moved and cancelled occurrences
    /// keep their key, so they are never duplicated or revived. The additions are one unit of work; when a
    /// concurrent run inserted one of the keys first, the run starts again from the stored state.
    pub async fn regenerate(&self, ctx: &RequestCtx, id: RecordId) -> PortResult<Vec<Occurrence>> {
        let mut attempt = 0;
        loop {
            let s = self.get(ctx, id).await?;
            let occ = of_series(&self.records, &self.settings, ctx, s.id.0).await?;
            let have = occ.iter().filter_map(|o| o.original_start).collect();
            let used = self.lineage_count(ctx, &s).await? + planned(&occ);
            let writes = with_roster(&s, self.fresh(ctx, &s, &have, used).await?);
            if writes.is_empty() {
                return Ok(vec![]);
            }
            self.within(ctx, &s, &occ, &writes).await?;
            match self.commit(ctx, writes).await {
                Err(PortError::Refused(r)) if r.code == "record.duplicate" && attempt < 2 => {
                    attempt += 1;
                }
                r => return r,
            }
        }
    }

    /// Occurrences held by the parts this series was split from (the maximum covers the whole series).
    pub(crate) async fn lineage_count(&self, ctx: &RequestCtx, s: &Series) -> PortResult<usize> {
        let mut n = 0;
        let mut seen = BTreeSet::from([s.id.0]);
        let mut next = s.split_from;
        while let Some(id) = next.filter(|id| seen.insert(*id)) {
            let a = self.get(ctx, RecordId(id)).await?;
            n += planned(&of_series(&self.records, &self.settings, ctx, a.id.0).await?);
            next = a.split_from;
        }
        Ok(n)
    }

    /// The occurrences `s` is missing after `now` (computed only, nothing is written). `have`: keys it already
    /// holds; `used`: occurrences already counted against the series maximum, which cuts the list.
    async fn fresh(
        &self,
        ctx: &RequestCtx,
        s: &Series,
        have: &BTreeSet<DateTime<Utc>>,
        used: usize,
    ) -> PortResult<Vec<Record>> {
        Ok(self.fresh_within(ctx, s, have, used).await?.0)
    }

    /// [`Self::fresh`], with the series maximum when it left dates out.
    pub(crate) async fn fresh_within(
        &self,
        ctx: &RequestCtx,
        s: &Series,
        have: &BTreeSet<DateTime<Utc>>,
        used: usize,
    ) -> PortResult<(Vec<Record>, Option<usize>)> {
        let active = self
            .blueprint_series_initial()
            .is_none_or(|initial| s.status == initial);
        if !active {
            return Ok((vec![], None));
        }
        let period = self.periods().get(ctx, RecordId(s.period_id)).await?;
        let max = usize::try_from(settings::int(&self.settings, ctx, MAX_OCCURRENCES).await?)
            .unwrap_or(0);
        let short = ShortMonth::parse(&settings::text(&self.settings, ctx, SHORT_MONTH).await?);
        let closed = self.closed_days(ctx, s, &period, None).await?;
        let now = self.clock.now(ctx.tenant);
        let missing = |st: &DateTime<Utc>| *st > now && !have.contains(st);
        // Read far enough past the maximum to meet a missing date there, if there is one.
        let far = max.saturating_add(have.len()).saturating_add(1);
        let mut starts = set_starts(s, short, self.horizon(s, &period)?, &closed, far)?;
        let beyond = starts.split_off(starts.len().min(max));
        starts.retain(missing);
        let room = max.saturating_sub(used);
        let cut = starts.len() > room || beyond.iter().any(missing);
        let allowed = s.closed_days == ClosedDays::Allow;
        let dur = TimeDelta::minutes(s.duration_minutes);
        let fresh = starts
            .into_iter()
            .take(room)
            .map(|st| {
                Record::from([
                    ("id".to_string(), Value::Uuid(Uuid::now_v7())),
                    ("site_id".to_string(), Value::Uuid(s.site_id)),
                    ("provider_id".to_string(), Value::Uuid(s.provider_id)),
                    (
                        "beneficiary_id".to_string(),
                        s.beneficiary_id.map_or(Value::Null, Value::Uuid),
                    ),
                    ("title".to_string(), Value::Text(s.title.clone())),
                    ("starts_at".to_string(), Value::Time(st)),
                    ("ends_at".to_string(), Value::Time(st + dur)),
                    ("series_id".to_string(), Value::Uuid(s.id.0)),
                    ("original_start".to_string(), Value::Time(st)),
                    ("time_zone".to_string(), Value::Text(s.time_zone.clone())),
                    ("closed_day_allowed".to_string(), Value::Bool(allowed)),
                    (
                        "classroom_id".to_string(),
                        s.classroom_id.map_or(Value::Null, Value::Uuid),
                    ),
                    (
                        crate::PAIR_FIELD.to_string(),
                        s.engagement_id.map_or(Value::Null, Value::Uuid),
                    ),
                ])
            })
            .map(|own| {
                // The series' teaching context for every occurrence (G-PCB-4); the generated fields win.
                let mut r = s.context.clone();
                r.extend(own);
                // The series' mode for every occurrence (none: the blueprint's default).
                if let Some(m) = &s.delivery_mode {
                    r.insert("delivery_mode".into(), Value::Text(m.clone()));
                }
                r
            })
            .collect();
        Ok((fresh, cut.then_some(max)))
    }

    /// Runs the writes as one unit of work. The kernel plans the timers of the occurrences it creates or moves in
    /// the same transaction (blueprint `derived.at` and `timers`), so nothing is planned for a change that was
    /// undone and nothing is lost to a restart. Returns the occurrences written.
    pub(crate) async fn commit(
        &self,
        ctx: &RequestCtx,
        writes: Vec<Write>,
    ) -> PortResult<Vec<Occurrence>> {
        Ok(self.commit_all(ctx, writes).await?.1)
    }

    /// [`Planner::commit`], with the first write's new state as well (a created series, for a preview).
    async fn commit_all(
        &self,
        ctx: &RequestCtx,
        writes: Vec<Write>,
    ) -> PortResult<(Option<Record>, Vec<Occurrence>)> {
        let occurrence: Vec<bool> = writes
            .iter()
            .map(|w| match w {
                Write::Create { entity, .. }
                | Write::Update { entity, .. }
                | Write::Command { entity, .. } => entity == crate::ENTITY,
                Write::Deliver(_) | Write::Timer(_) | Write::Person { .. } | Write::File { .. } => {
                    false
                }
            })
            .collect();
        // The record each write changes: a later write of a record whose earlier write was refused meets the version
        // that write would have left (the update after a joint session's move), and its `record.stale` would only
        // blur that refusal. (The starting row's check is not in this unit of work: it runs and rolls back first.)
        let follow_ups: BTreeMap<usize, Uuid> = writes
            .iter()
            .enumerate()
            .filter_map(|(i, w)| match w {
                Write::Update { id, .. } | Write::Command { id, .. } => Some((i, id.0)),
                _ => None,
            })
            .collect();
        let recs = self
            .run
            .writes(&self.records, ctx, writes)
            .await
            .map_err(|e| without_follow_ups(e, &follow_ups))?;
        let occ = recs
            .iter()
            .zip(occurrence)
            .filter(|(_, is_occ)| *is_occ)
            .map(|(rec, _)| Occurrence::from_record(rec))
            .collect::<PortResult<Vec<_>>>()?;
        Ok((recs.into_iter().next(), occ))
    }

    /// Local dates of the period `s` generates nothing on: its site's closed days and holidays (`crate::holidays`) and
    /// its period's closed days, unless the series allows closed days. `day`: one more to look at, inside or outside it.
    async fn closed_days(
        &self,
        ctx: &RequestCtx,
        s: &Series,
        period: &Period,
        day: Option<NaiveDate>,
    ) -> PortResult<BTreeSet<NaiveDate>> {
        if s.closed_days == ClosedDays::Allow {
            return Ok(BTreeSet::new());
        }
        let from = day.map_or(period.starts_on, |d| d.min(period.starts_on));
        let range = (from, day.map_or(period.ends_on, |d| d.max(period.ends_on)));
        let (r, set) = (&self.records, &self.settings);
        let mut d =
            crate::holidays::closed_days(r, set, self.calendar, ctx, s.site_id, range).await?;
        d.extend(period.closed_days.iter().copied());
        Ok(d)
    }

    /// Generation stops before the earliest of: the series' own horizon (a split point), its period's end and
    /// the day after `until_on`.
    fn horizon(&self, s: &Series, period: &Period) -> PortResult<DateTime<Utc>> {
        let tz = recurrence::zone(&s.time_zone)?;
        let h = s.horizon_end.min(period.end_instant()?);
        Ok(match s.until_end(tz) {
            Some(u) => h.min(u),
            None => h,
        })
    }

    /// Moves the series' last day to `until_on` (a provider commitment's new end) and adds the occurrences now
    /// missing, in one unit of work: the new day and the additions are written together or not at all, so a
    /// refusal leaves the series as it was. Replaying it, or two runs at once, add each missing occurrence once
    /// (keys are unique; a run that loses the race starts again from the stored state); moved and cancelled
    /// occurrences keep their keys, so none is added on their days. An earlier date stops generation there;
    /// occurrences already made after it stay (removing them is a cascade rule, planning step 8).
    pub async fn extend(
        &self,
        ctx: &RequestCtx,
        id: RecordId,
        until_on: NaiveDate,
    ) -> PortResult<Vec<Occurrence>> {
        let mut attempt = 0;
        loop {
            let s = self.get(ctx, id).await?;
            let occ = of_series(&self.records, &self.settings, ctx, s.id.0).await?;
            let have = occ.iter().filter_map(|o| o.original_start).collect();
            let used = self.lineage_count(ctx, &s).await? + planned(&occ);
            let next = Series {
                until_on: Some(until_on),
                ..s.clone()
            };
            let mut writes = vec![];
            if s.until_on != Some(until_on) {
                let r = Record::from([("until_on".to_string(), Value::Date(until_on))]);
                writes.push(update(ENTITY, s.id, s.version, r));
            }
            writes.extend(with_roster(
                &next,
                self.fresh(ctx, &next, &have, used).await?,
            ));
            if writes.is_empty() {
                return Ok(vec![]);
            }
            self.within(ctx, &s, &occ, &writes).await?;
            match self.commit(ctx, writes).await {
                Err(PortError::Refused(r))
                    if (r.code == "record.stale" || r.code == "record.duplicate")
                        && attempt < 2 =>
                {
                    attempt += 1;
                }
                r => return r,
            }
        }
    }

    fn seated_roles(&self) -> BTreeSet<String> {
        self.manifest
            .blueprint(crate::BLUEPRINT)
            .map(seats::seated_roles)
            .unwrap_or_default()
    }

    /// The tenant's clock now.
    pub fn now(&self, ctx: &RequestCtx) -> DateTime<Utc> {
        self.clock.now(ctx.tenant)
    }

    /// How far back an occurrence of `s` may still be edited on its own: from the start of the local day (in the
    /// series' zone) `series.retro_edit_days` days before today at its site (0: today), never before its period's
    /// start. Days are the site's calendar days, not 24-hour blocks.
    async fn retro_floor(
        &self,
        ctx: &RequestCtx,
        s: &Series,
        now: DateTime<Utc>,
    ) -> PortResult<DateTime<Utc>> {
        let days = self.retro_days(ctx, s.site_id).await?;
        let period = self.periods().get(ctx, RecordId(s.period_id)).await?;
        retro_floor_at(days, &period, &s.time_zone, now)
    }

    /// `series.retro_edit_days` at `site` (for [`retro_floor_at`]).
    pub async fn retro_days(&self, ctx: &RequestCtx, site: Uuid) -> PortResult<i64> {
        settings::int_at(&self.settings, ctx, RETRO_DAYS, site).await
    }

    /// The occurrence kinds that are groups (`series.group_kinds`, a joint session): an edit that changes the slot of
    /// one moves it by the move command, whose cascade moves its children with their guards, trail and messages.
    /// Decided on the row itself, never on a read of its children: nothing between the read and the write (a child
    /// attached meanwhile) and nothing the caller cannot see changes which way it goes.
    async fn group_kinds(&self, ctx: &RequestCtx) -> PortResult<BTreeSet<String>> {
        let v = self.settings.setting(ctx, GROUP_KINDS).await?;
        let kinds = v
            .as_array()
            .ok_or_else(|| PortError::Internal(format!("{} is not a list", GROUP_KINDS.0)))?;
        Ok(kinds
            .iter()
            .filter_map(|k| k.as_str().map(String::from))
            .collect())
    }

    /// The bound move command of occurrence `id` to `[start, end)`, with the caller's other inputs.
    fn move_write(
        &self,
        id: RecordId,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        moved: Option<&Record>,
    ) -> Write {
        let mut inputs = moved.cloned().unwrap_or_default();
        inputs.insert("starts_at".into(), Value::Time(start));
        inputs.insert("ends_at".into(), Value::Time(end));
        Write::Command {
            entity: self.move_one.table.clone(),
            id,
            command: self.move_one.command.clone(),
            inputs,
            fields: Record::new(),
        }
    }

    /// The bound cancel command on one session, its reason the tutor's commitment.
    pub(crate) fn void(&self, id: RecordId) -> Write {
        let text = |v: &str| Value::Text(v.to_string());
        Write::Command {
            entity: self.void_one.table.clone(),
            id,
            command: self.void_one.command.clone(),
            inputs: Record::from([
                ("reason".to_string(), text("other")),
                ("detail".to_string(), text("commitment_ended")),
            ]),
            fields: Record::new(),
        }
    }

    pub(crate) fn blueprint_series_initial(&self) -> Option<&'static str> {
        self.manifest
            .blueprint(BLUEPRINT)
            .and_then(|b| b.lifecycle.as_ref())
            .map(|l| l.initial.as_str())
    }

    /// Edits one occurrence of a series, it and the following ones, or the whole series. Returns the occurrences
    /// that changed or were added. Every new instant and every addition is computed before anything is written,
    /// and the writes are one unit of work: a refusal (access, lifecycle, a local time that does not exist on one
    /// of the days) changes nothing. Cancelled and moved occurrences keep their state and are re-keyed to the new
    /// rule, so the edit never revives or duplicates them.
    pub async fn edit(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        scope: EditScope,
        change: SeriesChange,
    ) -> PortResult<Vec<Occurrence>> {
        if let Some(t) = &change.title {
            check_title(&self.settings, ctx, t).await?;
        }
        crate::check_details(&change.details, false)?;
        if scope != EditScope::This && !change.details.is_empty() {
            return Err(PortError::invalid("series.scope_this_only"));
        }
        let mut row = self.records.get(ctx, crate::ENTITY, occurrence).await?;
        let o = Occurrence::from_record(&row)?;
        // More places need the seats, whatever else changes with them (the session's other people are counted too).
        if seats::places(&change.details).is_some() {
            row.extend(change.details.clone());
            let (r, s) = (&self.records, &self.settings);
            if let Some(b) = self.manifest.blueprint(crate::BLUEPRINT) {
                seats::check_session(r, s, ctx, b, &row, None).await?;
            }
        }
        let details_only = change.local_time.is_none()
            && change.date.is_none()
            && change.duration_minutes.is_none()
            && change.title.is_none()
            && change.cancel.is_none()
            && change.moved.is_none();
        if details_only && !change.details.is_empty() {
            // The past is fixed for details as for any other edit: back to `series.retro_edit_days` at its site
            // (never before its series' period); the row's own write checks access and state.
            let now = self.clock.now(ctx.tenant);
            let (floor, zone) = match o.series_id {
                Some(id) => {
                    let s = self.get(ctx, RecordId(id)).await?;
                    (self.retro_floor(ctx, &s, now).await?, s.time_zone)
                }
                None => {
                    let zone =
                        settings::text_at(&self.settings, ctx, TENANT_ZONE, o.site_id).await?;
                    let tz = recurrence::zone(&zone)?;
                    let days = self.retro_days(ctx, o.site_id).await?;
                    let today = recurrence::local(now, tz).date();
                    (
                        recurrence::day_start(today - TimeDelta::days(days.max(0)), tz),
                        zone,
                    )
                }
            };
            if o.starts_at <= floor {
                return Err(PortError::Refused(
                    Reason::new("series.edit_past").with(
                        "earliest",
                        recurrence::local(floor, recurrence::zone(&zone)?)
                            .format("%Y-%m-%dT%H:%M:%S")
                            .to_string(),
                    ),
                ));
            }
            let w = update(crate::ENTITY, o.id, o.version, change.details.clone());
            return self.commit(ctx, vec![w]).await;
        }
        let (Some(series_id), Some(anchor)) = (o.series_id, o.original_start) else {
            return Err(PortError::refused("series.not_in_series"));
        };
        let s = self.get(ctx, RecordId(series_id)).await?;
        let tz = recurrence::zone(&s.time_zone)?;
        let now = self.clock.now(ctx.tenant);
        let dur = match change.duration_minutes {
            Some(m) => duration(m)?,
            None => TimeDelta::minutes(s.duration_minutes),
        };
        let at = |day: NaiveDate, from: DateTime<Utc>| -> PortResult<DateTime<Utc>> {
            let time = change
                .local_time
                .unwrap_or(recurrence::local(from, tz).time());
            recurrence::instant(day.and_time(time), tz)
        };
        let day_of = |d: DateTime<Utc>| recurrence::local(d, tz).date();
        if scope != EditScope::This && (change.cancel.is_some() || change.date.is_some()) {
            return Err(PortError::invalid("series.scope_this_only"));
        }
        // The past is fixed, except that a cancellation is the command's to judge (its guards) and
        // one occurrence on its own may be edited back to `series.retro_edit_days` at its site, never before its
        // period's start (`floor`); it is never moved before the floor either.
        let cancel_now = scope == EditScope::This && change.cancel.is_some();
        let floor = if scope == EditScope::This {
            self.retro_floor(ctx, &s, now).await?
        } else {
            now
        };
        let past = |at: DateTime<Utc>| {
            PortError::Refused(
                Reason::new("series.edit_past").with(
                    "earliest",
                    recurrence::local(at.max(floor), tz)
                        .format("%Y-%m-%dT%H:%M:%S")
                        .to_string(),
                ),
            )
        };
        if scope != EditScope::All && !cancel_now && o.starts_at <= floor {
            return Err(past(floor));
        }
        // A series-wide edit starts from a row the caller may change, as the row flag says: the same check as a
        // write of the row itself (access, state, locks), run and rolled back on its own (`Records::dry_run`), so
        // "this and following" or "all" from a row the caller may not edit is refused with that write's answer even
        // where the edit would write nothing to the row (a title from a past row). Never a write of the edit's own
        // unit of work: a kept no-op update would add a history entry, bump the row's version and re-plan its timers.
        let probe = (scope != EditScope::This).then(|| {
            // Written beside every act on a session of a series: whoever is listed for one starts from the row too.
            let same = Record::from([("overridden".to_string(), Value::Bool(o.overridden))]);
            update(crate::ENTITY, o.id, o.version, same)
        });
        if let Some(p) = probe {
            self.records.dry_run(ctx, vec![p]).await?;
        }
        // The title, and on "this" the details, go with the write of each changed occurrence.
        let title = |r: &mut Record| {
            if let Some(t) = &change.title {
                r.insert("title".into(), Value::Text(t.clone()));
            }
            r.extend(change.details.clone());
        };
        // New key (and, for occurrences still following the rule, new times) of each occurrence from `from` on.
        let groups = self.group_kinds(ctx).await?;
        let rekey = |occ: &[Occurrence],
                     from: Option<DateTime<Utc>>,
                     series: Uuid,
                     groups: &BTreeSet<String>| {
            let mut writes = vec![];
            let mut have = BTreeSet::new();
            for f in occ {
                let Some(orig) = f.original_start else {
                    continue;
                };
                if from.is_some_and(|a| orig < a) {
                    continue;
                }
                let ns = at(day_of(orig), orig)?;
                have.insert(ns);
                let mut r = Record::new();
                if series != series_id {
                    r.insert("series_id".into(), Value::Uuid(series));
                }
                if ns != orig {
                    r.insert("original_start".into(), Value::Time(ns));
                }
                let follows = !f.overridden && f.starts_at > now;
                let moves = follows && (ns != f.starts_at || ns + dur != f.ends_at);
                if moves && f.kind.as_ref().is_some_and(|k| groups.contains(k)) {
                    // A joint session: moved by the move command (its children follow by the command cascade,
                    // each told once); it still follows the rule, so the move's `overridden` is undone.
                    writes.push(self.move_write(f.id, ns, ns + dur, change.moved.as_ref()));
                    r.insert("overridden".into(), Value::Bool(false));
                    title(&mut r);
                    writes.push(update(crate::ENTITY, f.id, f.version + 1, r));
                    continue;
                }
                if follows {
                    r.insert("starts_at".into(), Value::Time(ns));
                    r.insert("ends_at".into(), Value::Time(ns + dur));
                    title(&mut r);
                }
                if !r.is_empty() {
                    writes.push(update(crate::ENTITY, f.id, f.version, r));
                }
            }
            Ok::<_, PortError>((writes, have))
        };
        match scope {
            EditScope::This => {
                if let Some(inputs) = &change.cancel {
                    // The command itself marks the occurrence `overridden` (blueprint `set`).
                    let w = Write::Command {
                        entity: self.void_one.table.clone(),
                        id: o.id,
                        command: self.void_one.command.clone(),
                        inputs: inputs.clone(),
                        fields: Record::new(),
                    };
                    return self.commit(ctx, vec![w]).await;
                }
                let day = change.date.unwrap_or(day_of(o.starts_at));
                let start = at(day, o.starts_at)?;
                if start <= floor {
                    return Err(past(floor));
                }
                // One holiday rule for series and one-offs: a move onto a closed day needs the series or the
                // occurrence to allow it.
                if change.date.is_some()
                    && !o.closed_day_allowed
                    && s.closed_days == ClosedDays::Skip
                {
                    let period = self.periods().get(ctx, RecordId(s.period_id)).await?;
                    if self
                        .closed_days(ctx, &s, &period, Some(day))
                        .await?
                        .contains(&day)
                    {
                        return Err(PortError::Refused(
                            Reason::new("occurrence.closed_day").with("day", day.to_string()),
                        ));
                    }
                }
                let moves = start != o.starts_at || start + dur != o.ends_at;
                let had = [o.clone()];
                let group = o.kind.as_ref().is_some_and(|k| groups.contains(k));
                if moves && group {
                    // A joint session changing slot: the move command (it marks it `overridden` itself), then
                    // the title on the moved row.
                    let mut writes =
                        vec![self.move_write(o.id, start, start + dur, change.moved.as_ref())];
                    let mut r = Record::new();
                    title(&mut r);
                    if !r.is_empty() {
                        writes.push(update(crate::ENTITY, o.id, o.version + 1, r));
                    }
                    self.within(ctx, &s, &had, &writes).await?;
                    return self.commit(ctx, writes).await;
                }
                let mut r = Record::from([
                    ("starts_at".to_string(), Value::Time(start)),
                    ("ends_at".to_string(), Value::Time(start + dur)),
                    ("overridden".to_string(), Value::Bool(true)),
                ]);
                title(&mut r);
                let writes = vec![update(crate::ENTITY, o.id, o.version, r)];
                self.within(ctx, &s, &had, &writes).await?;
                self.commit(ctx, writes).await
            }
            EditScope::Following => {
                let (old_rule, new_rule) = self.split_rules(ctx, &s, anchor).await?;
                let (old_extra, new_extra) = self.split_extra(ctx, &s, anchor).await?;
                let anchor_day = day_of(anchor);
                let new = Series {
                    id: RecordId(Uuid::now_v7()),
                    title: change.title.clone().unwrap_or(s.title.clone()),
                    starts_at: at(anchor_day, anchor)?,
                    rrule: new_rule,
                    duration_minutes: dur.num_minutes(),
                    exdates: BTreeSet::new(),
                    split_from: Some(s.id.0),
                    rules: new_extra,
                    rdates: s.rdates.range(anchor_day..).copied().collect(),
                    ..s.clone()
                };
                // The series split off is this one from here on: what differs in it takes the right to change it here,
                // as "all" does.
                let start = at(day_of(s.starts_at), s.starts_at)?;
                let minutes = new.duration_minutes;
                let differs = [
                    ("starts_at", start != s.starts_at, Value::Time(start)),
                    (
                        "duration_minutes",
                        minutes != s.duration_minutes,
                        Value::Int(minutes),
                    ),
                    (
                        "title",
                        new.title != s.title,
                        Value::Text(new.title.clone()),
                    ),
                ];
                let differs = differs.into_iter().filter(|(_, d, _)| *d);
                let differs: Record = differs.map(|(f, _, v)| (f.to_string(), v)).collect();
                if !differs.is_empty() {
                    let here = vec![update(ENTITY, s.id, s.version, differs)];
                    self.records.dry_run(ctx, here).await?;
                }
                let occ = of_series(&self.records, &self.settings, ctx, s.id.0).await?;
                let kept = occ
                    .iter()
                    .filter(|f| f.original_start.is_some_and(|o| o < anchor))
                    .count();
                // Following occurrences keep their ids (one calendar entry each, no duplicate in synced
                // calendars) and take the new series' key; cancelled and moved ones keep their state.
                let (moves, have) = rekey(&occ, Some(anchor), new.id.0, &groups)?;
                let used = self.lineage_count(ctx, &s).await? + kept + have.len();
                // The part before keeps exactly what it had before the anchor: its extra rules counted up to it and
                // its explicit dates before the anchor's day.
                let cut = Record::from([
                    ("horizon_end".to_string(), Value::Time(anchor)),
                    ("rrule".to_string(), Value::Text(old_rule)),
                    ("rules".to_string(), rules_json(&old_extra)),
                    (
                        "rdates".to_string(),
                        dates_json(s.rdates.range(..anchor_day)),
                    ),
                ]);
                let mut writes = vec![
                    update(ENTITY, s.id, s.version, cut),
                    Write::Create {
                        entity: ENTITY.into(),
                        fields: series_record(&new),
                    },
                ];
                writes.extend(moves);
                writes.extend(with_roster(&new, self.fresh(ctx, &new, &have, used).await?));
                self.within(ctx, &new, &occ, &writes).await?;
                self.commit(ctx, writes).await
            }
            EditScope::All => {
                let new = Series {
                    starts_at: at(day_of(s.starts_at), s.starts_at)?,
                    duration_minutes: dur.num_minutes(),
                    title: change.title.clone().unwrap_or(s.title.clone()),
                    ..s.clone()
                };
                let occ = of_series(&self.records, &self.settings, ctx, s.id.0).await?;
                let (moves, have) = rekey(&occ, None, s.id.0, &groups)?;
                let used = self.lineage_count(ctx, &s).await? + planned(&occ);
                let mut r = Record::from([
                    ("starts_at".to_string(), Value::Time(new.starts_at)),
                    (
                        "duration_minutes".to_string(),
                        Value::Int(new.duration_minutes),
                    ),
                ]);
                title(&mut r);
                // The series is written first: without edit rights on it nothing else is attempted.
                let mut writes = vec![update(ENTITY, s.id, s.version, r)];
                writes.extend(moves);
                writes.extend(with_roster(&new, self.fresh(ctx, &new, &have, used).await?));
                self.within(ctx, &new, &occ, &writes).await?;
                self.commit(ctx, writes).await
            }
        }
    }

    /// The extra rules of the two parts of `s` split at `anchor`. Before: each rule that has instants before the
    /// anchor, with `COUNT` set to them. From the anchor: each rule that has instants on or after the anchor's
    /// day, starting on the first of them (so a `COUNT` counts from there) with the rest of its `COUNT`.
    async fn split_extra(
        &self,
        ctx: &RequestCtx,
        s: &Series,
        anchor: DateTime<Utc>,
    ) -> PortResult<(Vec<ExtraRule>, Vec<ExtraRule>)> {
        let tz = recurrence::zone(&s.time_zone)?;
        let time = recurrence::local(s.starts_at, tz).time();
        let anchor_day = recurrence::local(anchor, tz).date();
        let short = ShortMonth::parse(&settings::text(&self.settings, ctx, SHORT_MONTH).await?);
        let max = usize::try_from(settings::int(&self.settings, ctx, MAX_OCCURRENCES).await?)
            .unwrap_or(0);
        let period = self.periods().get(ctx, RecordId(s.period_id)).await?;
        let end = self.horizon(s, &period)?;
        let (mut old, mut new) = (vec![], vec![]);
        for r in &s.rules {
            let part = |p: &str, key: &str| p.trim().to_ascii_uppercase().starts_with(key);
            let count = r.rrule.split(';').find_map(|p| {
                part(p, "COUNT=")
                    .then(|| p.trim()[6..].trim().parse::<usize>().ok())
                    .flatten()
            });
            let start = r.starts_on.and_time(time);
            let rule = recurrence::normalise(&r.rrule, start.day(), short)?;
            let all = recurrence::expand(&Expansion {
                start,
                tz,
                rule: &rule,
                horizon_end: end.max(anchor),
                exdates: &BTreeSet::new(),
                closed_days: &BTreeSet::new(),
                max: count.unwrap_or(max),
            })?;
            let with_count = |n: usize| {
                r.rrule
                    .split(';')
                    .filter(|p| !part(p, "COUNT=") && !part(p, "UNTIL="))
                    .map(str::to_string)
                    .chain([format!("COUNT={n}")])
                    .collect::<Vec<_>>()
                    .join(";")
            };
            let before = all
                .iter()
                .filter(|st| recurrence::local(**st, tz).date() < anchor_day)
                .count();
            if before > 0 {
                old.push(ExtraRule {
                    rrule: with_count(before),
                    starts_on: r.starts_on,
                });
            }
            if let Some(first) = all
                .iter()
                .find(|st| recurrence::local(**st, tz).date() >= anchor_day)
            {
                new.push(ExtraRule {
                    rrule: match count {
                        Some(c) => with_count(c.saturating_sub(before)),
                        None => r.rrule.clone(),
                    },
                    starts_on: recurrence::local(*first, tz).date(),
                });
            }
        }
        Ok((old, new))
    }

    /// The rules of the two parts of `s` split at `anchor`. The part before keeps exactly its instants before the
    /// anchor (`COUNT`), so a later time change on it can never reach the anchor's day; the part from the anchor
    /// on keeps the rest of a `COUNT` (the total is unchanged).
    async fn split_rules(
        &self,
        ctx: &RequestCtx,
        s: &Series,
        anchor: DateTime<Utc>,
    ) -> PortResult<(String, String)> {
        let part = |p: &str, key: &str| p.to_ascii_uppercase().starts_with(key);
        let count = s.rrule.split(';').find_map(|p| {
            part(p, "COUNT=")
                .then(|| p[6..].trim().parse::<usize>().ok())
                .flatten()
        });
        let max = match count {
            Some(c) => c,
            None => usize::try_from(settings::int(&self.settings, ctx, MAX_OCCURRENCES).await?)
                .unwrap_or(0),
        };
        let tz = recurrence::zone(&s.time_zone)?;
        let short = ShortMonth::parse(&settings::text(&self.settings, ctx, SHORT_MONTH).await?);
        let rule =
            recurrence::normalise(&s.rrule, recurrence::day_of_month(s.starts_at, tz), short)?;
        let before = recurrence::expand(&Expansion {
            start: recurrence::local(s.starts_at, tz),
            tz,
            rule: &rule,
            horizon_end: anchor,
            exdates: &BTreeSet::new(),
            closed_days: &BTreeSet::new(),
            max,
        })?
        .len();
        let old = if before == 0 {
            s.rrule.clone()
        } else {
            s.rrule
                .split(';')
                .filter(|p| !part(p, "COUNT=") && !part(p, "UNTIL="))
                .map(str::to_string)
                .chain([format!("COUNT={before}")])
                .collect::<Vec<_>>()
                .join(";")
        };
        let new = match count {
            None => s.rrule.clone(),
            Some(c) => {
                let rest = c.saturating_sub(before).max(1);
                s.rrule
                    .split(';')
                    .map(|p| {
                        if part(p, "COUNT=") {
                            format!("COUNT={rest}")
                        } else {
                            p.to_string()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(";")
            }
        };
        Ok((old, new))
    }
}

/// How far back an occurrence may still be edited on its own, from what the floor depends on: the site's
/// `series.retro_edit_days`, the period and the series' zone (the start of the local day that many days before
/// today, never before the period's start). Pure, so a page of rows computes it once per (site, period, zone).
pub fn retro_floor_at(
    days: i64,
    period: &Period,
    zone: &str,
    now: DateTime<Utc>,
) -> PortResult<DateTime<Utc>> {
    let tz = recurrence::zone(zone)?;
    let today = recurrence::local(now, tz).date();
    let from = recurrence::day_start(today - TimeDelta::days(days.max(0)), tz);
    Ok(from.max(period.start_instant()?))
}

/// `e` without each `record.stale` of a write (`records`: the record each write changes, by position) whose record
/// an earlier refused write of the same unit of work changes: that refusal is the answer.
fn without_follow_ups(e: PortError, records: &BTreeMap<usize, Uuid>) -> PortError {
    let (refused, r) = match e {
        PortError::Refused(r) => (true, r),
        PortError::Invalid(r) => (false, r),
        other => return other,
    };
    let all = r.each();
    let at = |x: &Reason| {
        x.params
            .get("write")
            .and_then(|w| w.as_u64())
            .and_then(|w| usize::try_from(w).ok())
    };
    let failed: BTreeSet<usize> = all.iter().filter_map(at).collect();
    let kept = all.into_iter().filter(|x| {
        let earlier = at(x)
            .zip(at(x).and_then(|w| records.get(&w)))
            .is_some_and(|(w, id)| failed.iter().any(|f| *f < w && records.get(f) == Some(id)));
        !(earlier && x.code == "record.stale")
    });
    match Reason::gather(kept) {
        Some(r) if refused => PortError::Refused(r),
        Some(r) => PortError::Invalid(r),
        None => PortError::Internal("a refusal vanished".into()),
    }
}

/// How many of a series' sessions count against its maximum: those that hold a date of it. One cancelled because the
/// commitment ended gave its date back, and is planned again when the commitment runs on.
pub(crate) fn planned(occ: &[Occurrence]) -> usize {
    occ.iter().filter(|o| o.original_start.is_some()).count()
}

/// An update computed from the row at `version` (the kernel refuses it as `record.stale` if the row moved on).
pub(crate) fn update(entity: &str, id: RecordId, version: i64, fields: Record) -> Write {
    Write::Update {
        entity: entity.into(),
        id,
        fields: versioned(fields, version),
    }
}

fn versioned(mut fields: Record, version: i64) -> Record {
    fields.insert(manifest::VERSION.into(), Value::Int(version));
    fields
}

/// The occurrence creations, each followed by its participations from the series' roster (same unit of work).
pub(crate) fn with_roster(s: &Series, occurrences: Vec<Record>) -> Vec<Write> {
    let mut out = vec![];
    for o in occurrences {
        let id = o.get("id").cloned().unwrap_or(Value::Null);
        // Each participation carries its session's provider (its access attribute, a1-4).
        let provider = o.get("provider_id").cloned().unwrap_or(Value::Null);
        out.push(create_occurrence(o));
        for p in &s.roster {
            out.push(Write::Create {
                entity: crate::derived::PARTICIPATIONS.into(),
                fields: Record::from([
                    ("occurrence_id".to_string(), id.clone()),
                    ("site_id".to_string(), Value::Uuid(s.site_id)),
                    ("party_id".to_string(), Value::Uuid(p.party_id)),
                    ("role".to_string(), Value::Text(p.role.clone())),
                    ("provider_id".to_string(), provider.clone()),
                ]),
            });
        }
    }
    out
}

/// The set, policy, last day and roster fields of a series record.
fn set_fields(r: &mut Record, s: &Series) {
    r.insert("rules".into(), rules_json(&s.rules));
    r.insert("rdates".into(), dates_json(&s.rdates));
    r.insert(
        "closed_day_policy".into(),
        Value::Text(s.closed_days.as_str().into()),
    );
    r.insert(
        "until_on".into(),
        s.until_on.map_or(Value::Null, Value::Date),
    );
    r.insert("roster".into(), roster_json(&s.roster));
}

pub(crate) fn create_occurrence(fields: Record) -> Write {
    Write::Create {
        entity: crate::ENTITY.into(),
        fields,
    }
}

/// The stored fields of a series created by a split (its id is chosen up front so its occurrences can be
/// re-keyed in the same unit of work).
fn series_record(s: &Series) -> Record {
    let mut r = Record::from([
        ("id".to_string(), Value::Uuid(s.id.0)),
        ("site_id".to_string(), Value::Uuid(s.site_id)),
        ("provider_id".to_string(), Value::Uuid(s.provider_id)),
        (
            "beneficiary_id".to_string(),
            s.beneficiary_id.map_or(Value::Null, Value::Uuid),
        ),
        ("period_id".to_string(), Value::Uuid(s.period_id)),
        ("title".to_string(), Value::Text(s.title.clone())),
        ("starts_at".to_string(), Value::Time(s.starts_at)),
        ("time_zone".to_string(), Value::Text(s.time_zone.clone())),
        ("rrule".to_string(), Value::Text(s.rrule.clone())),
        (
            "duration_minutes".to_string(),
            Value::Int(s.duration_minutes),
        ),
        ("horizon_end".to_string(), Value::Time(s.horizon_end)),
    ]);
    if let Some(p) = s.split_from {
        r.insert("split_from".into(), Value::Uuid(p));
    }
    if let Some(room) = s.classroom_id {
        r.insert("classroom_id".into(), Value::Uuid(room));
    }
    if let Some(e) = s.engagement_id {
        r.insert(crate::PAIR_FIELD.into(), Value::Uuid(e));
    }
    if let Some(m) = &s.delivery_mode {
        r.insert("delivery_mode".into(), Value::Text(m.clone()));
    }
    // Its teaching context first: the series' own fields win (G-PCB-4).
    let mut r: Record = s.context.clone().into_iter().chain(r).collect();
    set_fields(&mut r, s);
    r
}

/// A series must start inside its period, and the period must not be in a final state (closed).
fn check_period(m: &Manifest, p: &Period, start: DateTime<Utc>) -> PortResult<()> {
    let terminal = m
        .blueprint(crate::periods::BLUEPRINT)
        .and_then(|b| b.lifecycle.as_ref())
        .is_some_and(|l| {
            l.initial != p.status && !l.transitions.iter().any(|t| t.from == p.status)
        });
    if terminal {
        return Err(PortError::Refused(
            Reason::new("period.closed").with("period", p.name.as_str()),
        ));
    }
    if start >= p.end_instant()? {
        return Err(PortError::Refused(
            Reason::new("series.after_period_end").with("period_end", p.ends_on.to_string()),
        ));
    }
    if start < p.start_instant()? {
        return Err(PortError::Refused(
            Reason::new("series.before_period_start").with("period_start", p.starts_on.to_string()),
        ));
    }
    Ok(())
}
