//! Sign-in tokens from the identity provider (ADR 006): an OIDC access token, verified against the provider's
//! published keys (JWKS). Used through its API only: this module fetches the key set over HTTPS and verifies the
//! signature locally; nothing of the provider is linked in.
//!
//! What a token must be to pass:
//! - signed with RS256 by a key of the declared key set, named by the token's `kid` (no other algorithm, no
//!   `none`, no HMAC with the public key);
//! - issued by the declared issuer, for the declared audience, not expired (beyond the declared leeway), not used
//!   before `nbf`, with a non-empty `sub`;
//! - an access token: it carries `jti` and `client_id`, and no ID-token claim (`nonce`, `at_hash`, `auth_time`,
//!   `amr`): the provider signs both kinds with the same keys and audience (spike S7);
//! - signed by a key published for signing (a key whose `use` is not `sig` is skipped).
//!
//! Every such refusal is `auth.invalid_token` (no detail to the caller). Keys are cached for
//! `identity.jwks_cache_seconds`; a token naming an unknown key refetches the set, at most once per
//! `identity.jwks_refetch_seconds`. When the set cannot be fetched and no fresh copy is cached, the answer is
//! `auth.idp_unavailable`, and no fetch is tried again within `identity.jwks_refetch_seconds` of a failed one (also
//! for a set over `identity.jwks_max_bytes` or a fetch over
//! `identity.jwks_fetch_timeout_seconds`): an expired key set is never used, so a key the provider withdrew stops working within
//! the cache time (fail closed).
//!
//! The issuer, audience and key set URL are infrastructure (`config/env.yaml`); the cache and leeway are declared
//! platform config keys (`packs/core/config-registry.yaml`).
use std::collections::HashMap;
use std::time::{Duration, Instant};

use jsonwebtoken::jwk::{AlgorithmParameters, JwkSet};
use jsonwebtoken::{Algorithm, DecodingKey, Validation};
use kernel_api::{ConfigKey, PortError, Reason};
use serde::Deserialize;
use tokio::sync::{Mutex, RwLock};

const ISSUER_VAR: &str = "AP_OIDC_ISSUER";
const AUDIENCE_VAR: &str = "AP_OIDC_AUDIENCE";
const JWKS_URL_VAR: &str = "AP_OIDC_JWKS_URL";

pub const JWKS_CACHE_SECONDS: ConfigKey = ConfigKey("identity.jwks_cache_seconds");
pub const JWKS_REFETCH_SECONDS: ConfigKey = ConfigKey("identity.jwks_refetch_seconds");
pub const LEEWAY_SECONDS: ConfigKey = ConfigKey("identity.token_leeway_seconds");
pub const JWKS_MAX_BYTES: ConfigKey = ConfigKey("identity.jwks_max_bytes");
pub const JWKS_FETCH_TIMEOUT_SECONDS: ConfigKey = ConfigKey("identity.jwks_fetch_timeout_seconds");

/// Claims an ID token carries and an access token does not.
const ID_TOKEN_CLAIMS: [&str; 4] = ["nonce", "at_hash", "auth_time", "amr"];
/// The organisation the provider's user belongs to (protocol claim of the provider, ADR 006).
const ORG_CLAIM: &str = "urn:zitadel:iam:user:resourceowner:id";

/// Where tokens come from and how long keys are kept.
#[derive(Debug, Clone)]
pub struct OidcConfig {
    pub issuer: String,
    pub audience: String,
    pub jwks_url: String,
    pub cache: Duration,
    pub refetch: Duration,
    pub leeway_seconds: u64,
    /// A larger key set is refused: a JWKS holds a handful of keys.
    pub max_bytes: usize,
    pub fetch_timeout: Duration,
}

impl OidcConfig {
    /// The declared environment variables and the platform values of the config keys (`setting` reads one).
    pub fn from_env(
        setting: impl Fn(ConfigKey) -> Result<serde_json::Value, PortError>,
    ) -> Result<Self, String> {
        // Literal names: `crates/fitness/tests/env.rs` checks each read against `config/env.yaml`.
        let var =
            |v: Result<String, std::env::VarError>, n: &str| v.map_err(|_| format!("set {n}"));
        let secs = |k: ConfigKey| {
            setting(k)
                .ok()
                .and_then(|v| v.as_u64())
                .ok_or_else(|| format!("config key {} has no platform value", k.0))
        };
        Self {
            issuer: var(std::env::var("AP_OIDC_ISSUER"), ISSUER_VAR)?,
            audience: var(std::env::var("AP_OIDC_AUDIENCE"), AUDIENCE_VAR)?,
            jwks_url: var(std::env::var("AP_OIDC_JWKS_URL"), JWKS_URL_VAR)?,
            cache: Duration::from_secs(secs(JWKS_CACHE_SECONDS)?),
            refetch: Duration::from_secs(secs(JWKS_REFETCH_SECONDS)?),
            leeway_seconds: secs(LEEWAY_SECONDS)?,
            max_bytes: usize::try_from(secs(JWKS_MAX_BYTES)?).map_err(|e| e.to_string())?,
            fetch_timeout: Duration::from_secs(secs(JWKS_FETCH_TIMEOUT_SECONDS)?),
        }
        .checked()
    }

