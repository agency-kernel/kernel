//! The series of a tutor follow the dates of their commitment (k-series-follow-engagement): when its end moves later, the
//! series that ended with it run on to the new day; when it moves earlier, those that ran past it stop there and their
//! sessions to come are cancelled. Sessions that have started are never touched, and a series that ends earlier for its
//! own reason keeps its end; one whose pair has a last day of its own runs on to that day at most.
//!
//! The dates and everything that follows are one unit of work, with the caller's own rights. The agency's setting
//! `series.follow_engagement` says whether the series follow at all, at once, or only once staff confirm what they were
//! shown (nothing is written before). A session cancelled here gives its date back to the series, so a later extension
//! plans it again.
use std::collections::{BTreeMap, BTreeSet};

use chrono::{NaiveDate, TimeDelta};
use kernel_api::{
    ConfigKey, Dir, ListQuery, Op, PortError, PortResult, Reason, Record, RecordId, Records,
    RequestCtx, Settings, Uuid, Value, Write, read,
};

use crate::checks::opt_date;
use crate::pairs::{COMMITMENT_END, Extended, ROUNDS};
use crate::series::{ENTITY, Planner, Series, update};
use crate::{Occurrence, SERIES_READ_MAX, of_series, recurrence, settings};

const FOLLOW: ConfigKey = ConfigKey("series.follow_engagement");
const STARTS: &str = "engagement_starts_on";
const MONTHS: &str = "engagement_months";
const AGREED: &str = "engagement_custom_end_on";
/// The end the person's blueprint works out from those: the agreed one, else the months.
const ENDS: &str = "engagement_ends_on";
/// The pair's relation to its tutor's person record.
pub(crate) const PERSON: &str = "provider_person";

/// The dates asked, and whether the caller confirms what follows from them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dates {
    pub starts_on: Option<NaiveDate>,
    pub months: Option<u32>,
    /// An end agreed with the person: it wins over the months.
    pub agreed_end_on: Option<NaiveDate>,
    pub confirm: bool,
    /// How many cancellations the caller was shown: refused when there are now more or fewer.
    pub cancelled: Option<usize>,
}

/// The first and last day of the commitment on a person record; none where it says nothing.
pub(crate) fn dates_of(row: &Record) -> PortResult<(Option<NaiveDate>, Option<NaiveDate>)> {
    Ok((opt_date(row, STARTS)?, opt_date(row, ENDS)?))
}

/// What the new dates did, or would do while `applied` is false.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Followed {
    pub ends_on: Option<NaiveDate>,
    pub applied: bool,
    pub extended: Extended,
    pub cancelled: Vec<Occurrence>,
}

impl<R: Records, S: Settings> Planner<R, S> {
    /// Writes the commitment dates of `person` and moves their series (see the module doc).
    pub async fn set_engagement(
        &self,
        ctx: &RequestCtx,
        person: RecordId,
        dates: Dates,
    ) -> PortResult<Followed> {
        let mut round = 1;
        loop {
            match self.set_engagement_once(ctx, person, dates).await {
                Err(PortError::Refused(r)) if round < ROUNDS && self.moved_on(&r) => round += 1,
                done => return done,
            }
        }
    }

