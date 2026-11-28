//! Local days in a zone (lessons C38, C101). A deadline "N days after the session" keeps the local time, so a day
//! across a DST change is 23 or 25 hours; a local time that does not exist (spring gap) becomes the first valid
//! minute after it, one that exists twice (autumn overlap) is taken at its earlier instant. A "day" of the daily
//! report runs from one local midnight to the next (or from the end of a gap that swallows midnight).
use chrono::{DateTime, Duration, LocalResult, NaiveDate, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Tz;

use kernel_api::{PortError, PortResult, Reason};

/// The zone named `name`; an unknown name is an error, never UTC (lesson C27).
pub fn zone(name: &str) -> PortResult<Tz> {
    name.parse::<Tz>()
        .map_err(|_| PortError::Internal(format!("time zone {name:?} is not an IANA zone")))
}

/// The instant of a local wall time: the earlier one in an overlap, the first valid minute after a gap.
pub fn resolve(tz: Tz, local: NaiveDateTime) -> DateTime<Utc> {
    match tz.from_local_datetime(&local) {
        LocalResult::Single(t) => t.with_timezone(&Utc),
        LocalResult::Ambiguous(a, b) => a.min(b).with_timezone(&Utc),
        LocalResult::None => {
            // Gaps are at most a few hours: walk forward minute by minute to the first wall time that exists.
            let mut t = local;
            for _ in 0..(24 * 60) {
                t += Duration::minutes(1);
                if let Some(x) = tz.from_local_datetime(&t).earliest() {
                    return x.with_timezone(&Utc);
                }
            }
            // No zone has a day-long gap; fall back to the wall time read as UTC rather than panic.
            Utc.from_utc_datetime(&local)
        }
    }
}

/// `days` local days after `at` in `tz`, at the same local wall time.
pub fn days_after(at: DateTime<Utc>, tz: Tz, days: i64) -> DateTime<Utc> {
    let local = at.with_timezone(&tz).naive_local() + Duration::days(days);
    resolve(tz, local)
}

/// The half-open span `[start, end)` of the local day `day` in `tz`.
pub fn day_bounds(day: NaiveDate, tz: Tz) -> (DateTime<Utc>, DateTime<Utc>) {
    let midnight = |d: NaiveDate| resolve(tz, d.and_hms_opt(0, 0, 0).expect("midnight"));
    (midnight(day), midnight(day + Duration::days(1)))
}

/// The local date of `at` in `tz`.
pub fn local_date(at: DateTime<Utc>, tz: Tz) -> NaiveDate {
    at.with_timezone(&tz).date_naive()
}

/// A `YYYY-MM-DD` day given by a caller.
pub fn parse_day(s: &str) -> PortResult<NaiveDate> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .map_err(|_| PortError::Invalid(Reason::new(crate::BAD_DAY).with("day", s)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    #[test]
    fn days_keep_the_local_time_across_a_dst_change() {
        let paris = zone("Europe/Paris").unwrap();
        // 25 Oct 2026 is the autumn change in Paris: one local day later is 25 hours later.
        assert_eq!(
            days_after(at("2026-10-24T16:00:00Z"), paris, 1),
            at("2026-10-25T17:00:00Z")
        );
        // 29 Mar 2026 is the spring change: 23 hours.
        assert_eq!(
            days_after(at("2026-03-28T16:00:00Z"), paris, 1),
            at("2026-03-29T15:00:00Z")
        );
        // Zero days is the instant itself.
        assert_eq!(
            days_after(at("2026-03-28T16:00:00Z"), paris, 0),
            at("2026-03-28T16:00:00Z")
        );
    }

    #[test]
    fn a_wall_time_in_a_gap_moves_to_the_first_valid_minute_and_an_overlap_takes_the_earlier() {
        let paris = zone("Europe/Paris").unwrap();
        // 02:30 local on 28 Mar 2026 (01:30Z) plus one day is 02:30 on 29 Mar, which does not exist: 03:00 local.
        assert_eq!(
            days_after(at("2026-03-28T01:30:00Z"), paris, 1),
            at("2026-03-29T01:00:00Z")
        );
        // 02:30 local on 24 Oct (00:30Z) plus one day happens twice on 25 Oct: the first one (CEST, 00:30Z).
        assert_eq!(
            days_after(at("2026-10-24T00:30:00Z"), paris, 1),
            at("2026-10-25T00:30:00Z")
        );
    }

    #[test]
    fn a_local_day_is_23_or_25_hours_across_a_change() {
        let paris = zone("Europe/Paris").unwrap();
        let (s, e) = day_bounds(NaiveDate::from_ymd_opt(2026, 3, 29).unwrap(), paris);
        assert_eq!(
            (s, e - s),
            (at("2026-03-28T23:00:00Z"), Duration::hours(23))
        );
        let (s, e) = day_bounds(NaiveDate::from_ymd_opt(2026, 10, 25).unwrap(), paris);
        assert_eq!(
            (s, e - s),
            (at("2026-10-24T22:00:00Z"), Duration::hours(25))
        );
        // A zone whose gap swallows midnight starts the day at the end of the gap (Santiago, 6 Sep 2026: 00:00
        // jumps to 01:00).
        let santiago = zone("America/Santiago").unwrap();
        let (s, _) = day_bounds(NaiveDate::from_ymd_opt(2026, 9, 6).unwrap(), santiago);
        assert_eq!(s, at("2026-09-06T04:00:00Z"));
    }

    #[test]
    fn unknown_zones_and_days_are_refused() {
        assert!(zone("Mars/Olympus").is_err());
        let e = parse_day("2026-02-30").unwrap_err();
        assert_eq!(e.reason().code, crate::BAD_DAY);
    }
}
