//! Extending the sessions of a pair (f-pair-extend): the series that serve one pair run on to a later last day, and the
//! pair's commitment end follows. Only a clash on the same slot blocks a date: that date is left out and reported with
//! what it clashes with, and every other date is planned. (The extension of one series, [`Planner::extend`], is all or
//! nothing.) A series the extension would take past `series.max_occurrences` refuses it whole; one whose school period ends
//! first stops there and is reported. A paused pair extends as an active one; an ended pair is read-only and gains nothing.
//!
//! Everything runs with the caller's own rights: they change the pair, its series and create the sessions, or nothing
//! is written. A blocked date keeps no key, so extending again once the slot is free plans it.
use std::collections::BTreeSet;

use chrono::{DateTime, NaiveDate, Utc};
use kernel_api::{
    ConfigKey, Dir, ListQuery, Op, PortError, PortResult, Reason, Record, RecordId, Records,
    RequestCtx, Settings, Uuid, Value, Write, read,
};

use manifest::Blueprint;

use crate::checks::opt_date;
use crate::series::{ENTITY, Planner, Series, create_occurrence, planned, update, with_roster};
use crate::{Occurrence, Run, SERIES_READ_MAX, of_series, settings};

/// Pairs one request may extend.
const MAX_PAIRS: ConfigKey = ConfigKey("series.extend_max_pairs");
pub(crate) const COMMITMENT_END: &str = "commitment_ends_on";
/// Rounds of finding the taken slots before the last refusal is answered (a slot taken, or a row changed, meanwhile).
pub(crate) const ROUNDS: usize = 3;

/// A date left out because its slot is taken.
#[derive(Debug, Clone, PartialEq)]
pub struct Blocked {
    pub series_id: Uuid,
    pub starts_at: DateTime<Utc>,
    /// The overlap rule's refusal: the clashes the caller may see, and how many they may not.
    pub why: Reason,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Extended {
    pub added: Vec<Occurrence>,
    pub blocked: Vec<Blocked>,
    /// The series whose period ends before the day asked, with the period's last day: nothing is planned past it.
    pub stopped: Vec<(Uuid, NaiveDate)>,
}

/// What running series on takes ([`Planner::run_on`]).
pub(crate) struct RunOn {
    pub writes: Vec<Write>,
    pub blocked: Vec<Blocked>,
    pub stopped: Vec<(Uuid, NaiveDate)>,
}

/// One session to create, with the series it belongs to (its position in the caller's list).
struct Planned {
    series: usize,
    starts_at: DateTime<Utc>,
    fields: Record,
}

impl<R: Records, S: Settings> Planner<R, S> {
    /// Extends the pair's series to `until_on` (see the module doc). Never shortens: a series or a commitment that ends
    /// later keeps its end, and an open one stays open.
    pub async fn extend_pair(
        &self,
        ctx: &RequestCtx,
        pair: RecordId,
        until_on: NaiveDate,
    ) -> PortResult<Extended> {
        let mut round = 1;
        loop {
            match self.extend_pair_once(ctx, pair, until_on).await {
                Err(PortError::Refused(r)) if round < ROUNDS && self.moved_on(&r) => round += 1,
                done => return done,
            }
        }
    }

    /// Whether a refusal says that another write came in between: a stale row, a session made meanwhile, or a slot
    /// taken since the clashes were listed. The first refusal is the cause; the ones after it may only follow from it
    /// (the roster of a session that was not created).
    pub(crate) fn moved_on(&self, r: &Reason) -> bool {
        ["record.stale", "record.duplicate"].contains(&r.code.as_str())
            || Some(r.code.as_str()) == self.overlap()
    }

    /// The reason the pack's overlap rule refuses a session with.
    fn overlap(&self) -> Option<&str> {
        let b = self.manifest.blueprint(crate::BLUEPRINT)?;
        b.conflicts.as_ref().map(|c| c.refused.as_str())
    }

