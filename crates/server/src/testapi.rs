//! `/test` (ADR 023), compiled only with the `testkit` feature and refused for production tenants: the caller's
//! tenant clock, due timers (and the outbox they fill), captured messages, scenarios built through real commands, dev tokens and a
//! normalised provider webhook for presence.
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, TimeDelta, Utc};
use kernel_api::{ActorId, Cause, ConfigKey, PortError, Reason, RecordId, RequestCtx, Uuid};
use serde::Deserialize;
use serde_json::{Value as J, json};

use crate::api::{occ_json, series_json};
use crate::{Problem, Shared, ctx};

type Res = Result<Json<J>, Problem>;

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/test/clock", post(clock))
        .route("/test/timers/run", post(run_timers))
        .route("/test/messages", get(messages))
        .route("/test/tokens", post(token))
        .route("/test/scenarios/{name}", post(scenario))
        .route("/test/webhooks/joined", post(joined))
}

/// Roles that may mint tokens for other people and build scenarios (declared config, set by the pack).
const TEST_API_ROLES: ConfigKey = ConfigKey("test_api.roles");

/// The caller, if their tenant is a test tenant and they hold a test API role: minting a token for someone is
/// acting as them, so it is not for every member of a test tenant.
async fn test_admin_ctx(s: &Shared, h: &HeaderMap) -> Result<RequestCtx, Problem> {
    let c = test_ctx(s, h).await?;
    if !s.kernel.holds_role(&c, TEST_API_ROLES).await? {
        return Err(Problem(PortError::Refused(Reason::new(
            "test_api.not_test_admin",
        ))));
    }
    Ok(c)
}

/// The caller, if their tenant is a test tenant.
async fn test_ctx(s: &Shared, h: &HeaderMap) -> Result<RequestCtx, Problem> {
    let c = ctx(s, h, None).await?;
    if !s
        .kernel
        .is_test_tenant(c.tenant)
        .await
        .map_err(PortError::from)?
    {
        return Err(Problem(PortError::Refused(Reason::new(
            "test_api.production_tenant",
        ))));
    }
    Ok(c)
}

#[derive(Deserialize)]
pub struct ClockBody {
    set: Option<DateTime<Utc>>,
    advance_seconds: Option<i64>,
    #[serde(default)]
    reset: bool,
}

async fn clock(State(s): State<Shared>, h: HeaderMap, Json(b): Json<ClockBody>) -> Res {
    let c = test_ctx(&s, &h).await?;
    if b.reset {
        s.test_clock.reset(c.tenant);
    }
    if let Some(at) = b.set {
        s.test_clock.set(c.tenant, at);
    }
    if let Some(sec) = b.advance_seconds {
        s.test_clock.advance(c.tenant, TimeDelta::seconds(sec));
    }
    Ok(Json(
        json!({ "now": kernel_api::Clock::now(s.clock.as_ref(), c.tenant).to_rfc3339() }),
    ))
}

async fn run_timers(State(s): State<Shared>, h: HeaderMap) -> Res {
    let c = test_ctx(&s, &h).await?;
    // The one durable job runner, for this tenant only: module timer jobs (a module that is off keeps its jobs,
    // gap 4) and automation jobs due at the tenant's clock, then the messages they put in the outbox (sent to
    // capture for a test tenant).
    let jobs = s.drain_jobs(c.tenant).await?;
    let sent = s.dispatch_tenant(c.tenant).await?;
    Ok(Json(json!({
        "ran": jobs.done + jobs.skipped + jobs.dead + jobs.shadowed, "sent": sent.sent, "refused": sent.refused,
        "jobs": {
            "done": jobs.done, "skipped": jobs.skipped, "dead": jobs.dead, "retried": jobs.retried,
            "held": jobs.held, "shadowed": jobs.shadowed, "deferred": jobs.deferred,
        },
    })))
}

