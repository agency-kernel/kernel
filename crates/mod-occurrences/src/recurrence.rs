//! Pure recurrence expansion: an RFC 5545 rule in an IANA zone, bounded by a horizon, minus exceptions and closed
//! days. Wall time is kept across DST changes (the rule runs in the series' zone; instants come out in UTC).
//!
//! One gap policy for every generated instant (the rule engine's): a wall time the zone skips on some day (spring
//! change) is moved forward by the gap, an ambiguous one (autumn change) takes the earlier instant. A day's
//! boundary is its first valid instant ([`day_start`]), so a zone whose change swallows midnight still has one.
//! Only an edit that names a wall time the zone skips is refused ([`instant`]): the user asked for that time.
use std::collections::BTreeSet;

use chrono::{
    DateTime, Datelike, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, TimeZone, Timelike, Utc,
};
use chrono_tz::Tz;
use kernel_api::{PortError, PortResult, Reason};

/// What a monthly rule does on a day the month does not have (the 31st in April).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortMonth {
    /// RFC 5545: no occurrence that month.
    Skip,
    /// The month's last day instead.
    LastDay,
}

impl ShortMonth {
    pub fn parse(s: &str) -> Self {
        if s == "last_day" {
            ShortMonth::LastDay
        } else {
            ShortMonth::Skip
        }
    }
}

pub fn zone(name: &str) -> PortResult<Tz> {
    name.parse::<Tz>().map_err(|_| {
        PortError::Invalid(Reason::new("series.time_zone_invalid").with("time_zone", name))
    })
}

/// Local wall time of an instant in a zone.
pub fn local(at: DateTime<Utc>, tz: Tz) -> NaiveDateTime {
    at.with_timezone(&tz).naive_local()
}

/// The instant of a wall time in a zone. Ambiguous times (autumn change) take the earlier instant; a time the
/// zone skips (spring change) is refused.
pub fn instant(local: NaiveDateTime, tz: Tz) -> PortResult<DateTime<Utc>> {
    tz.from_local_datetime(&local)
        .earliest()
        .map(|t| t.with_timezone(&Utc))
        .ok_or_else(|| {
            PortError::Invalid(
                Reason::new("series.start_nonexistent").with("local_start", local.to_string()),
            )
        })
}

/// The first instant of a local day: midnight, or the first valid instant after it when a DST change skips
/// midnight (zones that change at 00:00).
pub fn day_start(d: NaiveDate, tz: Tz) -> DateTime<Utc> {
    let mut t = d.and_time(NaiveTime::MIN);
    // A change skips at most a few hours; a whole day is a safe bound.
    for _ in 0..=24 * 60 {
        if let Some(x) = tz.from_local_datetime(&t).earliest() {
            return x.with_timezone(&Utc);
        }
        t += TimeDelta::minutes(1);
    }
    // No zone skips a whole day at a minute's resolution; take the UTC reading rather than fail.
    d.and_time(NaiveTime::MIN).and_utc()
}

/// The instant of a generated wall time, under the set's gap policy: the wall time itself when it exists (the
/// earlier one when ambiguous), else the day's start plus the time as a duration (moved forward by the gap), as
/// the rule engine does for the rule's own instants.
pub fn wall_instant(d: NaiveDate, time: NaiveTime, tz: Tz) -> DateTime<Utc> {
    match tz.from_local_datetime(&d.and_time(time)).earliest() {
        Some(x) => x.with_timezone(&Utc),
        None => day_start(d, tz) + (time - NaiveTime::MIN),
    }
}

fn bad_rule(detail: impl ToString) -> PortError {
    PortError::Invalid(Reason::new("series.rrule_invalid").with("detail", detail.to_string()))
}

