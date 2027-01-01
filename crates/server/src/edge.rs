//! Edge protection (ADR 026): rate limits per actor and per tenant for each request class, and a request body
//! limit, applied to every route (and the fallback) before its handler runs. Nothing here names a route: the class
//! comes from the method, the route registry (`preview: true` in `crates/server/routes.yaml` marks the routes whose
//! handler honours `?dry_run=true`) and the same `dry_run` parse those handlers use; the limits come from declared
//! config keys (`edge.*`, platform and tenant scope, `ceiling`: a tenant can lower the platform value, never raise
//! it).
//!
//! Limits are token buckets kept in this process: `burst` requests at once, refilled at `per_minute`. They are keyed
//! by the verified token's tenant and actor (guard GA14), never by an acting-for header, a request parameter or an
//! address. A refusal is `edge.rate_limited` (429) with `Retry-After`, and consumes nothing: only admitted requests
//! count. A request without a valid token is not counted (the handler refuses it, 401, before any database work);
//! its body is held to the platform's body limit.
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{MatchedPath, Query, Request, State};
use axum::http::{HeaderValue, Method, Uri, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use kernel::Kernel;
use kernel_api::{
    ActorId, ConfigKey, PortError, PortResult, Reason, RequestCtx, TenantId, settings,
};

use crate::{Problem, Shared};

const READ_PER_MINUTE: ConfigKey = ConfigKey("edge.read_per_minute");
const READ_BURST: ConfigKey = ConfigKey("edge.read_burst");
const WRITE_PER_MINUTE: ConfigKey = ConfigKey("edge.write_per_minute");
const WRITE_BURST: ConfigKey = ConfigKey("edge.write_burst");
const PREVIEW_PER_MINUTE: ConfigKey = ConfigKey("edge.preview_per_minute");
const PREVIEW_BURST: ConfigKey = ConfigKey("edge.preview_burst");
const TENANT_READ_PER_MINUTE: ConfigKey = ConfigKey("edge.tenant_read_per_minute");
const TENANT_WRITE_PER_MINUTE: ConfigKey = ConfigKey("edge.tenant_write_per_minute");
const TENANT_PREVIEW_PER_MINUTE: ConfigKey = ConfigKey("edge.tenant_preview_per_minute");
const LOOKUP_PER_MINUTE: ConfigKey = ConfigKey("edge.lookup_per_minute");
const LOOKUP_BURST: ConfigKey = ConfigKey("edge.lookup_burst");
const TENANT_LOOKUP_PER_MINUTE: ConfigKey = ConfigKey("edge.tenant_lookup_per_minute");
const GUEST_PER_MINUTE: ConfigKey = ConfigKey("edge.guest_per_minute");
const GUEST_BURST: ConfigKey = ConfigKey("edge.guest_burst");
const TENANT_GUEST_PER_MINUTE: ConfigKey = ConfigKey("edge.tenant_guest_per_minute");
const BODY_MAX_BYTES: ConfigKey = ConfigKey("edge.body_max_bytes");
/// The largest file one upload may hold (ADR 031): the body limit of the upload route.
const FILES_MAX_BYTES: ConfigKey = ConfigKey("files.max_bytes");
/// The largest logo or tab icon of an agency: the body limit of its upload route.
const PICTURE_MAX_BYTES: ConfigKey = ConfigKey("brand.picture_max_bytes");
const REFRESH_SECONDS: ConfigKey = ConfigKey("edge.limits_refresh_seconds");

const SECONDS_PER_MINUTE: f64 = 60.0;

/// What a request costs, by kind of work: reads, writes (records and commands), and previews (`?dry_run=true`,
/// live form validation: the write's unit of work, rolled back, so it takes the same row locks), and lookups (a question
/// passed on to an outside service, which has limits of its own), and guests' joins (a caller without an account,
/// with a guest link to a call: counted per link, per client address and per tenant, by its handler, see
/// [`EdgeLimiter::take_guest`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Class {
    Read,
    Write,
    Preview,
    Lookup,
    Guest,
}

