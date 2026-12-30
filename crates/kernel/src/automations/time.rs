//! Pure time rules of automations, in the tenant's zone (`tenant.time_zone`, typed config). A wall-clock time that
//! does not exist (DST gap) becomes the first valid instant after it; one that exists twice (DST overlap) the
//! earlier of the two, so it fires once.
use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, TimeZone, Utc};
use chrono_tz::Tz;
use manifest::{Offset, Weekday};

/// The instant of a local wall-clock time: a gap moves forward to the first valid minute, an overlap takes the
/// earlier instant. `None` only if no valid minute follows within a day (no real zone does that).
pub(crate) fn resolve_local(wall: NaiveDateTime, tz: Tz) -> Option<DateTime<Utc>> {
    let mut w = wall;
    let limit = wall + TimeDelta::days(1);
    while w < limit {
        if let Some(i) = tz.from_local_datetime(&w).earliest() {
            return Some(i.with_timezone(&Utc));
        }
        w += TimeDelta::minutes(1);
    }
    None
}

/// The instant of an automation relative to a record's time `base`: an exact duration, or calendar days keeping
/// the local wall-clock time (a day across a DST change is 23 or 25 hours).
pub(crate) fn relative_instant(
    base: DateTime<Utc>,
    offset: &Offset,
    tz: Tz,
) -> Option<DateTime<Utc>> {
    // An offset a setting gives is read first (`Kernel::offset_in`): one still unread has no instant.
    match (offset.minutes, offset.days) {
        (Some(m), None) => base.checked_add_signed(TimeDelta::try_minutes(m)?),
        (None, Some(d)) => {
            let local = base.with_timezone(&tz).naive_local();
            resolve_local(local.checked_add_signed(TimeDelta::try_days(d)?)?, tz)
        }
        _ => None,
    }
}

/// Days searched for the next firing: a week, plus the day before `after` and the day after the last weekday
/// (local dates differ from UTC dates by up to a day). A calendar fact, not a tunable limit.
const SEARCH_DAYS: u32 = 9;

pub(crate) fn day_allowed(d: NaiveDate, days: &[Weekday]) -> bool {
    days.is_empty() || days.iter().any(|w| w.chrono() == d.weekday())
}

/// The first firing strictly after `after` of a schedule at `at` local time on `days` (every day when empty).
pub(crate) fn next_firing(
    after: DateTime<Utc>,
    tz: Tz,
    at: NaiveTime,
    days: &[Weekday],
) -> Option<DateTime<Utc>> {
    let mut d = after.with_timezone(&tz).date_naive().pred_opt()?;
    for _ in 0..SEARCH_DAYS {
        if day_allowed(d, days)
            && let Some(i) = resolve_local(d.and_time(at), tz)
            && i > after
        {
            return Some(i);
        }
        d = d.succ_opt()?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }
    fn hm(s: &str) -> NaiveTime {
        NaiveTime::parse_from_str(s, "%H:%M").unwrap()
    }
    fn paris() -> Tz {
        "Europe/Paris".parse().unwrap()
    }

    /// 09:00 every day in Paris across the spring change (29 March 2026): 08:00Z, then 07:00Z. In UTC it would
    /// stay at 09:00Z (the zone matters).
    #[test]
    fn daily_schedule_keeps_local_time_across_dst() {
        let mut t = at("2026-03-27T12:00:00Z");
        let mut got = vec![];
        for _ in 0..3 {
            t = next_firing(t, paris(), hm("09:00"), &[]).unwrap();
            got.push(t);
        }
        assert_eq!(
            got,
            [
                at("2026-03-28T08:00:00Z"),
                at("2026-03-29T07:00:00Z"),
                at("2026-03-30T07:00:00Z")
            ]
        );
        assert_eq!(
            next_firing(at("2026-03-28T12:00:00Z"), Tz::UTC, hm("09:00"), &[]),
            Some(at("2026-03-29T09:00:00Z"))
        );
        // Autumn change (25 October 2026): 07:00Z then 08:00Z.
        assert_eq!(
            next_firing(at("2026-10-24T12:00:00Z"), paris(), hm("09:00"), &[]),
            Some(at("2026-10-25T08:00:00Z"))
        );
    }

    /// 02:30 does not exist on 29 March in Paris: the firing is 03:00 CEST (01:00Z). On 25 October 02:30 exists
    /// twice: it fires once, at the first (00:30Z), and the next firing is the following day.
    #[test]
    fn gap_moves_forward_and_overlap_fires_once() {
        assert_eq!(
            next_firing(at("2026-03-28T12:00:00Z"), paris(), hm("02:30"), &[]),
            Some(at("2026-03-29T01:00:00Z"))
        );
        let first = next_firing(at("2026-10-24T12:00:00Z"), paris(), hm("02:30"), &[]).unwrap();
        assert_eq!(first, at("2026-10-25T00:30:00Z"));
        assert_eq!(
            next_firing(first, paris(), hm("02:30"), &[]),
            Some(at("2026-10-26T01:30:00Z")),
            "the second 02:30 of the overlap is not a firing"
        );
    }

    #[test]
    fn weekdays_only() {
        // Friday 18:00 Paris fired; next is Monday.
        assert_eq!(
            next_firing(
                at("2026-12-04T17:00:00Z"),
                paris(),
                hm("18:00"),
                &[
                    Weekday::Mon,
                    Weekday::Tue,
                    Weekday::Wed,
                    Weekday::Thu,
                    Weekday::Fri
                ]
            ),
            Some(at("2026-12-07T17:00:00Z"))
        );
    }

    /// "The day before at the same local time" across the spring change is 23 hours, not 24; minutes are exact.
    #[test]
    fn day_offsets_follow_the_calendar() {
        let start = at("2026-03-29T14:00:00Z"); // 16:00 CEST
        let days = Offset {
            days: Some(-1),
            minutes: None,
            ..Default::default()
        };
        assert_eq!(
            relative_instant(start, &days, paris()),
            Some(at("2026-03-28T15:00:00Z"))
        );
        let mins = Offset {
            minutes: Some(-1440),
            days: None,
            ..Default::default()
        };
        assert_eq!(
            relative_instant(start, &mins, paris()),
            Some(at("2026-03-28T14:00:00Z"))
        );
        // A day offset landing in the gap moves forward: 02:30 on 28 March + 1 day -> 03:00 CEST.
        let base = at("2026-03-28T01:30:00Z"); // 02:30 CET
        let plus = Offset {
            days: Some(1),
            minutes: None,
            ..Default::default()
        };
        assert_eq!(
            relative_instant(base, &plus, paris()),
            Some(at("2026-03-29T01:00:00Z"))
        );
    }
}
