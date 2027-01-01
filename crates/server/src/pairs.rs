//! Extending pairs over HTTP (f-pair-extend, `mod_occurrences::pairs`): `POST /v1/pairs/{id}/extend` runs every series of
//! one pair on to a later last day; `POST /v1/pairs/extend` does it for several, each on its own, and answers one outcome
//! per pair in the order sent. Both answer the sessions added and the dates left out because their slot is taken, and
//! both preview (`?dry_run=true`). `POST /v1/pairs/{id}/sessions` plans one session of the caller's own remote pair.
//! `POST /v1/pairs/plan` plans a session, or a series, for several pairs, one outcome a line
//! (`mod_occurrences::plan_pairs`).
//!
//! `POST /v1/people/{id}/engagement` sets a tutor's commitment dates, and their series follow (k-series-follow-engagement,
//! `mod_occurrences::engagement`).
use std::collections::BTreeMap;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use kernel_api::{DateTime, NaiveDate, PortResult, Reason, Utc, Uuid};
use mod_occurrences::Run;
use mod_occurrences::engagement::Dates;
use mod_occurrences::own_pairs::{OwnSession, PRINCIPAL};
use mod_occurrences::pairs::Extended;
use mod_occurrences::plan_pairs::{Line, Planned, Repeats, plan_pairs};
use serde::Deserialize;
use serde_json::{Value as J, json};

use crate::api::{Repeat, bad, id, occ_json, occurrences, rfc};
use crate::modules::{previewed, run_of};
use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/pairs/{id}/extend", post(extend))
        .route("/v1/pairs/extend", post(extend_all))
        .route("/v1/pairs/plan", post(plan_all))
        .route("/v1/pairs/{id}/sessions", post(plan_own))
        .route("/v1/people/{id}/engagement", post(engagement))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct One {
    until_on: NaiveDate,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Many {
    ids: Vec<Uuid>,
    until_on: NaiveDate,
}

fn errors(r: Reason) -> Vec<J> {
    r.each()
        .into_iter()
        .map(|x| json!({ "code": x.code, "params": x.params }))
        .collect()
}

fn extended(e: &Extended) -> J {
    json!({
        "items": e.added.iter().map(occ_json).collect::<Vec<_>>(),
        "blocked": e.blocked.iter().map(|b| json!({
            "series_id": b.series_id, "starts_at": rfc(b.starts_at),
            "code": b.why.code, "params": b.why.params,
        })).collect::<Vec<_>>(),
        "stopped": e.stopped.iter().map(|(series, on)| json!({ "series_id": series, "ends_on": on }))
            .collect::<Vec<_>>(),
    })
}

async fn extend(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
    Query(p): Query<BTreeMap<String, String>>,
    Json(b): Json<One>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let run = run_of(&p)?;
    let planner = s.planner()?.with_run(run);
    let e = planner.extend_pair(&c, id(&i)?, b.until_on).await?;
    Ok(Json(previewed(run, extended(&e))))
}

/// The people, the school and the mode are the pair's: a body that names one is refused.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Session {
    title: Option<String>,
    starts_at: DateTime<Utc>,
    ends_at: DateTime<Utc>,
}

async fn plan_own(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
    Query(p): Query<BTreeMap<String, String>>,
    Json(b): Json<Session>,
) -> Result<(StatusCode, Json<J>), Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let run = run_of(&p)?;
    let planner = kernel::automations::principal_ctx(c.tenant, PRINCIPAL);
    let new = OwnSession {
        title: b.title,
        starts_at: b.starts_at,
        ends_at: b.ends_at,
        now: s.clock.now(c.tenant),
    };
    let o = occurrences(&s)
        .with_commitments(s.manifest)?
        .with_run(run)
        .plan_own(&c, &planner, s.manifest, id(&i)?, new)
        .await?;
    let done = match run {
        Run::Preview => StatusCode::OK,
        Run::Commit => StatusCode::CREATED,
    };
    Ok((done, Json(previewed(run, occ_json(&o)))))
}

async fn extend_all(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Query(p): Query<BTreeMap<String, String>>,
    Json(b): Json<Many>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let run = run_of(&p)?;
    let planner = s.planner()?.with_run(run);
    let done = planner.extend_pairs(&c, &b.ids, b.until_on).await?;
    let done = done.iter().map(|(id, r)| (*id, r));
    Ok(Json(previewed(run, results(done, extended))))
}

