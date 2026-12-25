//! `POST /v1/lookups/{kind}`: suggestions for a text typed in a form, asked of an outside service through the server
//! (ADR 035 decision 9), so a browser never calls it and the service never learns who asks. Off until the tenant turns
//! it on. A lookup never blocks a form: when it is off, fails or is too slow the answer is an empty list with its
//! `state`, and the person goes on typing. The text may be personal data: it comes in a body, never in an address, and
//! it is in no log, no error and no metric.
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use adapter_lookup::{Cache, SimulatedLookup};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Json, Router};
use kernel_api::{
    ConfigKey, Lookup, LookupKind, LookupQuery, PortError, PortResult, Reason, RequestCtx,
    Settings, Suggestion, settings,
};
use serde::Deserialize;
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

/// The route, counted by the edge in its own class (`edge::Class::Lookup`).
pub(crate) const PATH: &str = "/v1/lookups/{kind}";

const ENABLED: ConfigKey = ConfigKey("lookup.address_enabled");
const MIN_LENGTH: ConfigKey = ConfigKey("lookup.min_length");
const TEXT_MAX_LENGTH: ConfigKey = ConfigKey("lookup.text_max_length");
const RESULTS_MAX: ConfigKey = ConfigKey("lookup.results_max");
const TIMEOUT_MS: ConfigKey = ConfigKey("lookup.timeout_ms");
const ANSWER_MAX_BYTES: ConfigKey = ConfigKey("lookup.answer_max_bytes");
const CACHE_SECONDS: ConfigKey = ConfigKey("lookup.cache_seconds");
const CACHE_ENTRIES_MAX: ConfigKey = ConfigKey("lookup.cache_entries_max");

/// The service this process asks. A real one is added by the owner's decision (`adapter_lookup::http`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    None,
    Simulator,
    /// Never answers in time: what a form does without its lookup.
    #[cfg(feature = "testkit")]
    Stuck,
}

static SERVICE: OnceLock<Service> = OnceLock::new();
static CACHE: OnceLock<Cache> = OnceLock::new();

/// Reads `AP_LOOKUP` and keeps it for the process: `main` calls it at start-up, so an unknown value stops the server.
pub fn from_env() -> Result<Service, String> {
    let s = named(std::env::var("AP_LOOKUP").ok().as_deref())?;
    Ok(*SERVICE.get_or_init(|| s))
}

/// The service `AP_LOOKUP` names: nothing but the simulator, until the owner decides on a real one.
fn named(v: Option<&str>) -> Result<Service, String> {
    match v {
        None | Some("") => Ok(Service::None),
        Some("simulator") => Ok(Service::Simulator),
        Some(_) => Err("lookup: AP_LOOKUP is `simulator` or empty".into()),
    }
}

/// Sets the service from a test, before its first use.
#[cfg(feature = "testkit")]
pub fn configure(s: Service) {
    let _ = SERVICE.set(s);
}

impl Lookup for Service {
    async fn suggest(&self, q: &LookupQuery) -> PortResult<Vec<Suggestion>> {
        match self {
            Service::None => Err(PortError::Unavailable(Reason::new("lookup.failed"))),
            Service::Simulator => SimulatedLookup.suggest(q).await,
            #[cfg(feature = "testkit")]
            Service::Stuck => std::future::pending().await,
        }
    }
}

pub fn routes() -> Router<Shared> {
    // Written out: the route check reads the path here. `PATH` is the same text, for the edge.
    Router::new().route("/v1/lookups/{kind}", post(suggest))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    text: String,
}

async fn suggest(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(kind): Path<String>,
    body: Result<Json<Asked>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    s.kernel.check_lookup(&c).await?;
    let kind = match kind.as_str() {
        "address" => LookupKind::Address,
        "town" => LookupKind::Town,
        _ => return Err(Problem(PortError::NotFound)),
    };
    // The rejection could quote the body: only its kind is answered.
    let Json(asked) = body.map_err(|_| {
        Problem(PortError::Invalid(
            Reason::new("field.wrong_type")
                .with("field", "text")
                .with("expected", "text"),
        ))
    })?;
    let (state, found) = answer(&s, &c, kind, asked.text.trim()).await?;
    let items: Vec<J> = found.into_iter().map(item).collect();
    Ok(Json(json!({ "state": state, "items": items })))
}

fn item(s: Suggestion) -> J {
    json!({ "label": s.label, "street": s.street, "postcode": s.postcode, "town": s.town })
}

async fn size(s: &Shared, c: &RequestCtx, key: ConfigKey) -> PortResult<usize> {
    let v = settings::int(&s.kernel, c, key).await?;
    Ok(usize::try_from(v).unwrap_or(0))
}

/// The state of the lookup for this question (`off`, `short`, `long`, `failed`, `ok`) and its suggestions.
async fn answer(
    s: &Shared,
    c: &RequestCtx,
    kind: LookupKind,
    text: &str,
) -> PortResult<(&'static str, Vec<Suggestion>)> {
    let service = SERVICE.get().copied().unwrap_or(Service::None);
    let on = s.kernel.setting(c, ENABLED).await? == json!(true);
    if !on || service == Service::None {
        return Ok(("off", vec![]));
    }
    let typed = text.chars().count();
    if typed < size(s, c, MIN_LENGTH).await? {
        return Ok(("short", vec![]));
    }
    if typed > size(s, c, TEXT_MAX_LENGTH).await? {
        return Ok(("long", vec![]));
    }
    let ms = |v: usize| Duration::from_millis(u64::try_from(v).unwrap_or(0));
    let q = LookupQuery {
        kind,
        text: text.to_string(),
        limit: size(s, c, RESULTS_MAX).await?,
        timeout: ms(size(s, c, TIMEOUT_MS).await?),
        max_bytes: size(s, c, ANSWER_MAX_BYTES).await?,
    };
    let ttl = Duration::from_secs(size(s, c, CACHE_SECONDS).await?.try_into().unwrap_or(0));
    let cache = CACHE.get_or_init(Cache::default);
    if let Some(mut found) = cache.get(c.tenant, kind, text, ttl, Instant::now()) {
        found.truncate(q.limit);
        return Ok(("ok", found));
    }
    // The adapter keeps the deadline too; this one holds whatever the adapter does.
    match tokio::time::timeout(q.timeout, service.suggest(&q)).await {
        Ok(Ok(found)) => {
            let max = size(s, c, CACHE_ENTRIES_MAX).await?;
            cache.put(c.tenant, kind, text, found.clone(), max, Instant::now());
            Ok(("ok", found))
        }
        Ok(Err(_)) | Err(_) => Ok(("failed", vec![])),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_simulator_can_be_named() {
        for off in [None, Some("")] {
            assert_eq!(named(off), Ok(Service::None), "{off:?}");
        }
        assert_eq!(named(Some("simulator")), Ok(Service::Simulator));
        for v in ["Simulator", "stuck", "real", "https://lookup.example.test"] {
            assert!(named(Some(v)).is_err(), "{v} is taken");
        }
    }
}
