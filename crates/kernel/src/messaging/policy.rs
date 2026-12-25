//! Pure rules of the dispatcher: quiet hours (retry backoff is in `crate::lease`) and the wall times of a message's
//! instants. Their parameters come from declared config keys (`messaging.quiet_hours_*`, `tenant.time_zone`), never
//! from literals here.
use std::collections::BTreeMap;

use chrono::{DateTime, NaiveTime, TimeDelta, TimeZone, Utc};
use chrono_tz::Tz;
use manifest::FieldType;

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

/// A message's params with each instant the step declares (`timestamp`) as the agency's wall time and its zone's
/// name (`2026-12-01 17:00 (Europe/Paris)`, k-timezone-badge part C), never the stored UTC value: a person reads the
/// agency's time and knows which it is. With the reader's own zone (k-reader-time-zone), their wall time follows
/// where it differs from the agency's at that instant (`2026-12-01 17:00 (Europe/Paris), 11:00 (America/New_York)`),
/// with its date when the day differs. A value that is not an instant, and every other param, is left as it is.
/// The date is written in the reader's language's pattern (`date`, from `DateFormats`), the time as `HH:MM`.
pub(crate) fn local_times(
    params: serde_json::Value,
    payload: &BTreeMap<String, FieldType>,
    tz: Tz,
    reader: Option<Tz>,
    date: &str,
) -> serde_json::Value {
    let serde_json::Value::Object(mut m) = params else {
        return params;
    };
    for (name, ty) in payload {
        if *ty != FieldType::Timestamp {
            continue;
        }
        let Some(at) = m
            .get(name)
            .and_then(|v| v.as_str())
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        else {
            continue;
        };
        let here = at.with_timezone(&tz);
        let mut text = wall(&here, Some(date));
        if let Some(r) = reader {
            let theirs = at.with_timezone(&r);
            if theirs.naive_local() != here.naive_local() {
                let other_day = theirs.date_naive() != here.date_naive();
                text = format!("{text}, {}", wall(&theirs, other_day.then_some(date)));
            }
        }
        m.insert(name.clone(), serde_json::Value::String(text));
    }
    serde_json::Value::Object(m)
}

/// `2026-12-01 17:00 (Europe/Paris)` with the date in `date`'s pattern, or `17:00 (Europe/Paris)` without one. In the
/// fall-back hour, where the wall time happens twice, its offset is named too (`2027-10-31 02:30 +01:00
/// (Europe/Paris)`, rev1 kmob #114 NIT 1).
fn wall(at: &DateTime<Tz>, date: Option<&str>) -> String {
    let tz = at.timezone();
    let local = at.naive_local();
    let mut s = match date {
        Some(d) => format!("{} {}", at.format(d), at.format("%H:%M")),
        None => at.format("%H:%M").to_string(),
    };
    if matches!(
        tz.from_local_datetime(&local),
        chrono::LocalResult::Ambiguous(..)
    ) {
        s = format!("{s} {}", at.format("%:z"));
    }
    format!("{s} ({})", tz.name())
}

/// Each language's message date pattern (`format.message_date`, rev1 kmob #114 NIT 2), read once from the pack: a
/// reader's language by RFC 4647 lookup, as their other labels, else English's, else `YYYY-MM-DD`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct DateFormats {
    by_language: BTreeMap<String, String>,
}

/// The date a language declares none for.
pub(crate) const ISO_DATE: &str = "%Y-%m-%d";

impl DateFormats {
    pub(crate) fn from_manifest(m: &manifest::Manifest) -> Self {
        Self {
            by_language: m
                .languages()
                .into_iter()
                .filter_map(|l| {
                    let p = m.label_in(manifest::i18n::MESSAGE_DATE, Some(l))?;
                    Some((l.to_string(), manifest::i18n::message_date_format(p)?))
                })
                .collect(),
        }
    }

