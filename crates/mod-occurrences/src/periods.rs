//! Periods (ADR 021): school years and terms. A series lives inside one period and stops at its end.
use std::collections::BTreeSet;

use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use kernel_api::{
    ConfigKey, Dir, ListFilter, ListQuery, PortResult, Record, RecordId, Records, RequestCtx,
    Settings, Uuid, Value, read, settings,
};

use crate::recurrence;

pub const ENTITY: &str = "periods";
pub const BLUEPRINT: &str = "period";
/// The read-only state the `archive` command reaches.
pub(crate) const ARCHIVED: &str = "archived";
pub(crate) const LIST_MAX: ConfigKey = ConfigKey("period.list_max");

#[derive(Debug, Clone, PartialEq)]
pub struct Period {
    pub id: RecordId,
    pub org_unit_id: Uuid,
    pub kind: String,
    pub name: String,
    pub starts_on: NaiveDate,
    /// Last day included.
    pub ends_on: NaiveDate,
    pub time_zone: String,
    pub closed_days: BTreeSet<NaiveDate>,
    pub status: String,
    /// The kernel's version of the row (GT13).
    pub version: i64,
}

impl Period {
    pub fn from_record(r: &Record) -> PortResult<Self> {
        let closed_days = read::json(r, "closed_days")?
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|d| d.as_str().and_then(|s| s.parse().ok()))
                    .collect()
            })
            .unwrap_or_default();
        Ok(Self {
            id: RecordId(read::uuid(r, "id")?),
            org_unit_id: read::uuid(r, "org_unit_id")?,
            kind: read::text(r, "kind")?,
            name: read::text(r, "name")?,
            starts_on: read::date(r, "starts_on")?,
            ends_on: read::date(r, "ends_on")?,
            time_zone: read::text(r, "time_zone")?,
            closed_days,
            status: read::text(r, "status")?,
            version: read::int(r, manifest::VERSION)?,
        })
    }

    /// The start of local day `d` in the period's zone (gap-tolerant: a zone whose change skips midnight starts
    /// the day at its first valid instant).
    fn midnight(&self, d: NaiveDate) -> PortResult<DateTime<Utc>> {
        Ok(recurrence::day_start(d, recurrence::zone(&self.time_zone)?))
    }

    /// The first instant after the period: midnight after `ends_on` in the period's zone.
    pub fn end_instant(&self) -> PortResult<DateTime<Utc>> {
        self.midnight(self.ends_on + TimeDelta::days(1))
    }

    pub fn start_instant(&self) -> PortResult<DateTime<Utc>> {
        self.midnight(self.starts_on)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewPeriod {
    pub org_unit_id: Uuid,
    pub kind: String,
    pub name: String,
    pub starts_on: NaiveDate,
    pub ends_on: NaiveDate,
    pub time_zone: String,
    pub closed_days: Vec<NaiveDate>,
}

pub struct Periods<R, S> {
    records: R,
    settings: S,
}

impl<R: Records, S: Settings> Periods<R, S> {
    pub fn new(records: R, settings: S) -> Self {
        Self { records, settings }
    }

    pub async fn create(&self, ctx: &RequestCtx, p: NewPeriod) -> PortResult<Period> {
        crate::check_title(&self.settings, ctx, &p.name).await?;
        recurrence::zone(&p.time_zone)?;
        // End on or after start is the blueprint's record rule, checked by the kernel for every writer.
        let days: Vec<String> = p.closed_days.iter().map(|d| d.to_string()).collect();
        let r = Record::from([
            ("org_unit_id".to_string(), Value::Uuid(p.org_unit_id)),
            ("kind".to_string(), Value::Text(p.kind)),
            ("name".to_string(), Value::Text(p.name)),
            ("starts_on".to_string(), Value::Date(p.starts_on)),
            ("ends_on".to_string(), Value::Date(p.ends_on)),
            ("time_zone".to_string(), Value::Text(p.time_zone)),
            (
                "closed_days".to_string(),
                Value::Json(serde_json::json!(days)),
            ),
        ]);
        Period::from_record(&self.records.create(ctx, ENTITY, r).await?)
    }

    pub async fn get(&self, ctx: &RequestCtx, id: RecordId) -> PortResult<Period> {
        Period::from_record(&self.records.get(ctx, ENTITY, id).await?)
    }

    pub async fn list(&self, ctx: &RequestCtx) -> PortResult<Vec<Period>> {
        let max = settings::int(&self.settings, ctx, LIST_MAX).await?;
        // Archived periods (the pages' delete) are out of the scheduling list; the records edge still lists them.
        let q = ListQuery::default()
            .typed(ListFilter::NotIn(
                "status".into(),
                vec![Value::Text(ARCHIVED.into())],
            ))
            .order("starts_on", Dir::Desc)
            .limit(u32::try_from(max).unwrap_or(u32::MAX));
        self.records
            .list(ctx, ENTITY, q)
            .await?
            .iter()
            .map(Period::from_record)
            .collect()
    }

    /// Moves the period along its lifecycle (`open`, `closing`, `closed`).
    pub async fn set_status(
        &self,
        ctx: &RequestCtx,
        id: RecordId,
        version: i64,
        status: &str,
    ) -> PortResult<Period> {
        let r = Record::from([
            ("status".to_string(), Value::Text(status.to_string())),
            (manifest::VERSION.to_string(), Value::Int(version)),
        ]);
        Period::from_record(&self.records.update(ctx, ENTITY, id, r).await?)
    }
}
