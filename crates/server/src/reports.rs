//! The reporting module's routes (planning step 13, crate mod-reports): opening a report's sections, and the daily
//! site staff report. Section and score rows are read and written through the generic records edge
//! (`/v1/records/report_section`, `/v1/records/report_score`, their commands); these two routes are what the
//! generic edge cannot do. Every read is the caller's own, checked by the kernel. Periodic reports for a site's
//! people are opened in one go (`/v1/period-reports`, G54), as the caller.
use std::collections::BTreeMap;
use std::sync::LazyLock;

use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use kernel::record_json;
use kernel_api::{PortError, Reason, RecordId, Uuid};
use mod_reports::periodic::{Batch, Periodic};
use mod_reports::time;
use serde::Deserialize;
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/reports/{id}/sections", post(open_sections))
        .route("/v1/report-digest", get(digest))
        .route("/v1/period-reports", post(open_period_reports))
}

const PERIOD_REPORTS: &str = "/v1/period-reports";

/// The entity `POST /v1/period-reports` opens: its `entity` in the route registry (config, never code).
static PERIOD_ENTITY: LazyLock<Option<String>> = LazyLock::new(|| {
    let reg: serde_yaml_ng::Value = serde_yaml_ng::from_str(include_str!("../routes.yaml")).ok()?;
    reg["routes"]
        .as_sequence()?
        .iter()
        .find(|r| r["method"] == "POST" && r["path"] == PERIOD_REPORTS)?["entity"]
        .as_str()
        .map(String::from)
});

/// The batch's body: the site and the period (the fields of the reports it opens).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PeriodBody {
    site_id: Uuid,
    period_starts_on: chrono::NaiveDate,
    period_ends_on: chrono::NaiveDate,
}

async fn open_period_reports(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Query(p): Query<BTreeMap<String, String>>,
    Json(b): Json<PeriodBody>,
) -> Result<(axum::http::StatusCode, Json<J>), Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let run = crate::modules::run_of(&p)?;
    let entity = PERIOD_ENTITY.as_deref().ok_or_else(|| {
        PortError::Internal(format!("{PERIOD_REPORTS}: no entity in the route registry"))
    })?;
    let batch = Batch {
        site: b.site_id,
        starts_on: b.period_starts_on,
        ends_on: b.period_ends_on,
    };
    let preview = run == mod_occurrences::Run::Preview;
    let out = Periodic::of(s.manifest, entity)?
        .open(s.kernel.as_ref(), s.kernel.as_ref(), &c, batch, preview)
        .await?;
    let body = json!({
        "items": out.created.iter().map(record_json).collect::<Vec<_>>(),
        "skipped": out.skipped,
    });
    Ok((
        axum::http::StatusCode::CREATED,
        Json(crate::modules::previewed(run, body)),
    ))
}

fn rfc(t: chrono::DateTime<chrono::Utc>) -> String {
    t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

async fn open_sections(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let id = Uuid::parse_str(&i).map(RecordId).map_err(|_| {
        Problem(PortError::Invalid(
            Reason::new("field.wrong_type").with("field", "id"),
        ))
    })?;
    let rows = s.reporting()?.open(&c, id).await?;
    Ok(Json(
        json!({ "items": rows.iter().map(record_json).collect::<Vec<_>>() }),
    ))
}

/// `?day=YYYY-MM-DD` (default: today in the tenant's zone). Any other parameter is refused.
async fn digest(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Query(p): Query<BTreeMap<String, String>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    if let Some(k) = p.keys().find(|k| *k != "day") {
        return Err(Problem(PortError::Invalid(
            Reason::new("field.unknown").with("field", k.as_str()),
        )));
    }
    let day = p.get("day").map(|d| time::parse_day(d)).transpose()?;
    let states = mod_reports::digest::States::of(s.manifest)?;
    let d = s.reporting()?.digest(&c, &states, day).await?;
    let sites: Vec<J> = d
        .sites
        .iter()
        .map(|(site, n)| {
            json!({
                "site_id": site, "overdue": n.overdue, "due_today": n.due_today, "returned": n.returned,
                "awaiting_validation": n.awaiting_validation, "cleared_today": n.cleared_today,
            })
        })
        .collect();
    Ok(Json(json!({
        "day": d.day.to_string(), "from": rfc(d.from), "to": rfc(d.to),
        "sites": sites, "truncated": d.truncated,
    })))
}