/// Checks the rule text (`FREQ=...;...`, no DTSTART) and applies the short-month policy for monthly rules that
/// start on the 29th, 30th or 31st without their own day selection.
pub fn normalise(rrule: &str, start_day: u32, short: ShortMonth) -> PortResult<String> {
    let rule = rrule
        .trim()
        .trim_start_matches("RRULE:")
        .to_ascii_uppercase();
    if rule.is_empty() || rule.contains('\n') || rule.contains("DTSTART") || rule.contains("TZID") {
        return Err(bad_rule(
            "give FREQ=...; the start and zone are fields of the series",
        ));
    }
    let parts: Vec<&str> = rule.split(';').collect();
    let has = |k: &str| parts.iter().any(|p| p.starts_with(&format!("{k}=")));
    if !has("FREQ") {
        return Err(bad_rule("FREQ is required"));
    }
    // A series repeats at most daily; several sessions a day are a daily (or coarser) rule with BYHOUR and
    // BYMINUTE. A sub-daily FREQ is refused, not run: the set's gap policy pins each rule's wall time, which only
    // means something for a rule whose instances are days apart (review F4).
    if let Some(f) = parts
        .iter()
        .find_map(|p| p.strip_prefix("FREQ="))
        .filter(|f| !DAY_OR_COARSER.contains(f))
    {
        return Err(PortError::Invalid(
            Reason::new("series.frequency_unsupported").with("freq", f),
        ));
    }
    if short == ShortMonth::LastDay
        && parts.contains(&"FREQ=MONTHLY")
        && start_day >= 29
        && !has("BYMONTHDAY")
        && !has("BYDAY")
        && !has("BYSETPOS")
    {
        let days: Vec<String> = (28..=start_day).map(|d| d.to_string()).collect();
        return Ok(format!("{rule};BYMONTHDAY={};BYSETPOS=-1", days.join(",")));
    }
    Ok(rule)
}

/// The frequency a rule text names, in lower case, when it is one a series may use.
pub fn frequency(rrule: &str) -> Option<String> {
    let rule = rrule
        .trim()
        .trim_start_matches("RRULE:")
        .to_ascii_uppercase();
    let f = rule.split(';').find_map(|p| p.strip_prefix("FREQ="))?;
    DAY_OR_COARSER.contains(&f).then(|| f.to_ascii_lowercase())
}

/// The frequencies a series may use: a day apart or more.
pub const DAY_OR_COARSER: [&str; 4] = ["DAILY", "WEEKLY", "MONTHLY", "YEARLY"];

pub struct Expansion<'a> {
    /// The first occurrence's wall time in `tz` (its date may be a DST change day; its time may not exist there).
    pub start: NaiveDateTime,
    pub tz: Tz,
    /// Normalised rule (see [`normalise`]).
    pub rule: &'a str,
    /// Generation stops before this instant.
    pub horizon_end: DateTime<Utc>,
    pub exdates: &'a BTreeSet<DateTime<Utc>>,
    /// Local dates (in `tz`) with no occurrence.
    pub closed_days: &'a BTreeSet<NaiveDate>,
    pub max: usize,
}

/// Starts of the series, oldest first, at most `max`.
pub fn expand(e: &Expansion<'_>) -> PortResult<Vec<DateTime<Utc>>> {
    // The rule starts at the first day's first valid instant and its wall time is pinned with BYHOUR, BYMINUTE and
    // BYSECOND (unless the rule sets its own), so a start whose wall time the zone skips or repeats is handled by
    // the gap policy like every later instance, never refused by the parser.
    let day = local(day_start(e.start.date(), e.tz), e.tz);
    let parts: Vec<&str> = e.rule.split(';').collect();
    let has = |k: &str| parts.iter().any(|p| p.starts_with(&format!("{k}=")));
    let daily = parts
        .iter()
        .find_map(|p| p.strip_prefix("FREQ="))
        .is_some_and(|f| DAY_OR_COARSER.contains(&f));
    if !daily {
        // `normalise` refuses these; never thin a sub-daily rule to one instance a day.
        return Err(bad_rule("FREQ must be DAILY or coarser"));
    }
    let mut rule = e.rule.to_string();
    let t = e.start.time();
    for (k, v) in [
        ("BYHOUR", t.hour()),
        ("BYMINUTE", t.minute()),
        ("BYSECOND", t.second()),
    ] {
        if !has(k) {
            rule.push_str(&format!(";{k}={v}"));
        }
    }
    let text = format!(
        "DTSTART;TZID={}:{}\nRRULE:{}",
        e.tz.name(),
        day.format("%Y%m%dT%H%M%S"),
        rule
    );
    let set: rrule::RRuleSet = text.parse().map_err(bad_rule)?;
    let rtz = rrule::Tz::Tz(e.tz);
    let limit = u16::try_from(e.max.saturating_add(e.exdates.len() + e.closed_days.len()))
        .unwrap_or(u16::MAX);
    let res = set.before(e.horizon_end.with_timezone(&rtz)).all(limit);
    let mut out = vec![];
    for d in res.dates {
        let utc = d.with_timezone(&Utc);
        if utc >= e.horizon_end || e.exdates.contains(&utc) {
            continue;
        }
        let day = d.with_timezone(&e.tz).date_naive();
        if e.closed_days.contains(&day) {
            continue;
        }
        out.push(utc);
        if out.len() >= e.max {
            break;
        }
    }
    Ok(out)
}

