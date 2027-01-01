//! Planning sessions for several pairs in one go (k-session-bulk-plan): each line names a pair and a time, and gets one
//! session, or a series when the run repeats. Who takes part, the school and the mode are the pair's.
//!
//! Each line is the single plan ([`Occurrences::create`], [`Planner::create`]) under the caller's own rights: same checks,
//! same refusals, its own unit of work. A line refused (a slot taken, a closed day) keeps none of the others back and says
//! why. Sending a run again plans nothing twice: a session already there takes its own slot.
use kernel_api::{
    ConfigKey, DateTime, NaiveDate, PortError, PortResult, Reason, RecordId, Records, RequestCtx,
    Settings, TimeDelta, Utc, Uuid, VideoRooms, read,
};

use crate::series::{NewSeries, Planner, SeriesOptions};
use crate::{NewDetails, NewOccurrence, Occurrence, Occurrences, settings};

/// Lines one run may hold.
const MAX_LINES: ConfigKey = ConfigKey("occurrence.plan_max_pairs");

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub pair: Uuid,
    pub starts_at: DateTime<Utc>,
    /// The pair's title when `None`.
    pub title: Option<String>,
    pub classroom_id: Option<Uuid>,
}

/// How every line repeats: a series each, in the period and to the last day given.
#[derive(Debug, Clone, PartialEq)]
pub struct Repeats {
    pub rrule: String,
    pub period_id: Uuid,
    pub until_on: Option<NaiveDate>,
}

/// What a line planned.
#[derive(Debug, Clone, PartialEq)]
pub struct Planned {
    /// Its series, when the run repeats.
    pub series: Option<Uuid>,
    pub sessions: Vec<Occurrence>,
}

/// Plans each line on its own and answers one outcome a line, in the order given. Refused as a whole with no line, more
/// than the tenant allows, or a duration no session has. An outage ends the run.
pub async fn plan_pairs<R: Records, V: VideoRooms, S: Settings>(
    one: &Occurrences<R, V, S>,
    series: &Planner<R, S>,
    ctx: &RequestCtx,
    lines: &[Line],
    minutes: i64,
    repeats: Option<&Repeats>,
) -> PortResult<Vec<PortResult<Planned>>> {
    let max = settings::int(&series.settings, ctx, MAX_LINES).await?;
    if lines.is_empty() || i64::try_from(lines.len()).unwrap_or(i64::MAX) > max {
        return Err(PortError::Invalid(
            Reason::new("bulk.item_count").with("max", max),
        ));
    }
    let lasts = crate::series::duration(minutes)?;
    let mut out = vec![];
    for l in lines {
        match plan_line(one, series, ctx, l, lasts, repeats).await {
            Err(e @ (PortError::Internal(_) | PortError::Unavailable(_))) => return Err(e),
            done => out.push(done),
        }
    }
    Ok(out)
}

async fn plan_line<R: Records, V: VideoRooms, S: Settings>(
    one: &Occurrences<R, V, S>,
    series: &Planner<R, S>,
    ctx: &RequestCtx,
    line: &Line,
    lasts: TimeDelta,
    repeats: Option<&Repeats>,
) -> PortResult<Planned> {
    // A start so late that no end after it can be written; a day more leaves room for the site's own zone.
    let ends_at = line
        .starts_at
        .checked_add_signed(lasts + TimeDelta::days(1))
        .map(|e| e - TimeDelta::days(1))
        .ok_or_else(|| PortError::invalid("occurrence.ends_before_start"))?;
    let pairs = series.pairs_blueprint()?;
    let row = series
        .records
        .get(ctx, &pairs.table, RecordId(line.pair))
        .await?;
    // Its ended states guard its own row, not the sessions that name it.
    if let Some(l) = &pairs.lifecycle
        && l.read_only.contains(&read::text(&row, &l.field)?)
    {
        return Err(PortError::refused("engagement.not_active"));
    }
    let site_id = read::opt_uuid(&row, "site_id")?
        .ok_or_else(|| PortError::invalid("engagement.site_required"))?;
    let provider_id = read::uuid(&row, "provider_id")?;
    let beneficiary_id = Some(read::uuid(&row, "beneficiary_id")?);
    let title = match &line.title {
        Some(t) => t.clone(),
        None => read::text(&row, "title")?,
    };
    let Some(r) = repeats else {
        let new = NewOccurrence {
            site_id,
            provider_id,
            beneficiary_id,
            substitute_id: None,
            classroom_id: line.classroom_id,
            title,
            starts_at: line.starts_at,
            ends_at,
            now: series.now(ctx),
            online: false,
            allow_closed_day: false,
            kind: None,
            parent_id: None,
            more: NewDetails {
                engagement_id: Some(line.pair),
                ..NewDetails::default()
            },
        };
        return Ok(Planned {
            series: None,
            sessions: vec![one.create(ctx, new).await?],
        });
    };
    let new = NewSeries {
        site_id,
        provider_id,
        beneficiary_id,
        period_id: r.period_id,
        title,
        starts_at: line.starts_at,
        time_zone: None,
        rrule: r.rrule.clone(),
        duration_minutes: lasts.num_minutes(),
        options: SeriesOptions {
            classroom_id: line.classroom_id,
            until_on: r.until_on,
            engagement_id: Some(line.pair),
            ..SeriesOptions::default()
        },
    };
    let (s, sessions) = series.create(ctx, new).await?;
    Ok(Planned {
        series: Some(s.id.0),
        sessions,
    })
}
