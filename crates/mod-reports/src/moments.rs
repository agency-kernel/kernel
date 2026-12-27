//! Assessments of the people who serve a commitment, opened by themselves (k-assessments-auto): one at its start, one
//! midway, one at its end, those the agency lists (`volunteer_assessment.moments`; none: off).
//!
//! The agency times each moment on its own ([`When`]): on a day of the year, for who serves on that very day, or by the
//! commitment. By the commitment, the start's comes `start_after_days` after the first day, the middle's halfway, the
//! end's `end_before_days` before the last day; each stays due until the next one timed that way, so what is past is not
//! opened afterwards beside it. A start timed that way thus opens for everyone who serves when the agency turns it on,
//! however long ago they began, unless another moment timed that way has come: the setting's help says so. These days follow the commitment as it stands: moved, what is not open yet moves with it.
//!
//! Opened once a school year, and by the commitment once a commitment: what someone already has is not opened again,
//! whoever opened it, at whichever site, deleted or not. One opened since the commitment began, or for the same last
//! day, is of this commitment. The unique index of the table settles two runs at once. Between two school years nothing
//! opens; an agency that keeps none counts the years of the commitment.
use std::sync::Arc;

use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use kernel_api::{
    Clock, ConfigKey, Dir, ListQuery, Op, PortError, PortResult, Record, Records, RequestCtx,
    Settings, Uuid, Value, read, settings,
};
use manifest::Manifest;

use crate::periodic::BATCH_MAX;
use crate::{Slot, TIME_ZONE, bound, limit, roles, time, wiring};

/// The declared principal that does it (`automations.yaml`; its rights: `policies.d/volunteer_assessment.cedar`).
pub const PRINCIPAL: &str = "commitment_moments";
const MOMENTS: ConfigKey = ConfigKey("volunteer_assessment.moments");
const ROLES: ConfigKey = ConfigKey("volunteer_assessment.roles");
const AFTER: ConfigKey = ConfigKey("volunteer_assessment.start_after_days");
const BEFORE: ConfigKey = ConfigKey("volunteer_assessment.end_before_days");
/// The value of a moment's `*_timing` that puts it on the day its `*_on` names (`MM-DD`).
const FIXED: &str = "fixed_day";
/// The command an assessment is handed in with: it names the entity this opens.
const GRID: Slot = Slot("grid");
/// The label of the person on that entity: it names the table of people.
const PERSON_LABEL: &str = "person_label";
/// The table of school years.
const PERIODS: &str = "periods";

/// The fields of the module's contract with the blueprints.
mod f {
    pub const PERSON: &str = "person_id";
    pub const SITE: &str = "site_id";
    pub const KIND: &str = "kind";
    pub const YEAR: &str = "school_year";
    pub const STARTS: &str = "commitment_starts_on";
    pub const ENDS: &str = "commitment_ends_on";
    pub const USER: &str = "actor_id";
    pub const STATUS: &str = "status";
    pub const ROLES: &str = "volunteer_roles";
    pub const FROM: &str = "engagement_starts_on";
    pub const TO: &str = "engagement_ends_on";
    pub const CHANGED: &str = "updated_at";
    pub const LEFT: &str = "exited_on";
    pub const OPENED: &str = "opened_at";
}
/// What a record of a module the agency turned off answers.
const MODULE_OFF: &str = "route.not_found";
/// A person who is with the agency now.
const PRESENT: &str = "active";
const YEARS: &str = "school_year";
const PUT_AWAY: &str = "archived";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moment {
    Start,
    Middle,
    End,
}

impl Moment {
    const ALL: [Moment; 3] = [Moment::Start, Moment::Middle, Moment::End];

    pub fn as_str(self) -> &'static str {
        match self {
            Moment::Start => "start",
            Moment::Middle => "middle",
            Moment::End => "end",
        }
    }

    /// Its settings: how it is timed, and its day of the year.
    fn keys(self) -> (ConfigKey, ConfigKey) {
        match self {
            Moment::Start => (
                ConfigKey("volunteer_assessment.start_timing"),
                ConfigKey("volunteer_assessment.start_on"),
            ),
            Moment::Middle => (
                ConfigKey("volunteer_assessment.middle_timing"),
                ConfigKey("volunteer_assessment.middle_on"),
            ),
            Moment::End => (
                ConfigKey("volunteer_assessment.end_timing"),
                ConfigKey("volunteer_assessment.end_on"),
            ),
        }
    }
}

