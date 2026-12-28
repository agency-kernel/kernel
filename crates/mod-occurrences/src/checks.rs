//! What a planner sees before saving a session (G-PCB-5): each person's declared availability for the slot and the
//! room's capacity, reported by the preview of `occurrences.create` (`?dry_run=true`). A clash with another session
//! is not reported here: it refuses the preview as it refuses the save (`occurrence.conflict`, the kernel's
//! conflict rule), so a busy person blocks; what is reported only warns.
//!
//! Each read is the caller's own (their view of the availability rows and of the room): a window the caller may not
//! read counts as not declared, so the answer never tells more than the caller's lists show.
use chrono::{Datelike, NaiveDate, Timelike, Weekday};
use kernel_api::{
    ConfigKey, ListQuery, Op, PortResult, Record, RecordId, Records, RequestCtx, Settings, Uuid,
    Value, VideoRooms, read, settings,
};
use serde_json::{Value as J, json};

use crate::{Occurrence, Occurrences, recurrence};

const AVAILABILITIES: &str = "availabilities";
const CLASSROOMS: &str = "classrooms";
const TENANT_ZONE: ConfigKey = ConfigKey("tenant.time_zone");
/// The read cap of one person's windows: the cap of each relation a derived rule reads (H11).
pub(crate) const WINDOWS_READ_MAX: ConfigKey = ConfigKey("occurrence.related_read_max");

/// One person's availability for a slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    /// A weekly window of theirs covers the whole slot and no exception of theirs touches it.
    Available,
    /// They declared windows, but none covers the slot, or an exception of theirs touches it.
    Unavailable,
    /// No window of theirs is declared (or readable by the caller): nothing to check against.
    Unknown,
}

impl Availability {
    pub fn as_str(self) -> &'static str {
        match self {
            Availability::Available => "available",
            Availability::Unavailable => "unavailable",
            Availability::Unknown => "unknown",
        }
    }
}

/// One availability row, as read.
#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    pub available: bool,
    /// None: every day of the date range (an exception such as a holiday).
    pub weekday: Option<Weekday>,
    pub start_minute: i64,
    pub end_minute: i64,
    pub valid_from: NaiveDate,
    pub valid_until: Option<NaiveDate>,
    pub time_zone: Option<String>,
}

fn weekday(s: &str) -> Option<Weekday> {
    Some(match s {
        "mon" => Weekday::Mon,
        "tue" => Weekday::Tue,
        "wed" => Weekday::Wed,
        "thu" => Weekday::Thu,
        "fri" => Weekday::Fri,
        "sat" => Weekday::Sat,
        "sun" => Weekday::Sun,
        _ => return None,
    })
}

pub(crate) fn opt_date(r: &Record, f: &str) -> PortResult<Option<NaiveDate>> {
    match r.get(f) {
        None | Some(Value::Null) => Ok(None),
        Some(_) => read::date(r, f).map(Some),
    }
}

impl Window {
    pub fn from_record(r: &Record) -> PortResult<Self> {
        Ok(Self {
            available: read::text(r, "kind")? == "available",
            weekday: read::opt_text(r, "weekday")?.as_deref().and_then(weekday),
            start_minute: read::int(r, "start_minute")?,
            end_minute: read::int(r, "end_minute")?,
            valid_from: read::date(r, "valid_from")?,
            valid_until: opt_date(r, "valid_until")?,
            time_zone: read::opt_text(r, "time_zone")?,
        })
    }

    fn valid_on(&self, d: NaiveDate) -> bool {
        self.valid_from <= d && self.valid_until.is_none_or(|u| d <= u)
    }
}

/// The slot `[start, end)` in local wall time: its day and its minutes after that day's midnight (the end as
/// minutes after the same midnight, so a slot past midnight ends after 1440 and no window covers it).
fn local_slot(
    start: chrono::DateTime<chrono::Utc>,
    end: chrono::DateTime<chrono::Utc>,
    zone: &str,
) -> PortResult<(NaiveDate, i64, i64)> {
    let tz = recurrence::zone(zone)?;
    let (s, e) = (recurrence::local(start, tz), recurrence::local(end, tz));
    let day = s.date();
    let minutes = |t: chrono::NaiveDateTime| {
        (t.date() - day).num_days() * 1440 + i64::from(t.hour()) * 60 + i64::from(t.minute())
    };
    Ok((day, minutes(s), minutes(e)))
}

/// A person's availability for `[start, end)` from their windows, each read in its own zone (`tenant_zone` when it
/// names none). An exception touching the slot wins; else a weekly window covering the whole slot on its day.
pub fn availability(
    windows: &[Window],
    start: chrono::DateTime<chrono::Utc>,
    end: chrono::DateTime<chrono::Utc>,
    tenant_zone: &str,
) -> PortResult<Availability> {
    if windows.is_empty() {
        return Ok(Availability::Unknown);
    }
    let mut covered = false;
    for w in windows {
        let (day, from, to) =
            local_slot(start, end, w.time_zone.as_deref().unwrap_or(tenant_zone))?;
        if !w.valid_on(day) {
            continue;
        }
        let on_day = w.weekday.is_none_or(|d| d == day.weekday());
        if !w.available {
            // A whole-day exception, or a weekly one overlapping the slot.
            if on_day && (w.weekday.is_none() || (w.start_minute < to && from < w.end_minute)) {
                return Ok(Availability::Unavailable);
            }
        } else if w.weekday.is_some() && on_day && w.start_minute <= from && to <= w.end_minute {
            covered = true;
        }
    }
    Ok(if covered {
        Availability::Available
    } else {
        Availability::Unavailable
    })
}