    pub(crate) fn for_reader(&self, locale: Option<&str>) -> &str {
        let mut tag = locale.and_then(manifest::i18n::canonical_tag);
        while let Some(t) = tag {
            if let Some(f) = self.by_language.get(&t) {
                return f;
            }
            tag = t.rsplit_once('-').map(|(rest, _)| rest.to_string());
        }
        self.by_language.get("en").map_or(ISO_DATE, String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_instant_reads_the_agency_wall_time_and_its_zone() {
        let paris: Tz = "Europe/Paris".parse().unwrap();
        let payload = BTreeMap::from([
            ("starts_at".to_string(), FieldType::Timestamp),
            ("title".to_string(), FieldType::Text),
        ]);
        let p = serde_json::json!({ "starts_at": "2027-01-12T15:00:00Z", "title": "2027-01-12T15:00:00Z", "extra": 1 });
        assert_eq!(
            local_times(p, &payload, paris, None, ISO_DATE),
            serde_json::json!({ "starts_at": "2027-01-12 16:00 (Europe/Paris)", "title": "2027-01-12T15:00:00Z", "extra": 1 }),
            "only the declared instants are rewritten"
        );
        // the summer-time change: 29 March 2027 is on summer time in Paris, two hours ahead of UTC
        let p = serde_json::json!({ "starts_at": "2027-03-29T15:00:00Z" });
        assert_eq!(
            local_times(p, &payload, paris, None, ISO_DATE)["starts_at"],
            "2027-03-29 17:00 (Europe/Paris)"
        );
        // another day in the agency's zone
        let p = serde_json::json!({ "starts_at": "2027-01-12T23:30:00Z" });
        assert_eq!(
            local_times(p, &payload, paris, None, ISO_DATE)["starts_at"],
            "2027-01-13 00:30 (Europe/Paris)"
        );
        // not an instant, or not there: left as it is
        let p = serde_json::json!({ "starts_at": "soon" });
        assert_eq!(local_times(p.clone(), &payload, paris, None, ISO_DATE), p);
        assert_eq!(
            local_times(serde_json::json!({}), &payload, paris, None, ISO_DATE),
            serde_json::json!({})
        );
    }

    /// k-reader-time-zone: the reader's own wall time follows where it differs from the agency's, at that instant.
    #[test]
    fn a_message_instant_also_reads_the_readers_own_time_where_it_differs() {
        let paris: Tz = "Europe/Paris".parse().unwrap();
        let ny: Tz = "America/New_York".parse().unwrap();
        let payload = BTreeMap::from([("starts_at".to_string(), FieldType::Timestamp)]);
        let read = |s: &str, reader: Option<Tz>| {
            local_times(
                serde_json::json!({ "starts_at": s }),
                &payload,
                paris,
                reader,
                ISO_DATE,
            )["starts_at"]
                .clone()
        };
        assert_eq!(
            read("2026-12-01T16:00:00Z", Some(ny)),
            "2026-12-01 17:00 (Europe/Paris), 11:00 (America/New_York)",
            "AN OVERSEAS READER READS THEIR OWN TIME TOO"
        );
        // 14 to 28 March 2027: New York is on summer time, Paris not yet, five hours apart instead of six
        assert_eq!(
            read("2027-03-20T16:00:00Z", Some(ny)),
            "2027-03-20 17:00 (Europe/Paris), 12:00 (America/New_York)"
        );
        // their day differs: their date is named
        let tokyo: Tz = "Asia/Tokyo".parse().unwrap();
        assert_eq!(
            read("2026-12-01T16:00:00Z", Some(tokyo)),
            "2026-12-01 17:00 (Europe/Paris), 2026-12-02 01:00 (Asia/Tokyo)"
        );
        // the same wall time (the agency's zone, or another zone with the same clock): nothing more
        assert_eq!(
            read("2026-12-01T16:00:00Z", Some(paris)),
            "2026-12-01 17:00 (Europe/Paris)"
        );
        let berlin: Tz = "Europe/Berlin".parse().unwrap();
        assert_eq!(
            read("2026-12-01T16:00:00Z", Some(berlin)),
            "2026-12-01 17:00 (Europe/Paris)"
        );
        assert_eq!(
            read("2026-12-01T16:00:00Z", None),
            "2026-12-01 17:00 (Europe/Paris)"
        );
    }

    /// rev1 kmob #114 NIT 2: the date reads in the reader's language's pattern, theirs and the agency's alike; a
    /// language the pack declares none for reads English's, else ISO; a malformed pattern is refused at load.
    #[test]
    fn a_message_date_reads_in_the_readers_language() {
        let paris: Tz = "Europe/Paris".parse().unwrap();
        let tokyo: Tz = "Asia/Tokyo".parse().unwrap();
        let payload = BTreeMap::from([("starts_at".to_string(), FieldType::Timestamp)]);
        let dates = DateFormats {
            by_language: BTreeMap::from([("fr".to_string(), "%d/%m/%Y".to_string())]),
        };
        let read = |locale: Option<&str>, reader: Option<Tz>| {
            local_times(
                serde_json::json!({ "starts_at": "2026-12-01T16:00:00Z" }),
                &payload,
                paris,
                reader,
                dates.for_reader(locale),
            )["starts_at"]
                .clone()
        };
        assert_eq!(
            read(Some("fr-CA"), Some(tokyo)),
            "01/12/2026 17:00 (Europe/Paris), 02/12/2026 01:00 (Asia/Tokyo)",
            "A FRENCH READER READS THEIR LANGUAGE'S DATES"
        );
        assert_eq!(read(Some("de"), None), "2026-12-01 17:00 (Europe/Paris)");
        assert_eq!(read(None, None), "2026-12-01 17:00 (Europe/Paris)");
        let en = DateFormats {
            by_language: BTreeMap::from([("en".to_string(), "%m/%d/%Y".to_string())]),
        };
        assert_eq!(
            en.for_reader(Some("de")),
            "%m/%d/%Y",
            "English's, for a language without one"
        );
        assert_eq!(
            manifest::i18n::message_date_format("DD/MM/YYYY").as_deref(),
            Some("%d/%m/%Y")
        );
        assert_eq!(
            manifest::i18n::message_date_format("YYYY.MM.DD").as_deref(),
            Some("%Y.%m.%d")
        );
        for bad in ["DD/MM", "YYYY-MM-DD-DD", "%Y-%m-%d", "DD MM YYYY h", ""] {
            assert_eq!(
                manifest::i18n::message_date_format(bad),
                None,
                "{bad:?} IS REFUSED"
            );
        }
    }

    /// rev1 kmob #114 NIT 1: 31 October 2027, 02:30 happens twice in Paris; the offset says which.
    #[test]
    fn a_wall_time_of_the_fall_back_hour_names_its_offset() {
        let paris: Tz = "Europe/Paris".parse().unwrap();
        let payload = BTreeMap::from([("starts_at".to_string(), FieldType::Timestamp)]);
        let read = |s: &str| {
            local_times(
                serde_json::json!({ "starts_at": s }),
                &payload,
                paris,
                None,
                ISO_DATE,
            )["starts_at"]
                .clone()
        };
        assert_eq!(
            read("2027-10-31T00:30:00Z"),
            "2027-10-31 02:30 +02:00 (Europe/Paris)",
            "THE FIRST 02:30 NAMES ITS OFFSET"
        );
        assert_eq!(
            read("2027-10-31T01:30:00Z"),
            "2027-10-31 02:30 +01:00 (Europe/Paris)"
        );
        assert_eq!(
            read("2027-10-31T02:30:00Z"),
            "2027-10-31 03:30 (Europe/Paris)",
            "an hour that happens once names none"
        );
    }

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