/// When a moment comes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum When {
    /// On this day of every year (`MM-DD`).
    Day(String),
    /// By the commitment's own days.
    Commitment,
}

/// The moments an agency lists, and when each comes.
#[derive(Debug, Clone)]
pub struct Plan {
    pub moments: Vec<(Moment, When)>,
    /// Days after the first day, for the start; days before the last one, for the end.
    pub after: i64,
    pub before: i64,
}

impl Plan {
    /// What is due `today` in a commitment from `first` to `last`: nothing before it begins or after its last day, and
    /// nothing for one of a single day, which no assessment takes (record rule `volunteer_assessment.days`).
    pub fn due(&self, today: NaiveDate, (first, last): (NaiveDate, NaiveDate)) -> Vec<Moment> {
        if today < first || today > last || first >= last {
            return vec![];
        }
        let from = |m: Moment| match m {
            Moment::Start => first + Duration::days(self.after),
            Moment::Middle => first + Duration::days((last - first).num_days() / 2),
            Moment::End => last - Duration::days(self.before),
        };
        let own = self.moments.iter().filter(|(_, w)| *w == When::Commitment);
        // The latest that has come: in the order of a commitment.
        let latest = own.map(|(m, _)| *m).rfind(|m| today >= from(*m));
        let day = today.format("%m-%d").to_string();
        let on = |(m, w): &(Moment, When)| match w {
            When::Day(d) => (*d == day).then_some(*m),
            When::Commitment => latest.filter(|l| l == m),
        };
        self.moments.iter().filter_map(on).collect()
    }
}

/// Whose assessments a run opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// Everyone's.
    All,
    /// The first ones of the people changed in the last so many minutes: at once, for a commitment just entered.
    Changed(i64),
}

pub struct Moments<R, S> {
    pub records: R,
    pub settings: S,
    pub clock: Arc<dyn Clock>,
    pub manifest: &'static Manifest,
}

/// What one run did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Opened {
    /// The people who got one, and which.
    pub opened: Vec<(Uuid, Moment)>,
    /// The people whose assessment failed to open, and why: tried again on the next run, and none stops the others.
    pub failed: Vec<(Uuid, String)>,
}

/// One assessment to open.
struct Due<'a> {
    table: &'a str,
    user: Uuid,
    site: Uuid,
    days: (NaiveDate, NaiveDate),
    /// When the first day begins, where the agency is.
    begins: DateTime<Utc>,
    year: i64,
    moment: Moment,
    /// Timed by the commitment: once for all of it, however many school years it spans.
    once: bool,
}

impl<R: Records, S: Settings> Moments<R, S> {
    /// Opens what is due today in one agency. `ctx` is [`PRINCIPAL`] there. Running it again opens nothing more.
    pub async fn open(&self, ctx: &RequestCtx, look: Look) -> PortResult<Opened> {
        let mut out = Opened::default();
        let plan = self.plan(ctx).await?;
        if plan.moments.is_empty() {
            return Ok(out);
        }
        let (grid, _) = bound(self.manifest, GRID)?;
        let person = grid.read_model.lookups.iter();
        let person = person.into_iter().find(|l| l.name == PERSON_LABEL);
        let people = person
            .and_then(|l| self.manifest.blueprint(&l.entity))
            .ok_or_else(|| wiring(format!("{} names no table of people", grid.entity)))?;
        let refused = format!("{}.person_not_eligible", grid.entity);

        let zone = time::zone(&settings::text(&self.settings, ctx, TIME_ZONE).await?)?;
        let now = self.clock.now(ctx.tenant);
        let today = time::local_date(now, zone);
        let who = roles(&self.settings, ctx, ROLES).await?;

        let mut serving = ListQuery::default()
            .filter(f::STATUS, Op::Eq, Value::Text(PRESENT.into()))
            .filter(f::FROM, Op::Le, Value::Date(today))
            .filter(f::TO, Op::Ge, Value::Date(today));
        if let Look::Changed(minutes) = look {
            let since = now - Duration::minutes(minutes);
            serving = serving.filter(f::CHANGED, Op::Ge, Value::Time(since));
        }
        let mut year = None;
        for p in self.all(ctx, &people.table, serving).await? {
            let held = match p.get(f::ROLES) {
                Some(Value::Json(serde_json::Value::Array(a))) => a.as_slice(),
                _ => &[],
            };
            let serves = held
                .iter()
                .any(|r| r.as_str().is_some_and(|r| who.contains(r)));
            if matches!(p.get(f::LEFT), Some(Value::Date(d)) if *d < today) {
                continue;
            }
            // Without an account nobody fills it in: it opens once they have one, if it is still due.
            let (true, Some(user)) = (serves, read::opt_uuid(&p, f::USER)?) else {
                continue;
            };
            let days = (read::date(&p, f::FROM)?, read::date(&p, f::TO)?);
            for moment in plan.due(today, days) {
                // Dates just saved never open the middle's or the end's.
                if look != Look::All && moment != Moment::Start {
                    continue;
                }
                if year.is_none() {
                    year = Some(self.year(ctx, today).await?);
                }
                let year = match year {
                    Some(Year::Of(y)) => y,
                    Some(Year::None) => year_of(today, days.0),
                    _ => return Ok(out),
                };
                let due = Due {
                    table: &grid.table,
                    user,
                    site: read::uuid(&p, f::SITE)?,
                    days,
                    begins: time::day_bounds(days.0, zone).0,
                    year,
                    moment,
                    once: plan.moments.contains(&(moment, When::Commitment)),
                };
                match self.one(ctx, &due).await {
                    Ok(true) => out.opened.push((user, moment)),
                    Ok(false) => {}
                    // The agency has turned these assessments' module off.
                    Err(PortError::Refused(r)) if r.code == MODULE_OFF => return Ok(out),
                    // They do not serve at their site any more, or not yet.
                    Err(PortError::Invalid(r) | PortError::Refused(r)) if r.code == refused => {}
                    Err(e) => out.failed.push((user, e.reason().to_string())),
                }
            }
        }
        Ok(out)
    }

