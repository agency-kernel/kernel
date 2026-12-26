//! A tutor's sessions are planned within the dates of their commitment (k-series-follow-engagement), where the agency says so
//! (`occurrence.within_commitment`): a new session, a new or extended series and a session moved to another day are
//! refused on a day before it starts or after it ends. A session already there may be edited on its day.
//!
//! The person record is read with the caller's own view: dates the caller may not see, like none declared, bound nothing.
//! A record without dates (the same person as a parent) takes nothing from the one that has them.
use std::collections::BTreeSet;

use chrono::{DateTime, NaiveDate, Utc};
use kernel_api::{
    ConfigKey, ListQuery, Op, PortError, PortResult, Reason, Record, Records, RequestCtx, Settings,
    Uuid, Value, Write,
};
use manifest::Manifest;

use crate::checks::WINDOWS_READ_MAX;
use crate::engagement::{PERSON, dates_of};
use crate::series::{Planner, Series};
use crate::{Occurrence, recurrence, settings};

const WITHIN: ConfigKey = ConfigKey("occurrence.within_commitment");
const START: &str = "starts_at";

/// Where a tutor's person record is: its table and the field holding their user id.
#[derive(Debug, Clone)]
pub struct People {
    pub(crate) table: String,
    pub(crate) user: String,
}

impl People {
    /// From the relation of the pair to its tutor's person record.
    pub fn of(m: &Manifest) -> PortResult<Self> {
        let to = m
            .blueprint(crate::BLUEPRINT)
            .and_then(|b| b.field(crate::PAIR_FIELD)?.ref_to.as_deref())
            .and_then(|e| m.blueprint(e)?.relations.get(PERSON));
        let table = to.and_then(|r| m.blueprint(&r.entity)).map(|b| &b.table);
        match (to, table) {
            (Some(r), Some(table)) => Ok(Self {
                table: table.clone(),
                user: r.to.clone(),
            }),
            _ => Err(PortError::Internal("a pair names no person record".into())),
        }
    }

    /// Refuses the first of `days` that no person record of `tutor` allows (`occurrence.outside_commitment`).
    pub(crate) async fn check(
        &self,
        (records, set): (&impl Records, &impl Settings),
        ctx: &RequestCtx,
        (site, tutor): (Uuid, Uuid),
        days: &BTreeSet<NaiveDate>,
    ) -> PortResult<()> {
        if days.is_empty() || !settings::bool_at(set, ctx, WITHIN, site).await? {
            return Ok(());
        }
        let max = settings::int(set, ctx, WINDOWS_READ_MAX).await?;
        let q = ListQuery::default()
            .filter(&self.user, Op::Eq, Value::Uuid(tutor))
            .limit(u32::try_from(max).unwrap_or(u32::MAX));
        let rows = records.list(ctx, &self.table, q).await?;
        let mut spans = rows
            .iter()
            .map(dates_of)
            .collect::<PortResult<Vec<(Option<NaiveDate>, Option<NaiveDate>)>>>()?;
        spans.retain(|s| *s != (None, None));
        let allowed = |d: &NaiveDate| {
            let holds = |(from, to): &(Option<NaiveDate>, Option<NaiveDate>)| {
                from.is_none_or(|f| f <= *d) && to.is_none_or(|t| *d <= t)
            };
            spans.is_empty() || spans.iter().any(holds)
        };
        match days.iter().find(|d| !allowed(d)) {
            None => Ok(()),
            Some(d) => Err(PortError::Refused(
                Reason::new("occurrence.outside_commitment").with("day", d.to_string()),
            )),
        }
    }
}

/// When the session a write plans starts; none for a write that moves no session.
fn start(w: &Write) -> Option<DateTime<Utc>> {
    let (entity, set): (_, &Record) = match w {
        Write::Create { entity, fields } | Write::Update { entity, fields, .. } => (entity, fields),
        Write::Command { entity, inputs, .. } => (entity, inputs),
        Write::Deliver(_) | Write::Timer(_) => return None,
    };
    match set.get(START) {
        Some(Value::Time(t)) if entity == crate::ENTITY => Some(*t),
        _ => None,
    }
}

impl<R: Records, S: Settings> Planner<R, S> {
    /// [`People::check`] for the sessions of `s` that `writes` plan on a day it has none of `had` on.
    pub(crate) async fn within(
        &self,
        ctx: &RequestCtx,
        s: &Series,
        had: &[Occurrence],
        writes: impl IntoIterator<Item = &Write>,
    ) -> PortResult<()> {
        let tz = recurrence::zone(&s.time_zone)?;
        let day = |t| recurrence::local(t, tz).date();
        let had: BTreeSet<NaiveDate> = had.iter().map(|o| day(o.starts_at)).collect();
        let days = writes
            .into_iter()
            .filter_map(start)
            .map(day)
            .filter(|d| !had.contains(d))
            .collect();
        let with = (&self.records, &self.settings);
        People::of(self.manifest)?
            .check(with, ctx, (s.site_id, s.provider_id), &days)
            .await
    }
}