impl Class {
    pub fn name(self) -> &'static str {
        match self {
            Class::Read => "read",
            Class::Write => "write",
            Class::Preview => "preview",
            Class::Lookup => "lookup",
            Class::Guest => "guest",
        }
    }

    fn index(self) -> usize {
        match self {
            Class::Read => 0,
            Class::Write => 1,
            Class::Preview => 2,
            Class::Lookup => 3,
            Class::Guest => 4,
        }
    }

    /// `GET`, `HEAD` and `OPTIONS` read. Any other method writes, unless its route (the matched path, `None` for
    /// the fallback) is declared `preview: true` in the registry *and* the handler will read its query as a preview:
    /// the query is parsed as those handlers parse it (`Query<BTreeMap>`, then `records::dry_run_of`). So a request
    /// counted as a preview cannot run as a write: `?dry_run=true` on a route whose handler ignores it is a write,
    /// and so is `?dry_run=true&dry_run=false`.
    pub fn of(method: &Method, route: Option<&str>, uri: &Uri) -> Class {
        if matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) {
            return Class::Read;
        }
        if route == Some(crate::lookup::PATH) {
            return Class::Lookup;
        }
        let declared =
            route.is_some_and(|r| PREVIEW_ROUTES.contains(&(method.to_string(), r.to_string())));
        let preview = declared
            && Query::<BTreeMap<String, String>>::try_from_uri(uri)
                .is_ok_and(|Query(p)| matches!(crate::records::dry_run_of(&p), Ok(true)));
        if preview {
            Class::Preview
        } else {
            Class::Write
        }
    }

    /// The declared keys of this class: the actor's rate and burst, the tenant's rate. A guest has no actor: the first
    /// two are the rate and burst of one guest link, and of one client address.
    fn keys(self) -> [ConfigKey; 3] {
        match self {
            Class::Read => [READ_PER_MINUTE, READ_BURST, TENANT_READ_PER_MINUTE],
            Class::Write => [WRITE_PER_MINUTE, WRITE_BURST, TENANT_WRITE_PER_MINUTE],
            Class::Preview => [PREVIEW_PER_MINUTE, PREVIEW_BURST, TENANT_PREVIEW_PER_MINUTE],
            Class::Lookup => [LOOKUP_PER_MINUTE, LOOKUP_BURST, TENANT_LOOKUP_PER_MINUTE],
            Class::Guest => [GUEST_PER_MINUTE, GUEST_BURST, TENANT_GUEST_PER_MINUTE],
        }
    }
}

const CLASSES: [Class; 5] = [
    Class::Read,
    Class::Write,
    Class::Preview,
    Class::Lookup,
    Class::Guest,
];

/// For tests whose subject is concurrency, not the edge: every class's rate keys at their declared maximum, as
/// platform values to set (`Kernel::with_platform_setting`). The limiter still runs on every request with the widest
/// headroom the registry allows, so such a test's outcome never depends on how fast its writes arrive under load
/// (lesson match-16). Read from the registry: a new rate key is covered without editing a test.
#[cfg(feature = "testkit")]
pub fn widest_rates(m: &manifest::Manifest) -> Vec<(&'static str, serde_json::Value)> {
    CLASSES
        .iter()
        .flat_map(|c| c.keys())
        .map(|k| {
            let max = m
                .key(k.0)
                .and_then(|d| d.max)
                .unwrap_or_else(|| panic!("{} declares no max (H11)", k.0));
            (k.0, serde_json::json!(max))
        })
        .collect()
}

/// The route registry, as built into the server: the same file the route fitness test and the scope probes read.
const ROUTE_REGISTRY: &str = include_str!("../routes.yaml");

/// (method, path) of every route declared `preview: true`. A registry that does not parse declares none: every
/// write is then counted as a write (fail closed), and the HTTP test over the registry fails.
static PREVIEW_ROUTES: LazyLock<BTreeSet<(String, String)>> =
    LazyLock::new(|| preview_routes(ROUTE_REGISTRY));

/// The routes a registry text declares `preview: true`, in every section.
pub fn preview_routes(registry: &str) -> BTreeSet<(String, String)> {
    let Ok(reg) = serde_yaml_ng::from_str::<serde_yaml_ng::Value>(registry) else {
        return BTreeSet::new();
    };
    ["routes", "generic_api", "kernel", "test_api"]
        .iter()
        .flat_map(|section| reg[*section].as_sequence().cloned().unwrap_or_default())
        .filter(|r| r["preview"].as_bool() == Some(true))
        .filter_map(|r| {
            Some((
                r["method"].as_str()?.to_string(),
                r["path"].as_str()?.to_string(),
            ))
        })
        .collect()
}