    async fn extend_pair_once(
        &self,
        ctx: &RequestCtx,
        pair: RecordId,
        until_on: NaiveDate,
    ) -> PortResult<Extended> {
        let target = self.pairs_blueprint()?;
        let row = self.records.get(ctx, &target.table, pair).await?;
        let ends = opt_date(&row, COMMITMENT_END)?;
        let later = ends.is_some_and(|e| e < until_on);
        let end = if later { Some(until_on) } else { ends };
        // The pair is written with the version read, even when its end stays. First on its own, rolled back: whoever may
        // not change it, and an ended pair (read-only), are refused before anything is said of its sessions.
        let write = update(
            &target.table,
            pair,
            read::int(&row, manifest::VERSION)?,
            Record::from([(
                COMMITMENT_END.to_string(),
                end.map_or(Value::Null, Value::Date),
            )]),
        );
        self.records.dry_run(ctx, vec![write.clone()]).await?;
        // Nothing to extend, or nothing the caller may see (told alike): the pair's end does not move on its own.
        let series = self.series_by(ctx, crate::PAIR_FIELD, pair.0).await?;
        if series.is_empty() {
            return Err(PortError::refused("series.none_for_pair"));
        }
        let to: Vec<(Series, NaiveDate)> = series.iter().map(|s| (s.clone(), until_on)).collect();
        let on = self.run_on(ctx, &to).await?;
        let mut done = Extended {
            added: vec![],
            blocked: on.blocked,
            stopped: on.stopped,
        };
        if !on.writes.is_empty() || later {
            // Again with the rest: a pair ended or changed since refuses the whole extension.
            let mut writes = vec![write];
            for s in &series {
                let own = |w: &&Write| matches!(w, Write::Create { fields, .. } if fields.get("series_id") == Some(&Value::Uuid(s.id.0)));
                // The pair's own last day moves with them.
                let mut s = s.clone();
                s.engagement_id = None;
                let own: Vec<Write> = on.writes.iter().filter(own).cloned().collect();
                self.within(ctx, &s, &[], &own).await?;
            }
            writes.extend(on.writes);
            done.added = self.commit(ctx, writes).await?;
        }
        Ok(done)
    }

    /// The writes that run each series on to its day: their last day and the sessions missing, the taken slots left out.
    pub(crate) async fn run_on(
        &self,
        ctx: &RequestCtx,
        series: &[(Series, NaiveDate)],
    ) -> PortResult<RunOn> {
        let mut moved = vec![];
        let mut plan = vec![];
        let mut stopped = vec![];
        let mut shut = None;
        for (i, (s, until_on)) in series.iter().enumerate() {
            let until_on = *until_on;
            let occ = of_series(&self.records, &self.settings, ctx, s.id.0).await?;
            let have = occ.iter().filter_map(|o| o.original_start).collect();
            let used = self.lineage_count(ctx, s).await? + planned(&occ);
            let next = Series {
                until_on: Some(until_on),
                ..s.clone()
            };
            let (fresh, cut) = self.fresh_within(ctx, &next, &have, used).await?;
            if let Some(max) = cut {
                return Err(PortError::Refused(
                    Reason::new("series.too_long")
                        .with("max", i64::try_from(max).unwrap_or(i64::MAX)),
                ));
            }
            let period = self.periods().get(ctx, RecordId(s.period_id)).await?;
            if period.ends_on < until_on {
                stopped.push((s.id.0, period.ends_on));
            }
            for fields in fresh {
                plan.push(Planned {
                    series: i,
                    starts_at: read::time(&fields, "starts_at")?,
                    fields,
                });
            }
            let later = s.until_on.is_some_and(|u| u < until_on);
            // No caller runs a series on at a school that is not open.
            if later || plan.iter().any(|p: &Planned| p.series == i) {
                shut = shut.or(self.open(ctx, s).await.err());
            }
            if later {
                let r = Record::from([("until_on".to_string(), Value::Date(until_on))]);
                moved.push(update(ENTITY, s.id, s.version, r));
            }
        }
        let blocked = self.blocked(ctx, series, &mut plan).await?;
        let mut writes = moved;
        for p in plan {
            writes.extend(with_roster(&series[p.series].0, vec![p.fields]));
        }
        // Told only to whoever may run them on, as in `within`.
        if let Some(why) = shut {
            self.records.dry_run(ctx, writes).await?;
            return Err(why);
        }
        Ok(RunOn {
            writes,
            blocked,
            stopped,
        })
    }