/// One outcome per pair, in the order sent.
fn results<'a, T: 'a>(
    done: impl Iterator<Item = (Uuid, &'a PortResult<T>)>,
    ok: impl Fn(&T) -> J,
) -> J {
    let all: Vec<J> = done
        .enumerate()
        .map(|(i, (id, r))| {
            let mut j = match r {
                Ok(x) => ok(x),
                Err(e) => json!({ "code": e.reason().code, "errors": errors(e.reason()) }),
            };
            j["item"] = json!(i);
            j["id"] = json!(id);
            j["outcome"] = json!(if r.is_ok() { "ok" } else { "refused" });
            j
        })
        .collect();
    json!({ "results": all })
}

/// The people, the school and the mode are each pair's: a line that names one is refused.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlanLine {
    id: Uuid,
    starts_at: DateTime<Utc>,
    title: Option<String>,
    classroom_id: Option<Uuid>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    lines: Vec<PlanLine>,
    duration_minutes: i64,
    /// Each line then plans a series, in `period_id`, to `until_on` or the period's end.
    repeat: Option<Repeat>,
    period_id: Option<Uuid>,
    until_on: Option<NaiveDate>,
}

async fn plan_all(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Query(p): Query<BTreeMap<String, String>>,
    Json(b): Json<Plan>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let run = run_of(&p)?;
    let repeats = match (b.repeat, b.period_id) {
        (Some(r), Some(period_id)) => Some(Repeats {
            rrule: r.rule().to_string(),
            period_id,
            until_on: b.until_on,
        }),
        (Some(_), None) => return Err(bad("form.field_required", "period_id")),
        // A run meant to repeat never plans one session a pair in silence.
        (None, Some(_)) => return Err(bad("form.field_required", "repeat")),
        (None, None) if b.until_on.is_some() => return Err(bad("form.field_required", "repeat")),
        (None, None) => None,
    };
    let lines: Vec<Line> = b
        .lines
        .into_iter()
        .map(|l| Line {
            pair: l.id,
            starts_at: l.starts_at,
            title: l.title,
            classroom_id: l.classroom_id,
        })
        .collect();
    let one = occurrences(&s).with_commitments(s.manifest)?.with_run(run);
    let series = s.planner()?.with_run(run);
    let minutes = b.duration_minutes;
    let done = plan_pairs(&one, &series, &c, &lines, minutes, repeats.as_ref()).await?;
    let planned = |x: &Planned| json!({ "series_id": x.series, "items": x.sessions.iter().map(occ_json).collect::<Vec<_>>() });
    let done = lines.iter().map(|l| l.pair).zip(&done);
    Ok(Json(previewed(run, results(done, planned))))
}

/// The dates are all sent, `null` for none: a missing one is refused, never read as "no date".
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Engagement {
    #[serde(deserialize_with = "Option::deserialize")]
    starts_on: Option<NaiveDate>,
    #[serde(deserialize_with = "Option::deserialize")]
    months: Option<u32>,
    /// An end agreed with the person: it wins over the months.
    #[serde(deserialize_with = "Option::deserialize")]
    agreed_end_on: Option<NaiveDate>,
    /// Applies what an agency that wants a confirmation was shown.
    #[serde(default)]
    confirm: bool,
    /// How many cancellations were shown; refused when that is no longer what would happen.
    cancelled: Option<usize>,
}

async fn engagement(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
    Query(p): Query<BTreeMap<String, String>>,
    Json(b): Json<Engagement>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let run = run_of(&p)?;
    let dates = Dates {
        starts_on: b.starts_on,
        months: b.months,
        agreed_end_on: b.agreed_end_on,
        confirm: b.confirm,
        cancelled: b.cancelled,
    };
    let planner = s.planner()?.with_run(run);
    let f = planner.set_engagement(&c, id(&i)?, dates).await?;
    let mut j = extended(&f.extended);
    j["ends_on"] = json!(f.ends_on);
    j["applied"] = json!(f.applied);
    j["cancelled"] = f.cancelled.iter().map(occ_json).collect();
    Ok(Json(previewed(run, j)))
}