impl<R: Records, V: VideoRooms, S: Settings> Occurrences<R, V, S> {
    /// A person's active windows as the caller reads them; more than the read cap reads as not known (fail
    /// closed: a cut list could miss the exception that matters).
    async fn windows(&self, ctx: &RequestCtx, party: Uuid) -> PortResult<Option<Vec<Window>>> {
        let max = settings::int(&self.settings, ctx, WINDOWS_READ_MAX).await?;
        let cap = u32::try_from(max).unwrap_or(u32::MAX);
        let q = ListQuery::default()
            .filter("party_id", Op::Eq, Value::Uuid(party))
            .filter("status", Op::Eq, Value::Text("active".into()))
            .limit(cap.saturating_add(1));
        let rows = self.records.list(ctx, AVAILABILITIES, q).await?;
        if rows.len() > cap as usize {
            return Ok(None);
        }
        rows.iter()
            .map(Window::from_record)
            .collect::<PortResult<_>>()
            .map(Some)
    }

    /// The preview's checks of an occurrence about to be created: the provider's and the beneficiary's
    /// availability, and the room's capacity against the people expected (`expected`: its places when it has a
    /// cap, else its one beneficiary). Warnings only: nothing here refuses the save.
    pub async fn preview_checks(
        &self,
        ctx: &RequestCtx,
        o: &Occurrence,
        expected: Option<i64>,
    ) -> PortResult<J> {
        let zone = settings::text_at(&self.settings, ctx, TENANT_ZONE, o.site_id).await?;
        let mut people = serde_json::Map::new();
        for (field, party) in [
            ("provider_id", Some(o.provider_id)),
            ("beneficiary_id", o.beneficiary_id),
        ] {
            let Some(party) = party else {
                people.insert(field.into(), J::Null);
                continue;
            };
            let state = match self.windows(ctx, party).await? {
                None => Availability::Unknown,
                Some(w) => availability(&w, o.starts_at, o.ends_at, &zone)?,
            };
            people.insert(field.into(), json!({ "state": state.as_str() }));
        }
        let room = match o.classroom_id {
            None => J::Null,
            Some(id) => {
                let r = self.records.get(ctx, CLASSROOMS, RecordId(id)).await?;
                let seats = read::int(&r, "capacity")?;
                let needed = expected.unwrap_or(1);
                json!({ "seats": seats, "expected": needed, "fits": needed <= seats })
            }
        };
        people.insert("classroom_id".into(), room);
        Ok(J::Object(people))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

    fn w(available: bool, day: Option<Weekday>, from: i64, to: i64) -> Window {
        Window {
            available,
            weekday: day,
            start_minute: from,
            end_minute: to,
            valid_from: NaiveDate::from_ymd_opt(2027, 1, 1).unwrap(),
            valid_until: Some(NaiveDate::from_ymd_opt(2027, 6, 30).unwrap()),
            time_zone: None,
        }
    }

    // Tuesday 2 March 2027, 17:00 to 18:00 in Paris (16:00Z to 17:00Z, winter time).
    fn slot() -> (chrono::DateTime<Utc>, chrono::DateTime<Utc>) {
        (
            Utc.with_ymd_and_hms(2027, 3, 2, 16, 0, 0).unwrap(),
            Utc.with_ymd_and_hms(2027, 3, 2, 17, 0, 0).unwrap(),
        )
    }

    #[test]
    fn a_window_covers_the_whole_slot_in_its_zone_and_an_exception_wins() {
        let (s, e) = slot();
        let z = "Europe/Paris";
        let state = |ws: &[Window]| availability(ws, s, e, z).unwrap();
        assert_eq!(state(&[]), Availability::Unknown, "nothing declared");
        let tue = w(true, Some(Weekday::Tue), 16 * 60, 19 * 60);
        assert_eq!(
            state(std::slice::from_ref(&tue)),
            Availability::Available,
            "covered"
        );
        // Covering only part of the slot, or another day, or out of its dates: not available.
        assert_eq!(
            state(&[w(true, Some(Weekday::Tue), 17 * 60 + 30, 19 * 60)]),
            Availability::Unavailable,
            "part of the slot"
        );
        assert_eq!(
            state(&[w(true, Some(Weekday::Wed), 16 * 60, 19 * 60)]),
            Availability::Unavailable,
            "another day"
        );
        let mut old = tue.clone();
        old.valid_until = Some(NaiveDate::from_ymd_opt(2027, 2, 28).unwrap());
        assert_eq!(state(&[old]), Availability::Unavailable, "out of its dates");
        // The window's own zone: 17:00 in Paris is 16:00 in London, so a London window must hold 16:00.
        let mut london = w(true, Some(Weekday::Tue), 16 * 60, 17 * 60);
        london.time_zone = Some("Europe/London".into());
        assert_eq!(state(&[london]), Availability::Available, "its own zone");
        // An exception touching the slot wins over a covering window: a whole day, or a weekly one overlapping.
        let mut holiday = w(false, None, 0, 0);
        holiday.valid_from = NaiveDate::from_ymd_opt(2027, 3, 1).unwrap();
        holiday.valid_until = Some(NaiveDate::from_ymd_opt(2027, 3, 5).unwrap());
        assert_eq!(
            state(&[tue.clone(), holiday]),
            Availability::Unavailable,
            "a whole-day exception"
        );
        let busy_eve = w(false, Some(Weekday::Tue), 17 * 60 + 45, 20 * 60);
        assert_eq!(
            state(&[tue.clone(), busy_eve]),
            Availability::Unavailable,
            "an overlapping exception"
        );
        let later = w(false, Some(Weekday::Tue), 18 * 60, 20 * 60);
        assert_eq!(
            state(&[tue, later]),
            Availability::Available,
            "an exception right after the slot"
        );
    }
}
