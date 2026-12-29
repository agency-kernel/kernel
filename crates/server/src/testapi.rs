//! `/test` (ADR 023), compiled only with the `testkit` feature and refused for production tenants: the caller's
//! tenant clock, due timers (and the outbox they fill), captured messages, scenarios built through real commands, dev tokens and a
//! normalised provider webhook for presence.
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, TimeDelta, Utc};
use kernel_api::{
    ActorId, Cause, ConfigKey, PortError, Reason, RecordId, RequestCtx, TenantId, Uuid, messaging,
};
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
        .route("/test/content/{tenant}", get(content))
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

/// `?locale=` of `/test/messages`: the language the captured texts are shown in (BCP-47). Absent, each message reads
/// in its recipient's stored language (`Message::locale`), else English.
#[derive(Deserialize)]
pub struct MessagesQuery {
    locale: Option<String>,
}

/// Captured messages, newest last, each with the text its recipient gets (G32): its variant's template in `locale`
/// (a key that language lacks reads English, `Manifest::label_in`), its values filled as the channel would; the
/// template key when the pack has no text for it. The reader's `?locale=` wins over the recipient's stored language.
async fn messages(State(s): State<Shared>, h: HeaderMap, Query(q): Query<MessagesQuery>) -> Res {
    let c = test_ctx(&s, &h).await?;
    let locale = q.locale.as_deref();
    let m: Vec<J> = s
        .channels
        .captured(c.tenant)
        .iter()
        .map(|m| {
            let (text_key, text) =
                captured_text(s.manifest, m, locale.or(m.locale.as_deref()));
            json!({
                "to": m.to, "address": m.address, "channel": m.channel, "template": m.template,
                "variant": m.variant, "audience": m.audience.as_str(), "locale": m.locale, "params": m.params,
                "record": m.record.0, "idempotency_key": m.idempotency_key,
                "text_key": text_key, "text": text,
            })
        })
        .collect();
    Ok(Json(json!({ "items": m })))
}

/// What the recipient of `m` reads in `locale`: its variant's text key and that text with its values filled in as a
/// plain-text channel would, or the template key when the pack has no text for it.
fn captured_text<'a>(
    man: &'a manifest::Manifest,
    m: &messaging::Message,
    locale: Option<&str>,
) -> (Option<&'a str>, String) {
    let text_key = man
        .template(&m.template)
        .and_then(|t| t.variants.iter().find(|v| v.id == m.variant))
        .map(|v| v.text.as_str());
    let pack = || {
        let label = text_key.and_then(|k| man.label_in(k, locale))?;
        Some(messaging::render(
            label,
            &m.params,
            messaging::TextFormat::Plain,
        ))
    };
    let text = (m.text.clone())
        .or_else(pack)
        .unwrap_or_else(|| m.template.clone());
    (text_key, text)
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
    let children = crate::inbound::children(&s, c.tenant, b.party_id).await?;
    s.derivation()?
        .joined(&w, RecordId(b.occurrence_id), b.party_id, &children, b.at)
        .await?;
    Ok(Json(json!({})))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernel_api::messaging::{Audience, Environment, Message};

    fn message(template: &str, variant: &str) -> Message {
        Message {
            delivery: Uuid::nil(),
            to: Uuid::nil(),
            address: None,
            reply_to: None,
            sender_name: None,
            channel: "in_app".into(),
            template: template.into(),
            variant: variant.into(),
            audience: Audience::Recipient,
            locale: None,
            record: RecordId(Uuid::nil()),
            params: json!({ "title": "Maths", "starts_at": "2026-12-08T16:00:00Z" }),
            text: None,
            idempotency_key: "k".into(),
            environment: Environment::Test,
        }
    }

    /// G32: the variant's text in the locale asked for, else the template key (no template, or no such variant).
    #[test]
    fn a_captured_message_reads_its_variant_text_or_its_key() {
        let man = manifest::tutoring();
        let fr = captured_text(
            man,
            &message("message.occurrence.cancelled", "default"),
            Some("fr"),
        );
        assert_eq!(
            fr,
            (
                Some("message.occurrence.cancelled"),
                "Maths du 2026-12-08T16:00:00Z est annulée".to_string()
            ),
            "the default variant's French text"
        );
        for (t, v) in [
            ("message.not_declared", "default"),
            ("message.occurrence.cancelled", "no_such_variant"),
        ] {
            assert_eq!(
                captured_text(man, &message(t, v), Some("fr")).1,
                t,
                "the key when the pack has no text for {t}/{v}"
            );
        }
    }
}

#[derive(Deserialize)]
struct ContentLink {
    page: String,
    until: i64,
    signature: String,
}

/// The page of the simulated learning platform (`adapter_content::simulator`). No sign-in: the signed link is all a
/// browser brings. Anything but a link this platform made for this test tenant is not found.
async fn content(
    State(s): State<Shared>,
    Path(tenant): Path<Uuid>,
    Query(l): Query<ContentLink>,
) -> Result<String, Problem> {
    use adapter_content::simulator::{Closed, KEY, open};
    let c = RequestCtx::system(TenantId(tenant), Cause::Webhook);
    let test = s.kernel.is_test_tenant(c.tenant).await;
    if !test.unwrap_or(false) {
        return Err(Problem(PortError::NotFound));
    }
    let key = s.kernel.secret_for(&c, KEY.0).await?;
    let key = key.ok_or(Problem(PortError::NotFound))?;
    match open(&key, &l.page, l.until, &l.signature, s.clock.now(c.tenant)) {
        Ok(()) => Ok(format!("Simulated learning content: {}", l.page)),
        Err(Closed::Expired) => Err(Problem(PortError::refused("content.link_expired"))),
        Err(Closed::NotOurs) => Err(Problem(PortError::NotFound)),
    }
}