/// A token bucket's shape: `burst` requests at once, refilled at `per_minute`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rate {
    pub per_minute: u32,
    pub burst: u32,
}

/// One tenant's resolved limits (platform value, lowered by the tenant's own where it set one).
#[derive(Debug, Clone, PartialEq)]
pub struct Limits {
    /// Per actor, by class.
    pub actor: [Rate; CLASSES.len()],
    /// For the whole tenant, by class (one minute's worth at once).
    pub tenant: [Rate; CLASSES.len()],
    pub body_max: usize,
    /// How long these values are used before they are read again.
    pub refresh: Duration,
}

fn positive(key: ConfigKey, v: i64) -> PortResult<u32> {
    u32::try_from(v)
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| PortError::Internal(format!("config {}: not a positive limit", key.0)))
}

impl Limits {
    /// Reads every edge limit for the caller's tenant (one read per key, through the declared registry).
    pub async fn read(k: &Kernel, c: &RequestCtx) -> PortResult<Limits> {
        let int = |key: ConfigKey| async move { positive(key, settings::int(k, c, key).await?) };
        let mut actor = [Rate {
            per_minute: 1,
            burst: 1,
        }; CLASSES.len()];
        let mut tenant = actor;
        for class in CLASSES {
            let [rate, burst, tenant_rate] = class.keys();
            actor[class.index()] = Rate {
                per_minute: int(rate).await?,
                burst: int(burst).await?,
            };
            let t = int(tenant_rate).await?;
            tenant[class.index()] = Rate {
                per_minute: t,
                burst: t,
            };
        }
        let body_max = usize::try_from(int(BODY_MAX_BYTES).await?).unwrap_or(usize::MAX);
        let refresh = settings::int(k, c, REFRESH_SECONDS).await?;
        let refresh = Duration::from_secs(u64::try_from(refresh).unwrap_or(0));
        Ok(Limits {
            actor,
            tenant,
            body_max,
            refresh,
        })
    }
}

impl Limits {
    /// The platform's own values, for callers without a tenant (platform operators, ADR 029).
    pub(crate) fn platform(k: &Kernel) -> PortResult<Limits> {
        let int = |key: ConfigKey| -> PortResult<u32> {
            positive(key, k.platform_setting(key)?.as_i64().unwrap_or(0))
        };
        let rates = |class: Class| -> PortResult<(Rate, Rate)> {
            let [rate, burst, all] = class.keys();
            let (rate, burst, all) = (int(rate)?, int(burst)?, int(all)?);
            Ok((
                Rate {
                    per_minute: rate,
                    burst,
                },
                Rate {
                    per_minute: all,
                    burst: all,
                },
            ))
        };
        let [r, w, p, l, g] = [
            rates(CLASSES[0])?,
            rates(CLASSES[1])?,
            rates(CLASSES[2])?,
            rates(CLASSES[3])?,
            rates(CLASSES[4])?,
        ];
        Ok(Limits {
            actor: [r.0, w.0, p.0, l.0, g.0],
            tenant: [r.1, w.1, p.1, l.1, g.1],
            body_max: usize::try_from(int(BODY_MAX_BYTES)?).unwrap_or(usize::MAX),
            refresh: Duration::ZERO,
        })
    }
}

#[derive(Debug, Clone, Copy)]
struct Bucket {
    tokens: f64,
    at: Instant,
    rate: Rate,
}

impl Bucket {
    fn full(rate: Rate, now: Instant) -> Self {
        Bucket {
            tokens: f64::from(rate.burst),
            at: now,
            rate,
        }
    }

    /// Adds what accrued since the last use, at the current rate (a changed limit applies at once).
    fn refill(&mut self, rate: Rate, now: Instant) {
        let dt = now.saturating_duration_since(self.at).as_secs_f64();
        self.tokens = (self.tokens + dt * f64::from(rate.per_minute) / SECONDS_PER_MINUTE)
            .min(f64::from(rate.burst));
        self.at = now;
        self.rate = rate;
    }

    /// `None` when a request may pass now; otherwise how long until one may.
    fn wait(&self) -> Option<Duration> {
        (self.tokens < 1.0).then(|| {
            Duration::from_secs_f64(
                (1.0 - self.tokens) * SECONDS_PER_MINUTE / f64::from(self.rate.per_minute),
            )
        })
    }