    /// The blueprint of the pairs sessions serve.
    pub(crate) fn pairs_blueprint(&self) -> PortResult<&'static Blueprint> {
        self.manifest
            .blueprint(crate::BLUEPRINT)
            .and_then(|b| b.field(crate::PAIR_FIELD)?.ref_to.as_deref())
            .and_then(|e| self.manifest.blueprint(e))
            .ok_or_else(|| PortError::Internal("sessions name no pair".into()))
    }

    /// The series still generating whose `field` is `of` (a pair's, a tutor's), under the caller's view of them. The earlier part of a split stops where the
    /// next one starts, whatever its last day.
    pub(crate) async fn series_by(
        &self,
        ctx: &RequestCtx,
        field: &str,
        of: Uuid,
    ) -> PortResult<Vec<Series>> {
        let max = settings::int(&self.settings, ctx, SERIES_READ_MAX).await?;
        let mut q = ListQuery::default()
            .filter(field, Op::Eq, Value::Uuid(of))
            .order("starts_at", Dir::Asc)
            .limit(u32::try_from(max).unwrap_or(u32::MAX));
        if let Some(initial) = self.blueprint_series_initial() {
            q = q.filter("status", Op::Eq, Value::Text(initial.to_string()));
        }
        self.records
            .list(ctx, ENTITY, q)
            .await?
            .iter()
            .map(Series::from_record)
            .collect()
    }

    /// Takes the sessions whose slot is taken out of `plan` and returns them: the creations run together, with every
    /// check, and are rolled back. Any other refusal is the extension's.
    async fn blocked(
        &self,
        ctx: &RequestCtx,
        series: &[(Series, NaiveDate)],
        plan: &mut Vec<Planned>,
    ) -> PortResult<Vec<Blocked>> {
        if plan.is_empty() {
            return Ok(vec![]);
        }
        let tries: Vec<Write> = plan
            .iter()
            .map(|p| create_occurrence(p.fields.clone()))
            .collect();
        let r = match Run::Preview.writes(&self.records, ctx, tries).await {
            Ok(_) => return Ok(vec![]),
            Err(PortError::Refused(r)) => r,
            Err(e) => return Err(e),
        };
        let all = r.clone().each();
        if all.iter().any(|x| Some(x.code.as_str()) != self.overlap()) {
            return Err(PortError::Refused(r));
        }
        let mut out = vec![];
        let mut taken = BTreeSet::new();
        for mut why in all {
            // A single write is refused without a position.
            let at = why.params.remove("write").and_then(|w| w.as_u64());
            let at = usize::try_from(at.unwrap_or(0)).unwrap_or(usize::MAX);
            let p = plan
                .get(at)
                .ok_or_else(|| PortError::Internal("a clash names no session".into()))?;
            taken.insert(at);
            out.push(Blocked {
                series_id: series[p.series].0.id.0,
                starts_at: p.starts_at,
                why,
            });
        }
        let mut i = 0;
        plan.retain(|_| {
            i += 1;
            !taken.contains(&(i - 1))
        });
        Ok(out)
    }

    /// Extends each pair on its own: one refused keeps none of the others back. Refused as a whole when there are none
    /// or more than the tenant allows. An outage ends the request; sending it again plans only what is missing.
    pub async fn extend_pairs(
        &self,
        ctx: &RequestCtx,
        pairs: &[Uuid],
        until_on: NaiveDate,
    ) -> PortResult<Vec<(Uuid, PortResult<Extended>)>> {
        let max = settings::int(&self.settings, ctx, MAX_PAIRS).await?;
        if pairs.is_empty() || i64::try_from(pairs.len()).unwrap_or(i64::MAX) > max {
            return Err(PortError::Invalid(
                Reason::new("bulk.item_count").with("max", max),
            ));
        }
        let mut out = vec![];
        for p in pairs {
            match self.extend_pair(ctx, RecordId(*p), until_on).await {
                Err(e @ (PortError::Internal(_) | PortError::Unavailable(_))) => return Err(e),
                done => out.push((*p, done)),
            }
        }
        Ok(out)
    }
}