    /// Refuses an empty issuer or audience and a key set URL that is not HTTPS (plain HTTP only to a loopback
    /// address, for local runs and tests).
    pub fn checked(self) -> Result<Self, String> {
        if self.issuer.trim().is_empty() {
            return Err(format!("{ISSUER_VAR} is empty"));
        }
        if self.audience.trim().is_empty() {
            return Err(format!("{AUDIENCE_VAR} is empty"));
        }
        let url = reqwest::Url::parse(&self.jwks_url)
            .map_err(|e| format!("{JWKS_URL_VAR} is not a URL: {e}"))?;
        let host = url.host_str().unwrap_or("");
        let loopback = host == "localhost"
            || host
                .trim_start_matches('[')
                .trim_end_matches(']')
                .parse::<std::net::IpAddr>()
                .is_ok_and(|a| a.is_loopback());
        match url.scheme() {
            "https" => {}
            "http" if loopback => {}
            s => return Err(format!("{JWKS_URL_VAR} must be https, not {s}")),
        }
        Ok(self)
    }
}

/// Who the provider says signed in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdpIdentity {
    pub issuer: String,
    pub subject: String,
    /// The provider's organisation of the user, when the token carries it.
    pub org: Option<String>,
    /// Expiry of the token (seconds since the epoch): nothing derived from it may outlive it (ADR 006, 3).
    pub expires_at: i64,
}

#[derive(Deserialize)]
struct Claims {
    sub: String,
    iss: String,
    exp: i64,
    #[serde(flatten)]
    rest: serde_json::Map<String, serde_json::Value>,
}

#[derive(Default)]
struct Keys {
    by_kid: HashMap<String, DecodingKey>,
    fetched: Option<Instant>,
    /// The last failed fetch: none is tried again within `refetch` of it (the provider is down or refusing).
    failed: Option<Instant>,
}

enum Lookup {
    Found(DecodingKey),
    /// The cached set is fresh and does not hold the key.
    Unknown,
    /// No fresh set is cached.
    Stale,
}

pub struct OidcVerifier {
    cfg: OidcConfig,
    http: reqwest::Client,
    keys: RwLock<Keys>,
    /// One fetch at a time; the others wait for its result.
    fetching: Mutex<()>,
}

fn invalid() -> PortError {
    PortError::Invalid(Reason::new("auth.invalid_token"))
}

fn unavailable() -> PortError {
    PortError::Unavailable(Reason::new("auth.idp_unavailable"))
}