/// The day of month of an instant in a zone (for the short-month policy).
pub fn day_of_month(at: DateTime<Utc>, tz: Tz) -> u32 {
    at.with_timezone(&tz).day()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Timelike;

    fn at(tz: Tz, y: i32, m: u32, d: u32, h: u32) -> DateTime<Utc> {
        instant(
            NaiveDate::from_ymd_opt(y, m, d)
                .unwrap()
                .and_time(NaiveTime::from_hms_opt(h, 0, 0).unwrap()),
            tz,
        )
        .unwrap()
    }

    #[test]
    fn weekly_keeps_wall_time_across_dst() {
        let tz = zone("Europe/Paris").unwrap();
        let start = at(tz, 2026, 10, 12, 17);
        let none = BTreeSet::new();
        let days = BTreeSet::new();
        let v = expand(&Expansion {
            start: local(start, tz),
            tz,
            rule: &normalise("FREQ=WEEKLY", 12, ShortMonth::Skip).unwrap(),
            horizon_end: at(tz, 2026, 11, 10, 0),
            exdates: &none,
            closed_days: &days,
            max: 100,
        })
        .unwrap();
        // 12, 19, 26 Oct, 2 and 9 Nov.
        assert_eq!(v.len(), 5);
        for s in &v {
            assert_eq!(local(*s, tz).hour(), 17);
        }
        // 15:00 UTC in summer time, 16:00 UTC after the change on 25 Oct.
        assert_eq!(v[1].hour(), 15);
        assert_eq!(v[2].hour(), 16);
    }

    #[test]
    fn monthly_31st_policies() {
        let tz = zone("Europe/Paris").unwrap();
        let start = at(tz, 2026, 10, 31, 10);
        let none = BTreeSet::new();
        let days = BTreeSet::new();
        let run = |short| {
            expand(&Expansion {
                start: local(start, tz),
                tz,
                rule: &normalise("FREQ=MONTHLY", 31, short).unwrap(),
                horizon_end: at(tz, 2027, 3, 1, 0),
                exdates: &none,
                closed_days: &days,
                max: 100,
            })
            .unwrap()
            .iter()
            .map(|d| local(*d, tz).date())
            .collect::<Vec<_>>()
        };
        let d = |m, dd| NaiveDate::from_ymd_opt(if m >= 10 { 2026 } else { 2027 }, m, dd).unwrap();
        assert_eq!(run(ShortMonth::Skip), vec![d(10, 31), d(12, 31), d(1, 31)]);
        assert_eq!(
            run(ShortMonth::LastDay),
            vec![d(10, 31), d(11, 30), d(12, 31), d(1, 31), d(2, 28)]
        );
    }

    /// Review F1: zones whose change skips midnight still have a day start (the first valid instant).
    #[test]
    fn day_start_survives_a_change_at_midnight() {
        for (zone, day, first) in [
            // Chile starts summer time at 00:00 on 6 Sep 2026; Egypt at 00:00 on 24 Apr 2026.
            ("America/Santiago", (2026, 9, 6), "2026-09-06T01:00:00"),
            ("Africa/Cairo", (2026, 4, 24), "2026-04-24T01:00:00"),
            ("Europe/Paris", (2026, 9, 6), "2026-09-06T00:00:00"),
        ] {
            let tz = zone.parse::<Tz>().unwrap();
            let d = NaiveDate::from_ymd_opt(day.0, day.1, day.2).unwrap();
            assert_eq!(
                local(day_start(d, tz), tz).to_string().replace(' ', "T"),
                first,
                "{zone}"
            );
        }
    }

    /// Review F2: one gap policy for every instant of a set: a wall time the zone skips moves forward by the gap,
    /// whether it is the rule's first instance, a later one or an explicit date; nothing is refused.
    #[test]
    fn a_start_in_a_dst_gap_follows_the_gap_policy() {
        let tz = zone("Europe/Berlin").unwrap();
        let gap_day = NaiveDate::from_ymd_opt(2027, 3, 28).unwrap();
        let wall = NaiveTime::from_hms_opt(2, 30, 0).unwrap();
        let (none, days) = (BTreeSet::new(), BTreeSet::new());
        let v = expand(&Expansion {
            start: gap_day.and_time(wall),
            tz,
            rule: "FREQ=WEEKLY",
            horizon_end: at(tz, 2027, 4, 12, 0),
            exdates: &none,
            closed_days: &days,
            max: 10,
        })
        .unwrap();
        let shown: Vec<String> = v.iter().map(|d| local(*d, tz).to_string()).collect();
        assert_eq!(
            shown,
            [
                "2027-03-28 03:30:00",
                "2027-04-04 02:30:00",
                "2027-04-11 02:30:00"
            ]
        );
        assert_eq!(
            wall_instant(gap_day, wall, tz),
            v[0],
            "explicit dates: same policy"
        );
        // A wall time that exists is itself; an ambiguous one is the earlier instant.
        let autumn = NaiveDate::from_ymd_opt(2026, 10, 25).unwrap();
        assert_eq!(
            wall_instant(autumn, wall, tz),
            tz.from_local_datetime(&autumn.and_time(wall))
                .earliest()
                .unwrap()
                .with_timezone(&Utc)
        );
    }

    /// Review F4: a sub-daily rule is refused with its own code, never thinned to one instance a day by the
    /// wall-time pin; several sessions a day are a daily rule with BYHOUR, which keeps every one.
    #[test]
    fn sub_daily_rules_are_refused_and_byhour_keeps_every_instance() {
        for f in ["HOURLY", "MINUTELY", "SECONDLY"] {
            match normalise(&format!("FREQ={f};COUNT=4"), 5, ShortMonth::Skip) {
                Err(PortError::Invalid(r)) => {
                    assert_eq!(r.code, "series.frequency_unsupported");
                }
                other => panic!("{f} accepted: {other:?}"),
            }
        }
        let tz = zone("Europe/Berlin").unwrap();
        let start = NaiveDate::from_ymd_opt(2026, 10, 5)
            .unwrap()
            .and_hms_opt(9, 0, 0)
            .unwrap();
        let rule = normalise("FREQ=DAILY;BYHOUR=9,11;COUNT=4", 5, ShortMonth::Skip).unwrap();
        let (none, days) = (BTreeSet::new(), BTreeSet::new());
        let v = expand(&Expansion {
            start,
            tz,
            rule: &rule,
            horizon_end: at(tz, 2026, 11, 1, 0),
            exdates: &none,
            closed_days: &days,
            max: 10,
        })
        .unwrap();
        let shown: Vec<String> = v.iter().map(|d| local(*d, tz).to_string()).collect();
        assert_eq!(
            shown,
            [
                "2026-10-05 09:00:00",
                "2026-10-05 11:00:00",
                "2026-10-06 09:00:00",
                "2026-10-06 11:00:00"
            ]
        );
    }

    #[test]
    fn rules_are_checked() {
        assert!(
            normalise(
                "DTSTART:20260101T000000\nRRULE:FREQ=DAILY",
                1,
                ShortMonth::Skip
            )
            .is_err()
        );
        assert!(normalise("INTERVAL=2", 1, ShortMonth::Skip).is_err());
        assert!(zone("Mars/Olympus").is_err());
        let tz = zone("Europe/Paris").unwrap();
        // 02:30 does not exist on 29 Mar 2026 in Paris.
        let skipped = NaiveDate::from_ymd_opt(2026, 3, 29)
            .unwrap()
            .and_hms_opt(2, 30, 0)
            .unwrap();
        assert!(instant(skipped, tz).is_err());
    }
}
