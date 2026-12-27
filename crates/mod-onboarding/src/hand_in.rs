//! The checks across records when a person hands in their profile (their acceptance) and when the staff approve it
//! (a review), #120: the person offers at least as many distinct weekly slots as they want pupils, and each slot lies
//! inside one window of a programme they chose (remote) or inside the in-person hours (in person); either is enough
//! when they teach both ways. Never on each save, and never when a slot is edited later. The pack names the fields,
//! the slot entity and the settings (`hand_in` in onboarding.yaml); this module names none of them.
//!
//! The rows are read as the flow principal, so the answer does not hang on the caller's view (a tutor reads no
//! programme's windows, a reviewer may not read every slot): the check runs only once the caller may take the step,
//! the subject read in their own view. A refusal names a slot only when the caller may read it; never a window.
use std::collections::BTreeSet;

use kernel_api::{
    Cause, ConfigKey, ListQuery, NaiveDate, Op, PortError, PortResult, Reason, Record, RecordId,
    Records, RequestCtx, Settings, Uuid, Value, read, settings,
};
use manifest::{HandInSlots, JourneyDecl, Manifest};

/// Fewer distinct weekly slots than the pupils wanted (409, `{wanted, offered}`).
pub const AVAILABILITIES_SHORT: &str = "onboarding.availabilities_short";
/// A slot inside no window of a chosen programme and outside the in-person hours (409, `{availability_id}`).
pub const SLOT_OUTSIDE: &str = "onboarding.slot_outside_programme";
/// More slots or windows than the read cap: not checked (fail closed).
pub const SLOTS_UNREAD: &str = "onboarding.slots_over_read_max";

const TENANT_ZONE: ConfigKey = ConfigKey("tenant.time_zone");
/// The most slots, or windows of one programme, read for one check.
const READ_MAX: ConfigKey = ConfigKey("onboarding.hand_in_read_max");

/// One weekly window, of the person or of a programme.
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

    /// Same day (a window with no weekday covers every day; a slot with none needs such a window), same zone, and
    /// the slot's minutes within the window's.
    pub fn holds(&self, slot: &Window) -> bool {
        (self.weekday.is_none() || self.weekday == slot.weekday)
            && self.zone == slot.zone
            && self.start <= slot.start
            && slot.end <= self.end
    }
}

/// How many slots count: one per distinct (weekday, start, end). Only the count: every row is checked against the
/// windows, so a row that repeats another's hours in another zone is not skipped (review of #120 part 3).
pub fn distinct(slots: &[Window]) -> usize {
    slots
        .iter()
        .map(|w| (w.weekday.clone(), w.start, w.end))
        .collect::<BTreeSet<_>>()
        .len()
}

/// Whether `slot` may be offered: inside one window of a chosen programme (remote; no window among them sets no
/// limit), or within the in-person hours (in person). A person who teaches neither way is not limited.
pub fn allowed(slot: &Window, remote: Option<&[Window]>, in_person: Option<(i64, i64)>) -> bool {
    if remote.is_none() && in_person.is_none() {
        return true;
    }
    let by_remote = remote.is_some_and(|ws| ws.is_empty() || ws.iter().any(|w| w.holds(slot)));
    let by_hours = in_person.is_some_and(|(s, e)| s <= slot.start && slot.end <= e);
    by_remote || by_hours
}

/// The hand-in checks of `subject` (the record as the caller read it) on journey `j`, if the pack declares them for
/// it. Refused with [`AVAILABILITIES_SHORT`] or [`SLOT_OUTSIDE`]; nothing is written.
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
        Some(Value::Uuid(a)) => rows.windows(&w.owner, *a, None).await?,
        _ => Vec::new(),
    };
    if let Some(Value::Int(wanted)) = subject.get(&h.wanted) {
        let offered = i64::try_from(distinct(&slots)).unwrap_or(i64::MAX);
        if offered < *wanted {
            return Err(PortError::Refused(
                Reason::new(AVAILABILITIES_SHORT)
                    .with("wanted", *wanted)
                    .with("offered", offered),
            ));
        }
    }
    let modes = json_texts(subject.get(&h.modes.field));
    let mut remote = None;
    if modes.contains(&h.modes.remote) {
        let mut ws = Vec::new();
        for p in json_texts(subject.get(&h.programmes)) {
            if let Ok(p) = p.parse::<Uuid>() {
                // A programme's own windows only: a row that names a person is that person's slot, which
                // never widens the programme (review of #120 part 3).
                ws.extend(rows.windows(&w.programme, p, Some(&w.owner)).await?);
            }
        }
        remote = Some(ws);
    }
    let mut in_person = None;
    if modes.contains(&h.modes.in_person) {
        // No hours declared: an in-person slot keeps none.
        in_person = Some((i64::MIN, i64::MAX));
        if let Some(x) = &h.in_person_hours {
            let key = |k: &'static str| settings::int(settings, ctx, ConfigKey(k));
            let (start, end) = (key(&x.start).await?, key(&x.end).await?);
            if start > end {
                // Every in-person slot would be refused, as if the person were at fault: say what is wrong.
                return Err(PortError::Internal(format!(
                    "{} is above {}",
                    x.start, x.end
                )));
            }
            in_person = Some((start, end));
        }
    }
    let Some(s) = slots
        .iter()
        .find(|s| !allowed(s, remote.as_deref(), in_person))
    else {
        return Ok(());
    };
    // Named only when the caller may read it: the refusal tells no more than the caller's own lists.
    let mut r = Reason::new(SLOT_OUTSIDE);
    match records.get(ctx, rows.table, RecordId(s.id)).await {
        Ok(_) => r = r.with("availability_id", s.id.to_string()),
        Err(PortError::NotFound) => {}
        Err(e) => return Err(e),
    }
    Err(PortError::Refused(r))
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
    /// The offered, current windows whose `field` is `id`, not ended before today, and with no `unset` field when one
    /// is named. More than the cap is refused rather than cut (a cut list could leave out the slot that matters).
    async fn windows(&self, field: &str, id: Uuid, unset: Option<&str>) -> PortResult<Vec<Window>> {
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
            .filter(|r| unset.is_none_or(|f| matches!(r.get(f), None | Some(Value::Null))))
            .map(|r| Window::from_record(r, &self.zone))
            .collect()
    }
}

/// The texts of a json list field (a mode, a programme id); anything else reads as none.
fn json_texts(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Json(serde_json::Value::Array(xs))) => xs
            .iter()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect(),
        _ => Vec::new(),
    }
}