/// A response body read chunk by chunk, refused (`auth.idp_unavailable`) as soon as it passes `max` bytes: an
/// oversized or endless answer is never held whole in memory.
pub(crate) async fn read_capped(
    mut r: reqwest::Response,
    max: usize,
) -> Result<Vec<u8>, PortError> {
    // A declared length over the cap is refused before reading anything; the chunk count below holds the cap for
    // an answer without (or lying about) its length.
    if r.content_length().is_some_and(|n| n > max as u64) {
        return Err(unavailable());
    }
    let mut body = Vec::new();
    while let Some(chunk) = r.chunk().await.map_err(|_| unavailable())? {
        if body.len() + chunk.len() > max {
            return Err(unavailable());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

impl OidcVerifier {
    pub fn new(cfg: OidcConfig) -> Result<Self, String> {
        let cfg = cfg.checked()?;
        let http = reqwest::Client::builder()
            .timeout(cfg.fetch_timeout)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| format!("http client: {e}"))?;
        Ok(Self {
            cfg,
            http,
            keys: RwLock::new(Keys::default()),
            fetching: Mutex::new(()),
        })
    }

    pub fn config(&self) -> &OidcConfig {
        &self.cfg
    }

    /// Verifies `Authorization: Bearer <jwt>`.
    pub async fn verify(&self, header: Option<&str>) -> Result<IdpIdentity, PortError> {
        let token = header
            .and_then(|h| h.strip_prefix("Bearer "))
            .ok_or_else(|| PortError::Invalid(Reason::new("auth.missing_token")))?;
        // The algorithm is checked by `decode` (only RS256, and only with an RSA key): no `none`, no HMAC keyed
        // with the public key.
        let head = jsonwebtoken::decode_header(token).map_err(|_| invalid())?;
        let kid = head.kid.ok_or_else(invalid)?;
        let key = self.key(&kid).await?;
        let mut v = Validation::new(Algorithm::RS256);
        v.algorithms = vec![Algorithm::RS256];
        v.set_issuer(&[&self.cfg.issuer]);
        v.set_audience(&[&self.cfg.audience]);
        v.set_required_spec_claims(&["exp", "iss", "sub", "aud"]);
        v.validate_exp = true;
        v.validate_nbf = true;
        v.leeway = self.cfg.leeway_seconds;
        let c = jsonwebtoken::decode::<Claims>(token, &key, &v)
            .map_err(|_| invalid())?
            .claims;
        if c.sub.trim().is_empty() || ID_TOKEN_CLAIMS.iter().any(|k| c.rest.contains_key(*k)) {
            return Err(invalid());
        }
        // And positively an access token: the provider's access tokens carry a token id and the client they were
        // issued to (spike S7); an ID token or another kind of signed token without them is refused.
        let present = |k: &str| {
            c.rest
                .get(k)
                .and_then(|v| v.as_str())
                .is_some_and(|v| !v.trim().is_empty())
        };
        if !(present("jti") && present("client_id")) {
            return Err(invalid());
        }
        Ok(IdpIdentity {
            issuer: c.iss,
            subject: c.sub,
            org: c
                .rest
                .get(ORG_CLAIM)
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            expires_at: c.exp,
        })
    }

    async fn lookup(&self, kid: &str) -> (Lookup, Option<Instant>) {
        let k = self.keys.read().await;
        let fresh = k.fetched.is_some_and(|t| t.elapsed() < self.cfg.cache);
        let found = if fresh {
            match k.by_kid.get(kid) {
                Some(d) => Lookup::Found(d.clone()),
                None => Lookup::Unknown,
            }
        } else {
            Lookup::Stale
        };
        (found, k.fetched)
    }

    /// The key named `kid`: from a fresh cached set, else from a new fetch.
    async fn key(&self, kid: &str) -> Result<DecodingKey, PortError> {
        match self.lookup(kid).await.0 {
            Lookup::Found(k) => return Ok(k),
            Lookup::Unknown | Lookup::Stale => {}
        }
        let _one = self.fetching.lock().await;
        // Another request may have fetched while this one waited.
        let (found, fetched) = self.lookup(kid).await;
        match found {
            Lookup::Found(k) => return Ok(k),
            // A fresh set without the key is refetched only after `refetch`: a stream of tokens with made-up
            // key ids must not turn into a stream of requests to the provider.
            Lookup::Unknown if fetched.is_some_and(|t| t.elapsed() < self.cfg.refetch) => {
                return Err(invalid());
            }
            Lookup::Unknown | Lookup::Stale => {}
        }
        // While the provider is failing, requests waiting on keys do not each try it again.
        if self
            .keys
            .read()
            .await
            .failed
            .is_some_and(|t| t.elapsed() < self.cfg.refetch)
        {
            return Err(unavailable());
        }
        let set = match self.fetch().await {
            Ok(set) => set,
            Err(e) => {
                self.keys.write().await.failed = Some(Instant::now());
                return Err(e);
            }
        };
        let mut k = self.keys.write().await;
        *k = Keys {
            by_kid: set,
            fetched: Some(Instant::now()),
            failed: None,
        };
        k.by_kid.get(kid).cloned().ok_or_else(invalid)
    }

    /// Fetches the key set and keeps its RSA signing keys that have a key id.
    async fn fetch(&self) -> Result<HashMap<String, DecodingKey>, PortError> {
        let r = self
            .http
            .get(&self.cfg.jwks_url)
            .send()
            .await
            .map_err(|_| unavailable())?;
        if !r.status().is_success() {
            return Err(unavailable());
        }
        let body = read_capped(r, self.cfg.max_bytes).await?;
        let set: JwkSet = serde_json::from_slice(&body).map_err(|_| unavailable())?;
        let mut keys = HashMap::new();
        for j in &set.keys {
            let (Some(kid), AlgorithmParameters::RSA(_)) = (&j.common.key_id, &j.algorithm) else {
                continue;
            };
            // A key published for another use (encryption) is not a signing key.
            if j.common
                .public_key_use
                .as_ref()
                .is_some_and(|u| !matches!(u, jsonwebtoken::jwk::PublicKeyUse::Signature))
            {
                continue;
            }
            // A key published for another algorithm is not an RS256 key.
            if j.common
                .key_algorithm
                .is_some_and(|a| !matches!(a, jsonwebtoken::jwk::KeyAlgorithm::RS256))
            {
                continue;
            }
            if let Ok(d) = DecodingKey::from_jwk(j) {
                keys.insert(kid.clone(), d);
            }
        }
        Ok(keys)
    }
}
