//! Named scenarios built through real commands (ADR 023 §3). Each takes the context of an admin of the tenant
//! (the bootstrap coordinator) and returns the ids it made. Role names are the tutoring pack's.
use chrono::{DateTime, NaiveDate, Utc};
use kernel_api::{PortResult, Record, Records, RequestCtx, Settings, Uuid, Value};
use mod_occurrences::Occurrence;
use mod_occurrences::periods::{NewPeriod, Period, Periods};
use mod_occurrences::series::{NewSeries, Planner, Series};

pub const MEMBERSHIPS: &str = "memberships";

/// Gives `actor` a role in `org_unit` (with managed units and children).
pub async fn grant<R: Records>(
    records: &R,
    admin: &RequestCtx,
    actor: Uuid,
    org_unit: Uuid,
    role: &str,
    scope: &[Uuid],
    children: &[Uuid],
) -> PortResult<()> {
    let ids = |v: &[Uuid]| Value::Json(serde_json_list(v));
    let r = Record::from([
        ("actor_id".to_string(), Value::Uuid(actor)),
        ("org_unit_id".to_string(), Value::Uuid(org_unit)),
        ("role".to_string(), Value::Text(role.to_string())),
        ("scope".to_string(), ids(scope)),
        ("children".to_string(), ids(children)),
    ]);
    records.create(admin, MEMBERSHIPS, r).await.map(|_| ())
}

fn serde_json_list(v: &[Uuid]) -> kernel_api::Json {
    kernel_api::Json::Array(
        v.iter()
            .map(|u| kernel_api::Json::String(u.to_string()))
            .collect(),
    )
}

/// "Provider ready": a tutor with a membership in the site. Returns the tutor's id.
pub async fn provider_ready<R: Records>(
    records: &R,
    admin: &RequestCtx,
    site: Uuid,
) -> PortResult<Uuid> {
    let tutor = Uuid::new_v4();
    grant(records, admin, tutor, site, "tutor", &[], &[]).await?;
    Ok(tutor)
}

/// "Family with child": a parent with legal authority for one child (the child has no account). Returns
/// (parent, child).
pub async fn family_with_child<R: Records>(
    records: &R,
    admin: &RequestCtx,
    site: Uuid,
) -> PortResult<(Uuid, Uuid)> {
    let (parent, child) = (Uuid::new_v4(), Uuid::new_v4());
    // The child is known to the agency (a learner membership at the site) before anyone gets authority over them.
    grant(records, admin, child, site, "learner", &[], &[]).await?;
    grant(records, admin, parent, site, "parent", &[], &[child]).await?;
    Ok((parent, child))
}

/// A school year in a zone.
pub async fn school_year<R: Records + Settings>(
    records: &R,
    admin: &RequestCtx,
    org_unit: Uuid,
    starts_on: NaiveDate,
    ends_on: NaiveDate,
    time_zone: &str,
    closed_days: Vec<NaiveDate>,
) -> PortResult<Period> {
    Periods::new(records, records)
        .create(
            admin,
            NewPeriod {
                org_unit_id: org_unit,
                kind: "school_year".into(),
                name: format!("{}-{}", starts_on.format("%Y"), ends_on.format("%Y")),
                starts_on,
                ends_on,
                time_zone: time_zone.into(),
                closed_days,
            },
        )
        .await
}

/// "Series for a pair": a weekly (or given) series between a tutor and a child in a period.
#[allow(clippy::too_many_arguments)]
pub async fn series_for_pair<R: Records, S: Settings>(
    planner: &Planner<R, S>,
    admin: &RequestCtx,
    site: Uuid,
    tutor: Uuid,
    child: Uuid,
    period: &Period,
    starts_at: DateTime<Utc>,
    time_zone: &str,
    rrule: &str,
) -> PortResult<(Series, Vec<Occurrence>)> {
    planner
        .create(
            admin,
            NewSeries {
                site_id: site,
                provider_id: tutor,
                beneficiary_id: Some(child),
                period_id: period.id.0,
                title: "Maths".into(),
                starts_at,
                time_zone: Some(time_zone.into()),
                rrule: rrule.into(),
                duration_minutes: 60,
                options: Default::default(),
            },
        )
        .await
}
