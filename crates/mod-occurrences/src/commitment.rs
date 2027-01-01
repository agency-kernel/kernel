//! A tutor's sessions are planned within the dates of their commitment (k-series-follow-engagement), where the agency says so
//! (`occurrence.within_commitment`): a new session, a new or extended series and a session moved to another day are
//! refused on a day before it starts or after it ends. A session already there may be edited on its day.
//!
//! The person record is read with the caller's own view: dates the caller may not see, like none declared, bound nothing.
//! A record without dates (the same person as a parent) takes nothing from the one that has them.
//!
//! A session of a pair stays within the pair's own last day too (`commitment_ends_on`), under the same setting. Extending
//! the pair moves that day itself. Not covered, for either: the `move` command on its own, the children a joint session
//! takes along, and a pair the caller may not see.
use std::collections::BTreeSet;

use chrono::{DateTime, NaiveDate, Utc};
use kernel_api::{
    ConfigKey, ListQuery, Op, PortError, PortResult, Reason, Record, Records, RequestCtx, Settings,
    Uuid, Value, Write,
};
use manifest::Manifest;

use crate::checks::WINDOWS_READ_MAX;
use crate::checks::opt_date;
use crate::engagement::{PERSON, dates_of};
use crate::pairs::COMMITMENT_END;
use crate::series::{Planner, Series};
use crate::{Occurrence, recurrence, settings};

const WITHIN: ConfigKey = ConfigKey("occurrence.within_commitment");
const START: &str = "starts_at";

/// Who a session is planned for: its school, its tutor and its pair, when it has one whose last day binds it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Whose {
    pub site: Uuid,
    pub tutor: Uuid,
    pub pair: Option<Uuid>,
}

/// Where a tutor's person record is: its table and the field holding their user id. And where their pairs are.
#[derive(Debug, Clone)]
pub struct People {
    pub(crate) table: String,
    pub(crate) user: String,
    pub(crate) pairs: String,
}

impl People {
    /// From the relation of the pair to its tutor's person record.
    pub fn of(m: &Manifest) -> PortResult<Self> {
        let pair = m
            .blueprint(crate::BLUEPRINT)
            .and_then(|b| b.field(crate::PAIR_FIELD)?.ref_to.as_deref())
            .and_then(|e| m.blueprint(e));
        let to = pair.and_then(|b| b.relations.get(PERSON));
        let table = to.and_then(|r| m.blueprint(&r.entity)).map(|b| &b.table);
        match (to, table, pair) {
            (Some(r), Some(table), Some(pair)) => Ok(Self {
                table: table.clone(),
                user: r.to.clone(),
                pairs: pair.table.clone(),
            }),
            _ => Err(PortError::Internal("a pair names no person record".into())),
        }
    }

    /// Refuses the first of `days` that no person record of the tutor allows, or that is past the last day of the pair
    /// (`occurrence.outside_commitment`).
    pub(crate) async fn check(
        &self,
        (records, set): (&impl Records, &impl Settings),
        ctx: &RequestCtx,
        whose: Whose,
        days: &BTreeSet<NaiveDate>,
    ) -> PortResult<()> {
        if days.is_empty() || !settings::bool_at(set, ctx, WITHIN, whose.site).await? {
            return Ok(());
        }
        let max = settings::int(set, ctx, WINDOWS_READ_MAX).await?;
        let q = ListQuery::default()
            .filter(&self.user, Op::Eq, Value::Uuid(whose.tutor))
            .limit(u32::try_from(max).unwrap_or(u32::MAX));
        let rows = records.list(ctx, &self.table, q).await?;
        let mut spans = rows
            .iter()
            .map(dates_of)
            .collect::<PortResult<Vec<(Option<NaiveDate>, Option<NaiveDate>)>>>()?;
        spans.retain(|s| *s != (None, None));
        let pair_ends = self.pair_ends(records, ctx, whose.pair).await?;
        let allowed = |d: &NaiveDate| {
            let holds = |(from, to): &(Option<NaiveDate>, Option<NaiveDate>)| {
                from.is_none_or(|f| f <= *d) && to.is_none_or(|t| *d <= t)
            };
            pair_ends.is_none_or(|t| *d <= t) && (spans.is_empty() || spans.iter().any(holds))
        };
        match days.iter().find(|d| !allowed(d)) {
            None => Ok(()),
            Some(d) => Err(PortError::Refused(
                Reason::new("occurrence.outside_commitment").with("day", d.to_string()),
            )),
        }
    }

    /// The last day of `pair`, as the caller sees it.
    async fn pair_ends(
        &self,
        records: &impl Records,
        ctx: &RequestCtx,
        pair: Option<Uuid>,
    ) -> PortResult<Option<NaiveDate>> {
        let Some(pair) = pair else {
            return Ok(None);
        };
        let q = ListQuery::default().filter("id", Op::Eq, Value::Uuid(pair));
        match records.list(ctx, &self.pairs, q.limit(1)).await?.first() {
            Some(p) => opt_date(p, COMMITMENT_END),
            None => Ok(None),
        }
    }
}