    fn is_full(&self) -> bool {
        self.tokens >= f64::from(self.rate.burst)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Holder {
    Actor(TenantId, ActorId),
    Tenant(TenantId),
    /// One guest link of a tenant (a guest has no actor).
    Link(TenantId, kernel_api::Uuid),
    /// One client address, hashed with this process's random key (an address is kept nowhere).
    Address(u64),
}

/// The key client addresses are hashed with: drawn once per process.
static ADDRESS_KEY: LazyLock<std::hash::RandomState> = LazyLock::new(std::hash::RandomState::new);

#[derive(Default)]
struct Buckets {
    map: HashMap<(Holder, Class), Bucket>,
    /// Size after the last sweep: the next sweep runs when the map has doubled (amortised, no fixed size).
    swept: usize,
}

impl Buckets {
    /// Drops idle buckets (full again): a new bucket starts full, so nothing is lost.
    fn sweep(&mut self, now: Instant) {
        if self.map.len() <= self.swept.saturating_mul(2) {
            return;
        }
        self.map.retain(|_, b| {
            b.refill(b.rate, now);
            !b.is_full()
        });
        self.swept = self.map.len();
    }

    fn bucket(&mut self, key: (Holder, Class), rate: Rate, now: Instant) -> &mut Bucket {
        let b = self
            .map
            .entry(key)
            .or_insert_with(|| Bucket::full(rate, now));
        b.refill(rate, now);
        b
    }
}

/// Which limit refused a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Over {
    Actor,
    Tenant,
    Link,
    Address,
}

impl Over {
    pub fn name(self) -> &'static str {
        match self {
            Over::Actor => "actor",
            Over::Tenant => "tenant",
            Over::Link => "link",
            Over::Address => "address",
        }
    }
}

/// The edge's state: the buckets and each tenant's resolved limits. One per process (kept in `AppState`).
#[derive(Default)]
pub struct EdgeLimiter {
    buckets: Mutex<Buckets>,
    limits: Mutex<HashMap<TenantId, (Instant, Limits)>>,
    /// Refused provider messages per client address (`crate::inbound`).
    refusals: crate::auth::Windows,
    /// Refused guest joins per client address (`crate::guests`).
    guest_refusals: crate::auth::Windows,
    /// When each member's request last asked for a line of their sign-ins (`crate::sign_ins`).
    pub(crate) sign_ins: crate::sign_ins::Asked,
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl EdgeLimiter {
    /// Seconds until `address` may send a provider message again, when it had `max` refused in this minute.
    pub(crate) fn refusals_over(&self, address: &str, max: u32, now: Instant) -> Option<u64> {
        self.refusals.over(address, max, now)
    }

    /// Counts one refused provider message of `address`.
    pub(crate) fn refusal(&self, address: String, max: u32, keys_max: usize, now: Instant) {
        // Over the limit already (a racing request): the next one is refused before any work.
        let _ = self.refusals.take(address, max, keys_max, now);
    }

    /// Seconds until `address` may try a guest join again, when it had `max` refused in this minute.
    pub(crate) fn guest_refusals_over(&self, address: &str, max: u32, now: Instant) -> Option<u64> {
        self.guest_refusals.over(address, max, now)
    }

    /// Counts one refused guest join of `address`.
    pub(crate) fn guest_refusal(&self, address: String, max: u32, keys_max: usize, now: Instant) {
        let _ = self.guest_refusals.take(address, max, keys_max, now);
    }

    /// The caller's tenant's limits, read again once `edge.limits_refresh_seconds` has passed.
    pub async fn limits(&self, k: &Kernel, c: &RequestCtx, now: Instant) -> PortResult<Limits> {
        let cached = locked(&self.limits).get(&c.tenant).cloned();
        if let Some((at, l)) = cached
            && now.saturating_duration_since(at) < l.refresh
        {
            return Ok(l);
        }
        let l = Limits::read(k, c).await?;
        locked(&self.limits).insert(c.tenant, (now, l.clone()));
        Ok(l)
    }

    /// Admits one request of `class` by `actor` of `tenant`, or says which limit refuses it and for how long.
    /// Both buckets must hold a token; a refused request takes none (it does no work).
    pub fn take(
        &self,
        tenant: TenantId,
        actor: ActorId,
        class: Class,
        l: &Limits,
        now: Instant,
    ) -> Result<(), (Over, Duration)> {
        let mut b = locked(&self.buckets);
        b.sweep(now);
        let (ra, rt) = (l.actor[class.index()], l.tenant[class.index()]);
        let (ka, kt) = (
            (Holder::Actor(tenant, actor), class),
            (Holder::Tenant(tenant), class),
        );
        if let Some(w) = b.bucket(ka, ra, now).wait() {
            return Err((Over::Actor, w));
        }
        if let Some(w) = b.bucket(kt, rt, now).wait() {
            return Err((Over::Tenant, w));
        }
        b.bucket(ka, ra, now).tokens -= 1.0;
        b.bucket(kt, rt, now).tokens -= 1.0;
        Ok(())
    }

    /// Admits one guest's join (ADR 026, a caller without an account) with the link `link` of `tenant`, from
    /// `address` (the client's address as the trusted edge sent it; `None` where the deployment reads none), or says
    /// which limit refuses it and for how long. The link, the address and the tenant must each hold a token (the link's
    /// and the address's at the guest rate and burst, the tenant's at its guest rate); a refused join takes none.
    /// Counted before any database work: an unknown link costs the same as a valid one.
    pub fn take_guest(
        &self,
        tenant: TenantId,
        link: kernel_api::Uuid,
        address: Option<&str>,
        l: &Limits,
        now: Instant,
    ) -> Result<(), (Over, Duration)> {
        use std::hash::BuildHasher;
        let mut b = locked(&self.buckets);
        b.sweep(now);
        let class = Class::Guest;
        let (rg, rt) = (l.actor[class.index()], l.tenant[class.index()]);
        let mut held = vec![(Over::Link, (Holder::Link(tenant, link), class), rg)];
        if let Some(a) = address {
            let h = ADDRESS_KEY.hash_one(a);
            held.push((Over::Address, (Holder::Address(h), class), rg));
        }
        held.push((Over::Tenant, (Holder::Tenant(tenant), class), rt));
        for (over, key, rate) in &held {
            if let Some(w) = b.bucket(*key, *rate, now).wait() {
                return Err((*over, w));
            }
        }
        for (_, key, rate) in held {
            b.bucket(key, rate, now).tokens -= 1.0;
        }
        Ok(())
    }
}

fn problem(e: PortError) -> Response {
    Problem(e).into_response()
}

fn too_large(max: usize) -> Response {
    problem(PortError::Refused(
        Reason::new("edge.body_too_large").with("max", max),
    ))
}

pub(crate) fn rate_limited(class: Class, over: Over, wait: Duration) -> Response {
    let secs = (wait.as_secs_f64().ceil() as u64).max(1);
    let mut r = problem(PortError::Refused(
        Reason::new("edge.rate_limited")
            .with("class", class.name())
            .with("scope", over.name())
            .with("retry_after", secs),
    ));
    r.headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from(secs));
    r
}

