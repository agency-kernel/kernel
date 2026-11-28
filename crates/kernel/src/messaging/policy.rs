//! Pure rules of the dispatcher: quiet hours (retry backoff is in `crate::lease`). Their parameters come from declared config keys
//! (`messaging.quiet_hours_*`), never from literals here.
use chrono::{DateTime, NaiveTime, TimeDelta, TimeZone, Utc};
use chrono_tz::Tz;

/// `HH:MM`.
pub(crate) fn parse_hhmm(s: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(s, "%H:%M").ok()
}

/// If `now` falls in the quiet window `[start, end)` of the zone (the window may span midnight), the instant it
/// ends; otherwise `None`. `start == end` means no quiet hours.
pub(crate) fn quiet_until(
    now: DateTime<Utc>,
    tz: Tz,
    start: NaiveTime,
    end: NaiveTime,
) -> Option<DateTime<Utc>> {
    if start == end {
        return None;
    }
    let local = now.with_timezone(&tz);
    let t = local.time();
    let inside = if start < end {
        start <= t && t < end
    } else {
        t >= start || t < end
    };
    if !inside {
        return None;
    }
    let mut day = local.date_naive();
    if t >= end {
        day = day.succ_opt()?;
    }
    // The end of the window in a DST gap is the first valid instant after it.
    let mut wall = day.and_time(end);
    for _ in 0..4 {
        if let Some(i) = tz.from_local_datetime(&wall).earliest() {
            return Some(i.with_timezone(&Utc));
        }
        wall += TimeDelta::minutes(30);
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
        parse_hhmm(s).unwrap()
    }

    #[test]
    fn quiet_hours_span_midnight_in_the_tenant_zone() {
        let tz: Tz = "Europe/Paris".parse().unwrap();
        // 22:30 Paris (21:30Z in winter): held until 08:00 Paris the next day.
        assert_eq!(
            quiet_until(at("2026-12-01T21:30:00Z"), tz, hm("21:00"), hm("08:00")),
            Some(at("2026-12-02T07:00:00Z"))
        );
        // 06:00 Paris: held until 08:00 the same day.
        assert_eq!(
            quiet_until(at("2026-12-02T05:00:00Z"), tz, hm("21:00"), hm("08:00")),
            Some(at("2026-12-02T07:00:00Z"))
        );
        // 12:00 Paris: free.
        assert_eq!(
            quiet_until(at("2026-12-02T11:00:00Z"), tz, hm("21:00"), hm("08:00")),
            None
        );
        // The same instant in UTC is outside the window: the zone matters.
        assert_eq!(
            quiet_until(
                at("2026-12-01T20:30:00Z"),
                Tz::UTC,
                hm("21:00"),
                hm("08:00")
            ),
            None
        );
        // Same-day window and "no quiet hours".
        assert!(
            quiet_until(
                at("2026-12-02T13:00:00Z"),
                Tz::UTC,
                hm("12:00"),
                hm("14:00")
            )
            .is_some()
        );
        assert!(
            quiet_until(
                at("2026-12-02T13:00:00Z"),
                Tz::UTC,
                hm("12:00"),
                hm("12:00")
            )
            .is_none()
        );
        assert!(parse_hhmm("25:00").is_none());
    }

    #[test]
    fn quiet_hours_follow_daylight_saving_changes() {
        let tz: Tz = "Europe/Paris".parse().unwrap();
        // Night before the spring change: 08:00 is already summer time (06:00Z, not 07:00Z).
        assert_eq!(
            quiet_until(at("2027-03-27T21:30:00Z"), tz, hm("21:00"), hm("08:00")),
            Some(at("2027-03-28T06:00:00Z"))
        );
        // A window ending at 02:30, which does not exist that night: the first valid instant after it, 03:00.
        assert_eq!(
            quiet_until(at("2027-03-27T22:00:00Z"), tz, hm("21:00"), hm("02:30")),
            Some(at("2027-03-28T01:00:00Z"))
        );
        // Autumn: 02:30 happens twice; the window ends at the first one.
        assert_eq!(
            quiet_until(at("2026-10-24T22:00:00Z"), tz, hm("21:00"), hm("02:30")),
            Some(at("2026-10-25T00:30:00Z"))
        );
        // Night before the autumn change: 08:00 is winter time again (07:00Z).
        assert_eq!(
            quiet_until(at("2026-10-24T20:30:00Z"), tz, hm("21:00"), hm("08:00")),
            Some(at("2026-10-25T07:00:00Z"))
        );
    }
}