/// When the session a write plans starts, and ends where the write says it; none for a write that moves no session.
fn slot(w: &Write) -> Option<(DateTime<Utc>, Option<DateTime<Utc>>)> {
    let (entity, set): (_, &Record) = match w {
        Write::Create { entity, fields } | Write::Update { entity, fields, .. } => (entity, fields),
        Write::Command { entity, inputs, .. } => (entity, inputs),
        Write::Deliver(_) | Write::Timer(_) | Write::Person { .. } | Write::File { .. } => {
            return None;
        }
    };
    let time = |f: &str| match set.get(f) {
        Some(Value::Time(t)) if entity == crate::ENTITY => Some(*t),
        _ => None,
    };
    Some((time(START)?, time("ends_at")))
}

impl<R: Records, S: Settings> Planner<R, S> {
    /// [`People::check`] for the sessions of `s` that `writes` plan on a day it has none of `had` on; and
    /// [`crate::open::check`] when they give one another time than those of `had`, a longer one, or the series a later
    /// last day; and [`Self::in_mode`] when they plan one more. Any refusal is told only to who may write `writes`: they run first, rolled back.
    pub(crate) async fn within(
        &self,
        ctx: &RequestCtx,
        s: &Series,
        had: &[Occurrence],
        writes: &[Write],
    ) -> PortResult<()> {
        match self.within_dates(ctx, s, had, writes).await {
            Err(why) => {
                self.records.dry_run(ctx, writes.to_vec()).await?;
                Err(why)
            }
            ok => ok,
        }
    }

    async fn within_dates(
        &self,
        ctx: &RequestCtx,
        s: &Series,
        had: &[Occurrence],
        writes: &[Write],
    ) -> PortResult<()> {
        let tz = recurrence::zone(&s.time_zone)?;
        let day = |t| recurrence::local(t, tz).date();
        let slots: Vec<_> = writes.iter().filter_map(slot).collect();
        let holds = |o: &Occurrence, (from, to): &(DateTime<Utc>, Option<DateTime<Utc>>)| {
            o.starts_at == *from && to.is_none_or(|t| t <= o.ends_at)
        };
        let new = |x: &(DateTime<Utc>, _)| !had.iter().any(|o| holds(o, x));
        let runs_on = |w: &Write| {
            matches!(w, Write::Update { entity, fields, .. } if entity == crate::series::ENTITY
                && matches!(fields.get("until_on"), Some(Value::Date(d)) if s.until_on.is_some_and(|u| u < *d)))
        };
        if slots.iter().any(new) || writes.iter().any(runs_on) {
            self.open(ctx, s).await?;
        }
        let plans =
            |w: &Write| matches!(w, Write::Create { entity, .. } if entity == crate::ENTITY);
        if writes.iter().any(plans) {
            self.in_mode(ctx, s).await?;
        }
        let had: BTreeSet<NaiveDate> = had.iter().map(|o| day(o.starts_at)).collect();
        let days = slots
            .into_iter()
            .map(|(from, _)| day(from))
            .filter(|d| !had.contains(d))
            .collect();
        let whose = Whose {
            site: s.site_id,
            tutor: s.provider_id,
            pair: s.engagement_id,
        };
        let with = (&self.records, &self.settings);
        People::of(self.manifest)?
            .check(with, ctx, whose, &days)
            .await
    }

    /// [`crate::open::check`] at the school of `s`.
    pub(crate) async fn open(&self, ctx: &RequestCtx, s: &Series) -> PortResult<()> {
        let kind = self.of_kind(s, "kind");
        let at = (s.site_id, kind.as_str());
        crate::open::check(&self.records, &self.settings, self.calendar, ctx, at).await
    }

    /// [`crate::open::in_mode`] for everyone the sessions of `s` are planned with. Asked when it plans one more, never of
    /// those it has.
    pub(crate) async fn in_mode(&self, ctx: &RequestCtx, s: &Series) -> PortResult<()> {
        let mut named = vec![("provider_id", s.provider_id)];
        named.extend(s.beneficiary_id.map(|b| ("beneficiary_id", b)));
        named.extend(s.roster.iter().map(|r| ("participants", r.party_id)));
        let mode = s.delivery_mode.clone();
        let mode = mode.unwrap_or_else(|| self.of_kind(s, "delivery_mode"));
        let kind = self.of_kind(s, "kind");
        let people = People::of(self.manifest)?;
        let with = (&self.records, &self.settings);
        crate::open::in_mode(&people, with, ctx, (&kind, &mode), &named).await
    }

    /// The text `field` that every session of `s` holds: its own, or the blueprint's default.
    pub(crate) fn of_kind(&self, s: &Series, field: &str) -> String {
        match s.context.get(field) {
            Some(Value::Text(k)) => k.clone(),
            _ => (self.manifest.blueprint(crate::series::BLUEPRINT))
                .and_then(|b| crate::default_text(b, field))
                .unwrap_or_default(),
        }
    }
}