/// The edge layer (`crate::app`): limits, then the handler.
pub(crate) async fn guard(State(s): State<Shared>, req: Request, next: Next) -> Response {
    match admit(&s, req).await {
        Ok(req) => next.run(req).await,
        Err(refused) => *refused,
    }
}

/// A refusal, boxed: a `Response` is too large to return by value in an `Err` (clippy `result_large_err`).
type Refusal = Box<Response>;

async fn admit(s: &Shared, req: Request) -> Result<Request, Refusal> {
    // The matched route (this layer runs after routing; the fallback has none).
    let route = req.extensions().get::<MatchedPath>().map(|p| p.as_str());
    let class = Class::of(req.method(), route, req.uri());
    // The verified caller only: an acting-for header does not change whose limit a request uses. Computed once:
    // the module gate and the handler read it from the request (`SignedIn`).
    let signed = s.auth.caller(&s.kernel, req.headers()).await;
    let caller = signed.as_ref().ok().cloned();
    let limits = match &caller {
        Some(c) => Some(
            s.edge
                .limits(&s.kernel, c, Instant::now())
                .await
                .map_err(|e| Box::new(problem(e)))?,
        ),
        None => None,
    };
    let body_max = match &limits {
        Some(l) => l.body_max,
        None => {
            let v = s
                .kernel
                .platform_setting(BODY_MAX_BYTES)
                .map_err(|e| Box::new(problem(e)))?;
            v.as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .ok_or_else(|| {
                    Box::new(problem(PortError::Internal(format!(
                        "config {}: not a size",
                        BODY_MAX_BYTES.0
                    ))))
                })?
        }
    };
    // An upload takes the files limit instead (ADR 031 decision 3): the edge's stays for JSON bodies. A field's own
    // `max_mb` only lowers it, checked by the kernel.
    let own_limit = match route {
        Some(crate::file_dates::ROUTE) => Some(FILES_MAX_BYTES),
        _ if req.method() != Method::PUT => None,
        Some(crate::files::ROUTE) => Some(FILES_MAX_BYTES),
        Some(crate::config_theme::PICTURES) => Some(PICTURE_MAX_BYTES),
        _ => None,
    };
    let body_max = match (&caller, own_limit) {
        (Some(c), Some(key)) => {
            let v = settings::int(&s.kernel, c, key)
                .await
                .map_err(|e| Box::new(problem(e)))?;
            usize::try_from(v).unwrap_or(usize::MAX)
        }
        _ => body_max,
    };
    let declared = req
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    if declared.is_some_and(|n| n > body_max as u64) {
        return Err(Box::new(too_large(body_max)));
    }
    if let (Some(c), Some(l)) = (&caller, &limits) {
        s.edge
            .take(c.tenant, c.actor, class, l, Instant::now())
            .map_err(|(over, wait)| Box::new(rate_limited(class, over, wait)))?;
        crate::sign_ins::note(s, c, req.headers());
    }
    // A body without a declared length (or longer than declared) is read up to the limit and no further.
    let (mut parts, body) = req.into_parts();
    parts.extensions.insert(crate::auth::SignedIn(signed));
    let bytes = axum::body::to_bytes(body, body_max)
        .await
        .map_err(|_| Box::new(too_large(body_max)))?;
    Ok(Request::from_parts(parts, Body::from(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernel_api::Uuid;

    fn limits(per_minute: u32, burst: u32, tenant: u32) -> Limits {
        Limits {
            actor: [Rate { per_minute, burst }; CLASSES.len()],
            tenant: [Rate {
                per_minute: tenant,
                burst: tenant,
            }; CLASSES.len()],
            body_max: 1024,
            refresh: Duration::ZERO,
        }
    }

    fn ids() -> (TenantId, ActorId, ActorId) {
        (
            TenantId(Uuid::new_v4()),
            ActorId(Uuid::new_v4()),
            ActorId(Uuid::new_v4()),
        )
    }

    /// Burst at once, then one request per `60 / per_minute` seconds; the wait says when the next one passes.
    #[test]
    fn a_bucket_allows_its_burst_then_refills_at_its_rate() {
        let (t, a, _) = ids();
        let e = EdgeLimiter::default();
        let l = limits(6, 2, 1000);
        let t0 = Instant::now();
        assert_eq!(e.take(t, a, Class::Write, &l, t0), Ok(()));
        assert_eq!(e.take(t, a, Class::Write, &l, t0), Ok(()));
        let (over, wait) = e.take(t, a, Class::Write, &l, t0).unwrap_err();
        assert_eq!((over, wait.as_secs()), (Over::Actor, 10), "6 per minute");
        assert!(
            e.take(t, a, Class::Write, &l, t0 + Duration::from_secs(9))
                .is_err(),
            "not refilled yet"
        );
        assert_eq!(
            e.take(t, a, Class::Write, &l, t0 + Duration::from_secs(10)),
            Ok(())
        );
        // Classes have their own buckets.
        assert_eq!(e.take(t, a, Class::Read, &l, t0), Ok(()));
        assert_eq!(e.take(t, a, Class::Preview, &l, t0), Ok(()));
    }

    /// The tenant bucket is shared by its actors; a refused request takes no token from either bucket.
    #[test]
    fn the_tenant_limit_holds_across_actors_and_refusals_cost_nothing() {
        let (t, a, b) = ids();
        let e = EdgeLimiter::default();
        let l = limits(60, 2, 3);
        let now = Instant::now();
        assert_eq!(e.take(t, a, Class::Write, &l, now), Ok(()));
        assert_eq!(e.take(t, a, Class::Write, &l, now), Ok(()));
        assert_eq!(
            e.take(t, a, Class::Write, &l, now).map_err(|x| x.0),
            Err(Over::Actor)
        );
        assert_eq!(
            e.take(t, b, Class::Write, &l, now),
            Ok(()),
            "a's refusal took no tenant token"
        );
        assert_eq!(
            e.take(t, b, Class::Write, &l, now).map_err(|x| x.0),
            Err(Over::Tenant)
        );
        let (other, c, _) = ids();
        assert_eq!(
            e.take(other, c, Class::Write, &l, now),
            Ok(()),
            "another tenant"
        );
    }

    /// A guest's join is counted per link, per client address and per tenant (ADR 026, the guest class): another link
    /// from the same address, or the same link from another address, is held by the bucket it shares; a refused join
    /// takes no token; a deployment that reads no address counts the link and the tenant only.
    #[test]
    fn a_guests_join_is_counted_per_link_per_address_and_per_tenant() {
        let t = TenantId(Uuid::new_v4());
        let (one, two, three) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let e = EdgeLimiter::default();
        let l = limits(60, 1, 3);
        let now = Instant::now();
        let take = |link, address| e.take_guest(t, link, address, &l, now).map_err(|x| x.0);
        assert_eq!(take(one, Some("192.0.2.1")), Ok(()));
        assert_eq!(
            take(one, Some("192.0.2.2")),
            Err(Over::Link),
            "THE SAME LINK FROM ANOTHER ADDRESS IS NOT HELD"
        );
        assert_eq!(
            take(two, Some("192.0.2.1")),
            Err(Over::Address),
            "ANOTHER LINK FROM THE SAME ADDRESS IS NOT HELD"
        );
        // the refusals above took nothing: link two from a new address passes
        assert_eq!(
            take(two, Some("192.0.2.3")),
            Ok(()),
            "A REFUSED GUEST JOIN TOOK A TOKEN"
        );
        assert_eq!(take(three, None), Ok(()));
        assert_eq!(
            take(Uuid::new_v4(), None),
            Err(Over::Tenant),
            "THE TENANT'S GUEST LIMIT DOES NOT HOLD"
        );
        // guests have buckets of their own: a person's write of the same tenant is not held by them
        assert_eq!(
            e.take(t, ActorId(Uuid::new_v4()), Class::Write, &l, now),
            Ok(())
        );
    }

    /// A lowered limit applies to existing buckets at once; idle buckets are dropped without losing anything.
    #[test]
    fn changed_limits_apply_and_idle_buckets_go() {
        let (t, a, _) = ids();
        let e = EdgeLimiter::default();
        let now = Instant::now();
        assert_eq!(e.take(t, a, Class::Read, &limits(60, 5, 100), now), Ok(()));
        let lower = limits(60, 1, 100);
        assert_eq!(e.take(t, a, Class::Read, &lower, now), Ok(()));
        assert!(
            e.take(t, a, Class::Read, &lower, now).is_err(),
            "burst lowered to 1"
        );
        for _ in 0..8 {
            let (t, a, _) = ids();
            e.take(t, a, Class::Read, &lower, now).unwrap();
        }
        // An hour later every earlier bucket is full again (idle); new callers grow the map until a sweep runs.
        let later = now + Duration::from_secs(3600);
        for _ in 0..40 {
            let (t, a, _) = ids();
            e.take(t, a, Class::Read, &lower, later).unwrap();
        }
        let b = locked(&e.buckets);
        assert!(
            !b.map.contains_key(&(Holder::Actor(t, a), Class::Read)),
            "an idle bucket is swept ({} buckets)",
            b.map.len()
        );
        assert!(b.map.len() <= 80, "{}", b.map.len());
    }

    /// A refusal by the tenant limit takes nothing from the actor's bucket either: once the tenant bucket refills,
    /// the refused actor still has what it had (review F2).
    #[test]
    fn a_tenant_refusal_leaves_the_actor_bucket_untouched() {
        let (t, a, b) = ids();
        let e = EdgeLimiter::default();
        // The actor refills slowly (1 a minute), the tenant fast (1 a second), so a token taken from the actor by
        // the refusal would still be missing a second later.
        let l = Limits {
            actor: [Rate {
                per_minute: 1,
                burst: 2,
            }; CLASSES.len()],
            tenant: [Rate {
                per_minute: 60,
                burst: 2,
            }; CLASSES.len()],
            body_max: 1024,
            refresh: Duration::ZERO,
        };
        let t0 = Instant::now();
        assert_eq!(e.take(t, a, Class::Write, &l, t0), Ok(()));
        assert_eq!(e.take(t, b, Class::Write, &l, t0), Ok(()));
        assert_eq!(
            e.take(t, a, Class::Write, &l, t0).map_err(|x| x.0),
            Err(Over::Tenant)
        );
        assert_eq!(
            e.take(t, a, Class::Write, &l, t0 + Duration::from_secs(1)),
            Ok(()),
            "the tenant refusal cost the actor a token"
        );
    }

    #[test]
    fn the_class_follows_the_registry_and_the_handlers_dry_run_parse() {
        let records = Some("/v1/records/{entity}");
        let c = |m: Method, r: Option<&str>, u: &str| Class::of(&m, r, &u.parse().unwrap());
        assert_eq!(
            c(Method::GET, records, "/v1/records/x?dry_run=true"),
            Class::Read
        );
        assert_eq!(c(Method::HEAD, records, "/v1/records/x"), Class::Read);
        assert_eq!(c(Method::POST, records, "/v1/records/x"), Class::Write);
        assert_eq!(
            c(Method::POST, records, "/v1/records/x?dry_run=true"),
            Class::Preview
        );
        assert_eq!(
            c(
                Method::PATCH,
                Some("/v1/records/{entity}/{id}"),
                "/v1/records/x/1?a=b&dry_run=true"
            ),
            Class::Preview
        );
        assert_eq!(
            c(Method::POST, records, "/v1/records/x?dry_run=false"),
            Class::Write
        );
        assert_eq!(
            c(Method::POST, records, "/v1/records/x?dry_run=yes"),
            Class::Write
        );
        // The handler keeps the last value: this runs as a write, so it is counted as one.
        assert_eq!(
            c(
                Method::POST,
                records,
                "/v1/records/x?dry_run=true&dry_run=false"
            ),
            Class::Write
        );
        assert_eq!(
            c(Method::POST, records, "/v1/records/x?dry_run=%74rue"),
            Class::Preview
        );
        // A route whose handler ignores `dry_run` (not declared `preview`), and the fallback, write.
        assert_eq!(
            c(
                Method::POST,
                Some("/v1/views/{entity}"),
                "/v1/views/x?dry_run=true"
            ),
            Class::Write
        );
        assert_eq!(
            c(
                Method::DELETE,
                Some("/v1/views/{entity}/{id}"),
                "/v1/views/x/1?dry_run=true"
            ),
            Class::Write
        );
        assert_eq!(c(Method::POST, None, "/nowhere?dry_run=true"), Class::Write);
        // A declared route with another method is not a preview route.
        assert_eq!(
            c(Method::PUT, records, "/v1/records/x?dry_run=true"),
            Class::Write
        );
    }

    /// The registry declares exactly the routes whose handler honours `dry_run` (the HTTP test checks each).
    #[test]
    fn the_registry_declares_the_preview_routes() {
        let got = preview_routes(ROUTE_REGISTRY);
        let want: BTreeSet<(String, String)> = [
            ("POST", "/v1/commands/{entity}/{id}/{command}"),
            ("POST", "/v1/occurrences"),
            ("POST", "/v1/occurrences/{id}/edit"),
            ("POST", "/v1/occurrences/{id}/participants"),
            ("POST", "/v1/occurrences/{id}/guests"),
            ("POST", "/v1/bookings/{id}/cancel"),
            ("POST", "/v1/bookings/{id}/invite"),
            ("POST", "/v1/bookings/{id}"),
            ("POST", "/v1/occurrences/{id}/participants/remove"),
            ("POST", "/v1/occurrences/{id}/pupils"),
            ("PUT", "/v1/occurrences/{id}/assignment"),
            ("POST", "/v1/pairs/extend"),
            ("POST", "/v1/people/{id}/engagement"),
            ("POST", "/v1/bookings/{id}/attendance"),
            ("POST", "/v1/pairs/plan"),
            ("POST", "/v1/pairs/{id}/extend"),
            ("POST", "/v1/pairs/{id}/sessions"),
            ("POST", "/v1/period-reports"),
            ("POST", "/v1/records/{entity}"),
            ("PATCH", "/v1/records/{entity}/{id}"),
            ("POST", "/v1/records/{entity}/{id}/{command}"),
            ("PATCH", "/v1/settings"),
            ("POST", "/v1/series"),
            ("POST", "/v1/series/{id}/extend"),
        ]
        .map(|(m, p)| (m.to_string(), p.to_string()))
        .into();
        assert_eq!(got, want);
        assert!(
            preview_routes("not: [yaml").is_empty(),
            "a broken registry declares no preview route"
        );
    }
}
