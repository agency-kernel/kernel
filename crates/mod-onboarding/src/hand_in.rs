//! The checks across records when a person hands in their profile (their acceptance) and when the staff approve it
//! (a review), #120: the person offers at least as many distinct weekly slots as they want pupils. Never on each
//! save, and never when a slot is edited later. The pack names the fields, the slot entity and the settings
//! (`hand_in` in onboarding.yaml); this module names none of them.
//!
//! The rows are read as the flow principal, so the answer does not hang on the caller's view (a reviewer may not read
//! every slot): the check runs only once the caller may take the step, the subject read in their own view.
use std::collections::BTreeSet;

use kernel_api::{
    Cause, ConfigKey, ListQuery, NaiveDate, Op, PortError, PortResult, Reason, Record, Records,
    RequestCtx, Settings, Uuid, Value, read, settings,
};
use manifest::{HandInSlots, JourneyDecl, Manifest};

/// Fewer distinct weekly slots than the pupils wanted (409, `{wanted, offered}`).
pub const AVAILABILITIES_SHORT: &str = "onboarding.availabilities_short";
/// More slots than the read cap: not checked (fail closed).
pub const SLOTS_UNREAD: &str = "onboarding.slots_over_read_max";

const TENANT_ZONE: ConfigKey = ConfigKey("tenant.time_zone");
/// The most slots read for one check.
const READ_MAX: ConfigKey = ConfigKey("onboarding.hand_in_read_max");

/// One weekly window of the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    pub id: Uuid,
    /// `None`: every day.
    pub weekday: Option<String>,
    pub start: i64,
    pub end: i64,
    /// The zone, the tenant's when the row has none.
    pub zone: String,
}

impl Window {
    fn from_record(r: &Record, tenant_zone: &str) -> PortResult<Self> {
        Ok(Window {
            id: read::uuid(r, "id")?,
            weekday: read::opt_text(r, "weekday")?,
            start: read::int(r, "start_minute")?,
            end: read::int(r, "end_minute")?,
            zone: read::opt_text(r, "time_zone")?.unwrap_or_else(|| tenant_zone.to_string()),
        })
    }
}

/// The slots counted: one per distinct (weekday, start, end), the first row read of each.
pub fn distinct(slots: Vec<Window>) -> Vec<Window> {
    let mut seen = BTreeSet::new();
    slots
        .into_iter()
        .filter(|w| seen.insert((w.weekday.clone(), w.start, w.end)))
        .collect()
}

/// The hand-in checks of `subject` (the record as the caller read it) on journey `j`, if the pack declares them for
/// it. Refused with [`AVAILABILITIES_SHORT`]; nothing is written.
pub async fn check<R: Records, S: Settings>(
    records: &R,
    settings: &S,
    man: &'static Manifest,
    ctx: &RequestCtx,
    j: &JourneyDecl,
    subject: &Record,
    today: NaiveDate,
) -> PortResult<()> {
    let Some(h) = man
        .onboarding
        .hand_in
        .as_ref()
        .filter(|h| h.journeys.contains(&j.id))
    else {
        return Ok(());
    };
    let w = &h.slots;
    let rows = Rows {
        records,
        sys: RequestCtx::system(ctx.tenant, Cause::Flow),
        table: &man
            .blueprint(&w.entity)
            .ok_or_else(|| PortError::Internal(format!("{} is not an entity", w.entity)))?
            .table,
        decl: w,
        cap: u32::try_from(settings::int(settings, ctx, READ_MAX).await?).unwrap_or(u32::MAX),
        today,
        zone: settings::text(settings, ctx, TENANT_ZONE).await?,
    };
    let slots = match subject.get(&j.actor) {
        Some(Value::Uuid(a)) => distinct(rows.windows(&w.owner, *a).await?),
        _ => Vec::new(),
    };
    if let Some(Value::Int(wanted)) = subject.get(&h.wanted) {
        let offered = i64::try_from(slots.len()).unwrap_or(i64::MAX);
        if offered < *wanted {
            return Err(PortError::Refused(
                Reason::new(AVAILABILITIES_SHORT)
                    .with("wanted", *wanted)
                    .with("offered", offered),
            ));
        }
    }
    Ok(())
}

/// What reads the weekly windows: as the flow principal, from the declared entity, capped.
struct Rows<'a, R> {
    records: &'a R,
    sys: RequestCtx,
    table: &'a str,
    decl: &'static HandInSlots,
    cap: u32,
    today: NaiveDate,
    zone: String,
}

impl<R: Records> Rows<'_, R> {
    /// The offered, current windows whose `field` is `id`, not ended before today. More than the cap is refused
    /// rather than cut (a cut list could leave out the slot that matters).
    async fn windows(&self, field: &str, id: Uuid) -> PortResult<Vec<Window>> {
        let q = ListQuery::default()
            .filter(field, Op::Eq, Value::Uuid(id))
            .filter("kind", Op::Eq, Value::Text(self.decl.offered.clone()))
            .filter("status", Op::Eq, Value::Text(self.decl.current.clone()))
            .limit(self.cap.saturating_add(1));
        let rows = self.records.list(&self.sys, self.table, q).await?;
        if rows.len() > self.cap as usize {
            return Err(PortError::refused(SLOTS_UNREAD));
        }
        rows.iter()
            .filter(|r| !matches!(r.get("valid_until"), Some(Value::Date(d)) if *d < self.today))
            .map(|r| Window::from_record(r, &self.zone))
            .collect()
    }
}