async fn messages(State(s): State<Shared>, h: HeaderMap) -> Res {
    let c = test_ctx(&s, &h).await?;
    let m: Vec<J> = s
        .channels
        .captured(c.tenant)
        .iter()
        .map(|m| {
            json!({
                "to": m.to, "address": m.address, "channel": m.channel, "template": m.template,
                "variant": m.variant, "audience": m.audience.as_str(), "params": m.params,
                "record": m.record.0, "idempotency_key": m.idempotency_key,
            })
        })
        .collect();
    Ok(Json(json!({ "items": m })))
}

#[derive(Deserialize)]
pub struct TokenBody {
    actor: Uuid,
}

async fn token(State(s): State<Shared>, h: HeaderMap, Json(b): Json<TokenBody>) -> Res {
    let c = test_admin_ctx(&s, &h).await?;
    Ok(Json(
        json!({ "token": s.auth.issue(c.tenant, ActorId(b.actor), 3600)? }),
    ))
}

#[derive(Deserialize)]
pub struct ScenarioBody {
    site: Uuid,
    tutor: Option<Uuid>,
    child: Option<Uuid>,
    period_id: Option<Uuid>,
    starts_at: Option<DateTime<Utc>>,
    time_zone: Option<String>,
    rrule: Option<String>,
}

async fn scenario(
    State(s): State<Shared>,
    h: HeaderMap,
    Path(name): Path<String>,
    Json(b): Json<ScenarioBody>,
) -> Res {
    let c = test_admin_ctx(&s, &h).await?;
    let k = s.kernel.as_ref();
    let missing = |f: &str| {
        Problem(PortError::Invalid(
            Reason::new("field.missing").with("field", f),
        ))
    };
    match name.as_str() {
        "provider_ready" => {
            let tutor = testkit::scenarios::provider_ready(&k, &c, b.site).await?;
            Ok(Json(
                json!({ "tutor": tutor, "token": s.auth.issue(c.tenant, ActorId(tutor), 3600)? }),
            ))
        }
        "family_with_child" => {
            let (parent, child) = testkit::scenarios::family_with_child(&k, &c, b.site).await?;
            Ok(Json(
                json!({ "parent": parent, "child": child, "token": s.auth.issue(c.tenant, ActorId(parent), 3600)? }),
            ))
        }
        "series_for_pair" => {
            let period = s
                .periods()
                .get(
                    &c,
                    RecordId(b.period_id.ok_or_else(|| missing("period_id"))?),
                )
                .await?;
            let (se, occ) = testkit::scenarios::series_for_pair(
                &s.planner()?,
                &c,
                b.site,
                b.tutor.ok_or_else(|| missing("tutor"))?,
                b.child.ok_or_else(|| missing("child"))?,
                &period,
                b.starts_at.ok_or_else(|| missing("starts_at"))?,
                b.time_zone.as_deref().ok_or_else(|| missing("time_zone"))?,
                b.rrule.as_deref().unwrap_or("FREQ=WEEKLY"),
            )
            .await?;
            Ok(Json(
                json!({ "series": series_json(&se), "occurrences": occ.iter().map(occ_json).collect::<Vec<_>>() }),
            ))
        }
        other => Err(Problem(PortError::Invalid(
            Reason::new("test_api.unknown_scenario").with("name", other),
        ))),
    }
}

#[derive(Deserialize)]
pub struct JoinedBody {
    occurrence_id: Uuid,
    party_id: Uuid,
    at: DateTime<Utc>,
}

/// A provider webhook, already normalised: runs as the tenant's system webhook principal.
async fn joined(State(s): State<Shared>, h: HeaderMap, Json(b): Json<JoinedBody>) -> Res {
    let c = test_ctx(&s, &h).await?;
    let w = RequestCtx::system(c.tenant, Cause::Webhook);
    s.derivation()?
        .joined(&w, RecordId(b.occurrence_id), b.party_id, b.at)
        .await?;
    Ok(Json(json!({})))
}