    /// What the agency asks for, in the order of a commitment.
    async fn plan(&self, ctx: &RequestCtx) -> PortResult<Plan> {
        let wanted = roles(&self.settings, ctx, MOMENTS).await?;
        let mut moments = vec![];
        for m in Moment::ALL {
            if !wanted.contains(m.as_str()) {
                continue;
            }
            let (timing, on) = m.keys();
            let when = match settings::text(&self.settings, ctx, timing).await? {
                t if t == FIXED => When::Day(settings::text(&self.settings, ctx, on).await?),
                _ => When::Commitment,
            };
            moments.push((m, when));
        }
        Ok(Plan {
            moments,
            after: settings::int(&self.settings, ctx, AFTER).await?,
            before: settings::int(&self.settings, ctx, BEFORE).await?,
        })
    }

    /// The school year `today` is in, the latest one if its schools differ.
    async fn year(&self, ctx: &RequestCtx, today: NaiveDate) -> PortResult<Year> {
        let q = ListQuery::default().filter(f::KIND, Op::Eq, Value::Text(YEARS.into()));
        let mut kept = false;
        let mut first: Option<NaiveDate> = None;
        for y in self.all(ctx, PERIODS, q).await? {
            if read::text(&y, f::STATUS)? == PUT_AWAY {
                continue;
            }
            kept = true;
            let (a, z) = (read::date(&y, "starts_on")?, read::date(&y, "ends_on")?);
            if a <= today && today <= z {
                first = first.max(Some(a));
            }
        }
        Ok(match (first, kept) {
            (Some(a), _) => Year::Of(a.year().into()),
            (None, true) => Year::Between,
            (None, false) => Year::None,
        })
    }

