//! The daily report of each school, opened by itself (k-daily-school-report): one per site that has a session on the
//! local day, once the agency's hour has come, on the days of the week it lists (`daily_report.*`; off by default).
//!
//! It stays due until the end of that day, and for an hour at least (an hour set just before midnight): turned on or
//! moved earlier in the day, it opens then; a day gone by is never made up for. A session called off does not count, nor
//! one archived by then, which its readers no longer see. A site is the unit the session is held at, whatever its kind.
//! The unique index of the table settles two runs at once.
use std::collections::BTreeSet;
use std::sync::Arc;

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveTime, Utc, Weekday};
use chrono_tz::Tz;
use kernel_api::{
    Clock, ConfigKey, ListQuery, Op, PortError, PortResult, Record, Records, RequestCtx, Settings,
    Uuid, Value, read, settings,
};
use manifest::Manifest;

use crate::{MODULE_OFF, Slot, TIME_ZONE, bound, digest, every, f, roles, time, wiring};

/// The declared principal that does it (`automations.yaml`; its rights: `policies.d/daily_report.cedar`).
pub const PRINCIPAL: &str = "school_days";
const ON: ConfigKey = ConfigKey("daily_report.on");
const AT: ConfigKey = ConfigKey("daily_report.at");
const DAYS: ConfigKey = ConfigKey("daily_report.days");
/// The command a daily report is completed with: it names the entity this opens.
const DAY_NOTE: Slot = Slot("day_note");
const DAY: &str = "day";

/// The days of the week as the setting names them.
fn day_name(d: Weekday) -> &'static str {
    match d {
        Weekday::Mon => "monday",
        Weekday::Tue => "tuesday",
        Weekday::Wed => "wednesday",
        Weekday::Thu => "thursday",
        Weekday::Fri => "friday",
        Weekday::Sat => "saturday",
        Weekday::Sun => "sunday",
    }
}

/// How long a report stays due at least: the worker looks every few minutes, so one set at 23:59 opens after midnight.
const DUE_FOR: Duration = Duration::hours(1);

/// The day whose reports are due `now`, where the agency is: today, from its hour on, or the day before within
/// [`DUE_FOR`] of its hour.
fn due(now: DateTime<Utc>, tz: Tz, at: NaiveTime, days: &BTreeSet<String>) -> Option<NaiveDate> {
    let now = now.with_timezone(&tz).naive_local();
    let today = now.date();
    let day = if now.time() >= at {
        today
    } else {
        today
            .pred_opt()
            .filter(|d| now - d.and_time(at) < DUE_FOR)?
    };
    days.contains(day_name(day.weekday())).then_some(day)
}

pub struct Daily<R, S> {
    pub records: R,
    pub settings: S,
    pub clock: Arc<dyn Clock>,
    pub manifest: &'static Manifest,
}

/// What one run did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Opened {
    /// The sites whose report opened.
    pub opened: Vec<Uuid>,
    /// The sites whose report failed to open, and why: tried again on the next run, and none stops the others.
    pub failed: Vec<(Uuid, String)>,
}

impl<R: Records, S: Settings> Daily<R, S> {
    /// Opens what is due today in one agency. `ctx` is [`PRINCIPAL`] there. Running it again opens nothing more.
    pub async fn open(&self, ctx: &RequestCtx) -> PortResult<Opened> {
        match self.open_today(ctx).await {
            // The agency has turned the module off.
            Err(PortError::Refused(r)) if r.code == MODULE_OFF => Ok(Opened::default()),
            r => r,
        }
    }

    async fn open_today(&self, ctx: &RequestCtx) -> PortResult<Opened> {
        let mut out = Opened::default();
        if self.settings.setting(ctx, ON).await? != serde_json::Value::Bool(true) {
            return Ok(out);
        }
        let at = settings::text(&self.settings, ctx, AT).await?;
        let at = NaiveTime::parse_from_str(&at, "%H:%M")
            .map_err(|_| wiring(format!("config {}: {at} is no time", AT.0)))?;
        let days = roles(&self.settings, ctx, DAYS).await?;
        let zone = time::zone(&settings::text(&self.settings, ctx, TIME_ZONE).await?)?;
        let Some(day) = due(self.clock.now(ctx.tenant), zone, at, &days) else {
            return Ok(out);
        };
        let (note, _) = bound(self.manifest, DAY_NOTE)?;
        let (sessions, status, off) = digest::called_off(self.manifest)?;
        let (from, to) = time::day_bounds(day, zone);
        let q = ListQuery::default()
            .filter(f::STARTS, Op::Ge, Value::Time(from))
            .filter(f::STARTS, Op::Lt, Value::Time(to));
        let mut sites = BTreeSet::new();
        for s in every(&self.records, &self.settings, ctx, sessions, q).await? {
            if read::text(&s, status)? != off {
                sites.insert(read::uuid(&s, f::SITE)?);
            }
        }
        if sites.is_empty() {
            return Ok(out);
        }
        let q = ListQuery::default().filter(DAY, Op::Eq, Value::Date(day));
        for r in every(&self.records, &self.settings, ctx, &note.table, q).await? {
            sites.remove(&read::uuid(&r, f::SITE)?);
        }
        for site in sites {
            let fields = Record::from([
                (f::SITE.into(), Value::Uuid(site)),
                (DAY.into(), Value::Date(day)),
            ]);
            match self.records.create(ctx, &note.table, fields).await {
                Ok(_) => out.opened.push(site),
                // Another run opened it meanwhile.
                Err(PortError::Refused(r)) if r.code == "record.duplicate" => {}
                Err(e) => out.failed.push((site, e.reason().to_string())),
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// From the hour on, that local day alone, and only on the days listed; the hour is the local one all year round.
    #[test]
    fn due_from_its_local_hour_on_its_days() {
        let tz: Tz = "Europe/Paris".parse().unwrap();
        let at = NaiveTime::from_hms_opt(18, 0, 0).unwrap();
        let days = BTreeSet::from(["friday".to_string(), "sunday".to_string()]);
        for (now, want) in [
            ("2026-10-23T15:59:59Z", None),
            ("2026-10-23T16:00:00Z", Some("2026-10-23")),
            ("2026-10-23T21:59:59Z", Some("2026-10-23")),
            // Saturday there, still Friday in UTC.
            ("2026-10-23T22:00:00Z", None),
            // The clocks went back in the night: 18:00 is now 17:00 UTC.
            ("2026-10-25T16:59:59Z", None),
            ("2026-10-25T17:00:00Z", Some("2026-10-25")),
        ] {
            let got = due(now.parse().unwrap(), tz, at, &days);
            assert_eq!(got, want.map(|d| d.parse().unwrap()), "{now}");
        }
        // An hour set just before midnight: due for an hour, into the day after, which is not one of its days.
        let late = NaiveTime::from_hms_opt(23, 59, 0).unwrap();
        for (now, want) in [
            ("2026-10-23T21:58:59Z", None),
            ("2026-10-23T22:58:59Z", Some("2026-10-23")),
            ("2026-10-23T22:59:00Z", None),
        ] {
            let got = due(now.parse().unwrap(), tz, late, &days);
            assert_eq!(got, want.map(|d| d.parse().unwrap()), "LATE HOUR {now}");
        }
    }
}