    async fn set_engagement_once(
        &self,
        ctx: &RequestCtx,
        person: RecordId,
        dates: Dates,
    ) -> PortResult<Followed> {
        let pairs = self.pairs_blueprint()?;
        let to = pairs
            .relations
            .get(PERSON)
            .ok_or_else(|| PortError::Internal("a pair names no person record".into()))?;
        let people = self
            .manifest
            .blueprint(&to.entity)
            .ok_or_else(|| PortError::Internal(format!("no blueprint {}", to.entity)))?;
        let row = self.records.get(ctx, &people.table, person).await?;
        let set = Record::from([
            (
                STARTS.to_string(),
                dates.starts_on.map_or(Value::Null, Value::Date),
            ),
            (
                MONTHS.to_string(),
                dates.months.map_or(Value::Null, |m| Value::Int(m.into())),
            ),
            (
                AGREED.to_string(),
                dates.agreed_end_on.map_or(Value::Null, Value::Date),
            ),
        ]);
        let mut writes = vec![update(
            &people.table,
            person,
            read::int(&row, manifest::VERSION)?,
            set,
        )];
        // On its own first, rolled back: whoever may not change the record is refused before anything is said of sessions.
        let new = self.records.dry_run(ctx, writes.clone()).await?;
        let before = opt_date(&row, ENDS)?;
        let end = match new.first() {
            Some(r) => opt_date(r, ENDS)?,
            None => None,
        };
        let mode = settings::text(&self.settings, ctx, FOLLOW).await?;
        let mut out = Followed {
            ends_on: end,
            applied: mode != "propose" || dates.confirm,
            ..Followed::default()
        };
        let mut gone = BTreeSet::new();
        let mut pairs_moved = vec![];
        if let (Some(end), Some(user), true) = (end, read::opt_uuid(&row, &to.to)?, mode != "off") {
            let past = |d: Option<NaiveDate>| d.is_some_and(|d| d > end);
            let followed = |d: Option<NaiveDate>| d.is_some() && d == before && d < Some(end);
            // The pairs move with the tutor's end, but one that ends before it for its own reason keeps its day.
            let mut own = BTreeMap::new();
            for p in self.live_pairs(ctx, user).await? {
                let d = opt_date(&p, COMMITMENT_END)?;
                if past(d) || followed(d) {
                    pairs_moved.push(update(
                        &pairs.table,
                        RecordId(read::uuid(&p, "id")?),
                        read::int(&p, manifest::VERSION)?,
                        Record::from([(COMMITMENT_END.to_string(), Value::Date(end))]),
                    ));
                } else if let Some(d) = d {
                    own.insert(read::uuid(&p, "id")?, d);
                }
            }
            let to = |s: &Series| {
                let pair = s.engagement_id.and_then(|p| own.get(&p));
                pair.map_or(end, |d| end.min(*d))
            };
            let series = self.series_by(ctx, "provider_id", user).await?;
            let (on, rest): (Vec<Series>, Vec<Series>) =
                series.into_iter().partition(|s| followed(s.until_on));
            let mut longer: Vec<(Series, NaiveDate)> = vec![];
            for s in on {
                let to = to(&s);
                let Some(last) = s.until_on.filter(|u| *u < to) else {
                    continue;
                };
                // The tutor's dates are theirs at every school: a series at one that is not open stops where it does, and
                // so does one with someone who no longer takes part in its mode.
                let mut runs = self.open(ctx, &s).await;
                if runs.is_ok() {
                    runs = self.in_mode(ctx, &s).await;
                }
                match runs {
                    Ok(()) => longer.push((s, to)),
                    Err(PortError::Refused(_)) => out.extended.stopped.push((s.id.0, last)),
                    Err(e) => return Err(e),
                }
            }
            let on = self.run_on(ctx, &longer).await?;
            writes.extend(on.writes);
            out.extended.blocked = on.blocked;
            out.extended.stopped.extend(on.stopped);
            for s in &rest {
                let cut = self.cut(ctx, s, end).await?;
                for w in &cut {
                    if let Write::Command { id, .. } = w {
                        gone.insert(id.0);
                    }
                }
                writes.extend(cut);
            }
            writes.extend(pairs_moved);
        }
        if dates.cancelled.is_some_and(|n| n != gone.len()) {
            return Err(PortError::Refused(
                Reason::new("series.cancels_changed")
                    .with("count", i64::try_from(gone.len()).unwrap_or(i64::MAX)),
            ));
        }
        let done = if out.applied {
            self.commit(ctx, writes).await?
        } else {
            let recs = self.records.dry_run(ctx, writes.clone()).await?;
            recs.iter()
                .zip(&writes)
                .filter(|(_, w)| {
                    matches!(w, Write::Create { entity, .. } | Write::Command { entity, .. } if entity == crate::ENTITY)
                })
                .map(|(r, _)| Occurrence::from_record(r))
                .collect::<PortResult<Vec<_>>>()?
        };
        for o in done {
            if !gone.contains(&o.id.0) {
                out.extended.added.push(o);
            } else {
                // Written twice (its date given back, then cancelled): the last state is the one told.
                out.cancelled.retain(|c| c.id != o.id);
                out.cancelled.push(o);
            }
        }
        Ok(out)
    }

    /// The writes that stop `s` at `end`: its last day, and its planned sessions to come after it cancelled. None when
    /// it stops before anyway.
    async fn cut(&self, ctx: &RequestCtx, s: &Series, end: NaiveDate) -> PortResult<Vec<Write>> {
        let period = self.periods().get(ctx, RecordId(s.period_id)).await?;
        if s.until_on.unwrap_or(period.ends_on) <= end {
            return Ok(vec![]);
        }
        let last = Record::from([("until_on".to_string(), Value::Date(end))]);
        let mut out = vec![update(ENTITY, s.id, s.version, last)];
        let after =
            recurrence::day_start(end + TimeDelta::days(1), recurrence::zone(&s.time_zone)?);
        let now = self.now(ctx);
        let initial = self
            .manifest
            .blueprint(crate::BLUEPRINT)
            .and_then(|b| b.lifecycle.as_ref());
        for o in of_series(&self.records, &self.settings, ctx, s.id.0).await? {
            let open = initial.is_none_or(|l| o.status == l.initial);
            if o.starts_at < after || o.starts_at <= now || !open {
                continue;
            }
            // Its date goes back to the series, then it is cancelled: the pack tells by that order that nobody
            // cancelled it (occurrence.yaml, `cancel_counted_at`).
            let free = Record::from([("original_start".to_string(), Value::Null)]);
            out.push(update(crate::ENTITY, o.id, o.version, free));
            out.push(self.void(o.id));
        }
        Ok(out)
    }

    /// The tutor's pairs that may still change, as the caller sees them.
    async fn live_pairs(&self, ctx: &RequestCtx, user: Uuid) -> PortResult<Vec<Record>> {
        let pairs = self.pairs_blueprint()?;
        let max = settings::int(&self.settings, ctx, SERIES_READ_MAX).await?;
        let q = ListQuery::default()
            .filter("provider_id", Op::Eq, Value::Uuid(user))
            .order("starts_on", Dir::Desc)
            .limit(u32::try_from(max).unwrap_or(u32::MAX));
        let mut rows = self.records.list(ctx, &pairs.table, q).await?;
        if let Some(l) = &pairs.lifecycle {
            rows.retain(|r| read::text(r, &l.field).is_ok_and(|s| !l.read_only.contains(&s)));
        }
        Ok(rows)
    }
}