    /// Opens it, unless they have it.
    async fn one(&self, ctx: &RequestCtx, d: &Due<'_>) -> PortResult<bool> {
        let which = Value::Text(d.moment.as_str().into());
        let theirs = || {
            ListQuery::default()
                .filter(f::PERSON, Op::Eq, Value::Uuid(d.user))
                .filter(f::KIND, Op::Eq, which.clone())
                .limit(1)
        };
        let year = theirs().filter(f::YEAR, Op::Eq, Value::Int(d.year));
        let begun = theirs().filter(f::OPENED, Op::Ge, Value::Time(d.begins));
        // Its first day corrected since, it still ends on the same one.
        let same_end = theirs().filter(f::ENDS, Op::Eq, Value::Date(d.days.1));
        let mut had = vec![year];
        if d.once {
            had.extend([begun, same_end]);
        }
        for q in had {
            if !self.records.list(ctx, d.table, q).await?.is_empty() {
                return Ok(false);
            }
        }
        let fields = Record::from([
            (f::PERSON.into(), Value::Uuid(d.user)),
            (f::SITE.into(), Value::Uuid(d.site)),
            (f::KIND.into(), which),
            (f::YEAR.into(), Value::Int(d.year)),
            (f::STARTS.into(), Value::Date(d.days.0)),
            (f::ENDS.into(), Value::Date(d.days.1)),
        ]);
        match self.records.create(ctx, d.table, fields).await {
            Ok(_) => Ok(true),
            // Another run opened it meanwhile.
            Err(PortError::Refused(r)) if r.code == "record.duplicate" => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Every record of `q`, page after page until one is empty (the platform may cut a page shorter than asked).
    async fn all(&self, ctx: &RequestCtx, table: &str, q: ListQuery) -> PortResult<Vec<Record>> {
        let page = limit(&self.settings, ctx, BATCH_MAX).await?;
        let mut q = q.order("id", Dir::Asc).limit(page);
        let mut out = vec![];
        loop {
            let rows = self.records.list(ctx, table, q.clone()).await?;
            if rows.is_empty() {
                return Ok(out);
            }
            out.extend(rows);
            q.offset = Some(u32::try_from(out.len()).unwrap_or(u32::MAX));
        }
    }
}

/// The school year of a day.
#[derive(Debug, Clone, Copy)]
enum Year {
    /// The calendar year it began in.
    Of(i64),
    /// Between two.
    Between,
    /// The agency keeps none.
    None,
}

/// The calendar year in which the year of a commitment begun on `first` that `today` is in began.
fn year_of(today: NaiveDate, first: NaiveDate) -> i64 {
    let before = (today.month(), today.day()) < (first.month(), first.day());
    i64::from(today.year()) - i64::from(before)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn by_commitment(moments: &[Moment], after: i64, before: i64) -> Plan {
        let moments = moments.iter().map(|m| (*m, When::Commitment)).collect();
        Plan {
            moments,
            after,
            before,
        }
    }

    /// Six months from 1 September: the start from the 15th, halfway on 30 November, the end from 15 February.
    #[test]
    fn each_moment_has_its_days() {
        let c = (day("2026-09-01"), day("2027-03-01"));
        let plan = by_commitment(&Moment::ALL, 14, 14);
        for (d, want) in [
            ("2026-08-31", vec![]),
            ("2026-09-14", vec![]),
            ("2026-09-15", vec![Moment::Start]),
            ("2026-11-29", vec![Moment::Start]),
            ("2026-11-30", vec![Moment::Middle]),
            ("2027-02-14", vec![Moment::Middle]),
            ("2027-02-15", vec![Moment::End]),
            ("2027-03-01", vec![Moment::End]),
            ("2027-03-02", vec![]),
        ] {
            assert_eq!(plan.due(day(d), c), want, "{d}");
        }
        // One day alone has nothing to assess.
        let day_of = (day("2026-09-15"), day("2026-09-15"));
        let none = by_commitment(&Moment::ALL, 0, 0).due(day_of.0, day_of);
        assert_eq!(none, vec![], "A COMMITMENT OF ONE DAY");
        // Alone, the start stays due until the last day.
        let start = by_commitment(&[Moment::Start], 14, 14);
        assert_eq!(start.due(day("2027-03-01"), c), vec![Moment::Start]);
    }

    /// On its day of the year, and for who serves that very day; one timed by the commitment is due beside it.
    #[test]
    fn a_day_of_the_year_is_that_day_alone() {
        let mut plan = by_commitment(&[Moment::Start], 0, 14);
        let on = |m, d: &str| (m, When::Day(d.into()));
        plan.moments.push(on(Moment::Middle, "02-15"));
        plan.moments.push(on(Moment::End, "06-01"));
        let c = (day("2026-09-01"), day("2027-06-01"));
        let both = vec![Moment::Start, Moment::Middle];
        assert_eq!(plan.due(day("2027-02-15"), c), both);
        assert_eq!(plan.due(day("2027-02-16"), c), vec![Moment::Start]);
        assert_eq!(
            plan.due(day("2027-06-01"), c),
            vec![Moment::Start, Moment::End]
        );
        let late = (day("2027-02-16"), day("2027-05-31"));
        assert_eq!(plan.due(day("2027-02-15"), late), vec![]);
        assert_eq!(plan.due(day("2027-06-01"), late), vec![]);
    }

    /// The years of a commitment, for an agency that keeps no school years.
    #[test]
    fn the_years_of_a_commitment() {
        let first = day("2026-10-01");
        for (d, y) in [
            ("2026-10-01", 2026),
            ("2027-09-30", 2026),
            ("2027-10-01", 2027),
        ] {
            assert_eq!(year_of(day(d), first), y, "{d}");
        }
    }
}
