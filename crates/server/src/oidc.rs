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
//! for a set over `identity.jwks_max_bytes` or a fetch over `identity.jwks_fetch_timeout_seconds`): an expired key
//! set is never used, so a key the provider withdrew stops working within the cache time (fail closed).
//!
//! A missing `Authorization` header, or one that is not `Bearer <token>` (the scheme in any letter case, RFC 7235;
//! exactly one space, see `bearer`), is `auth.missing_token`; anything after the scheme and its space that is not such
//! a token is `auth.invalid_token`.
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

/// Whether a token names `audience`: `aud` is one text or a list of them (RFC 7519, 4.1.3).
fn names_audience(c: &Claims, audience: &str) -> bool {
    match c.rest.get("aud") {
        Some(serde_json::Value::String(a)) => a == audience,
        Some(serde_json::Value::Array(l)) => l.iter().any(|a| a.as_str() == Some(audience)),
        _ => false,
    }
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
    /// An audience whose tokens are never accepted, even when they also name this verifier's own (ADR 029: an
    /// operator token and a tenant token are never one token).
    refused: Option<String>,
    http: reqwest::Client,
    keys: RwLock<Keys>,
    /// One fetch at a time; the others wait for its result.
    fetching: Mutex<()>,
}

/// The token of an `Authorization: Bearer <token>` header: the scheme in any letter case (RFC 7235, 2.1: auth schemes
/// are case-insensitive), then exactly one space; whatever follows is the token (empty or not, it is checked as one).
/// `None` is `auth.missing_token`. RFC 7235 allows one or more spaces after the scheme: exactly one is a deliberate,
/// fail-closed narrowing (a second space becomes part of the token, which then fails as `auth.invalid_token`).
pub(crate) fn bearer(header: Option<&str>) -> Option<&str> {
    let (scheme, token) = header?.split_once(' ')?;
    scheme.eq_ignore_ascii_case("bearer").then_some(token)
}

/// No `Bearer <token>` in the `Authorization` header (`bearer` gave `None`): the one constructor of this refusal, for
/// every path that reads the header.
pub(crate) fn missing_token() -> PortError {
    PortError::Invalid(Reason::new("auth.missing_token"))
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
            refused: None,
            http,
            keys: RwLock::new(Keys::default()),
            fetching: Mutex::new(()),
        })
    }

    /// Refuses every token that names `audience`, whatever else it names.
    pub(crate) fn refusing(mut self, audience: &str) -> Self {
        self.refused = Some(audience.to_string());
        self
    }

    pub fn config(&self) -> &OidcConfig {
        &self.cfg
    }

    /// Verifies `Authorization: Bearer <jwt>`.
    pub async fn verify(&self, header: Option<&str>) -> Result<IdpIdentity, PortError> {
        let token = bearer(header).ok_or_else(missing_token)?;
        self.verify_token(token).await
    }

    /// Verifies the token of an `Authorization` header (what follows the scheme, [`bearer`]).
    pub async fn verify_token(&self, token: &str) -> Result<IdpIdentity, PortError> {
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
        if self
            .refused
            .as_deref()
            .is_some_and(|a| names_audience(&c, a))
        {
            return Err(invalid());
        }
        Self::identity_of(c)
    }

    /// The identity of a token whose signature, issuer, audience and times `decode` has checked: the claims the server
    /// reads beyond those. A non-blank `sub`; no ID-token claim; a non-blank text `jti` and `client_id`; the provider's
    /// organisation when it is a non-empty text.
    fn identity_of(c: Claims) -> Result<IdpIdentity, PortError> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn verifier() -> OidcVerifier {
        OidcVerifier::new(OidcConfig {
            issuer: "https://idp.example.test".into(),
            audience: "kernel".into(),
            // Never fetched: each case below is refused before a key is looked up.
            jwks_url: "https://idp.example.test/keys".into(),
            cache: Duration::from_secs(60),
            refetch: Duration::from_secs(60),
            leeway_seconds: 0,
            max_bytes: 1024,
            fetch_timeout: Duration::from_secs(1),
        })
        .unwrap()
    }

    /// `Authorization`, case by case, up to the key lookup (lesson signin-8).
    #[tokio::test]
    async fn authorization_header_table() {
        let no_kid = jsonwebtoken::encode(
            &jsonwebtoken::Header::new(Algorithm::HS256),
            &json!({ "sub": "u" }),
            &jsonwebtoken::EncodingKey::from_secret(b"k"),
        )
        .unwrap();
        let no_kid = format!("Bearer {no_kid}");
        let cases: &[(&str, Option<&str>, &str)] = &[
            ("missing", None, "auth.missing_token"),
            ("empty", Some(""), "auth.missing_token"),
            ("another scheme", Some("Basic dTpw"), "auth.missing_token"),
            ("scheme only", Some("Bearer"), "auth.missing_token"),
            ("no space", Some("Bearerabc.def.ghi"), "auth.missing_token"),
            (
                "scheme in another word",
                Some("Bearers abc.def.ghi"),
                "auth.missing_token",
            ),
            (
                "tab, not a space",
                Some("Bearer\tabc.def.ghi"),
                "auth.missing_token",
            ),
            (
                "lower-case scheme",
                Some("bearer abc.def.ghi"),
                "auth.invalid_token",
            ),
            (
                "upper-case scheme",
                Some("BEARER abc.def.ghi"),
                "auth.invalid_token",
            ),
            ("empty token", Some("Bearer "), "auth.invalid_token"),
            (
                "garbage token",
                Some("Bearer not-a-token"),
                "auth.invalid_token",
            ),
            (
                "two spaces",
                Some("Bearer  abc.def.ghi"),
                "auth.invalid_token",
            ),
            ("no key id", Some(no_kid.as_str()), "auth.invalid_token"),
        ];
        let v = verifier();
        for (what, header, code) in cases {
            let e = v.verify(*header).await.unwrap_err();
            assert_eq!(e.reason().code, *code, "{what}: {header:?}");
        }
    }

    /// An access token's claims as the provider issues them (spike S7).
    fn access() -> Value {
        json!({
            "sub": "user-1", "iss": "https://idp.example.test", "exp": 2_000_000_000,
            "jti": "t-1", "client_id": "app-1", ORG_CLAIM: "org-1",
        })
    }

    /// The claims the server reads after the signature, case by case: `None` is `auth.invalid_token`, `Some` the
    /// organisation it keeps.
    #[test]
    fn token_claims_table() {
        let with = |k: &str, v: Value| {
            let mut c = access();
            c[k] = v;
            c
        };
        let without = |k: &str| {
            let mut c = access();
            c.as_object_mut().unwrap().remove(k);
            c
        };
        let cases: Vec<(&str, Value, Option<Option<&str>>)> = vec![
            ("an access token", access(), Some(Some("org-1"))),
            ("empty sub", with("sub", json!("")), None),
            ("blank sub", with("sub", json!("  ")), None),
            ("nonce", with("nonce", json!("n")), None),
            ("at_hash", with("at_hash", json!("h")), None),
            ("auth_time", with("auth_time", json!(1)), None),
            ("amr", with("amr", json!(["pwd"])), None),
            ("a null ID-token claim", with("nonce", Value::Null), None),
            ("no jti", without("jti"), None),
            ("blank jti", with("jti", json!(" ")), None),
            ("jti not text", with("jti", json!(7)), None),
            ("no client_id", without("client_id"), None),
            ("empty client_id", with("client_id", json!("")), None),
            (
                "client_id not text",
                with("client_id", json!(["app-1"])),
                None,
            ),
            ("no organisation", without(ORG_CLAIM), Some(None)),
            ("empty organisation", with(ORG_CLAIM, json!("")), Some(None)),
            (
                "organisation not text",
                with(ORG_CLAIM, json!(1)),
                Some(None),
            ),
        ];
        for (what, claims, want) in cases {
            let c: Claims = serde_json::from_value(claims).unwrap();
            match (OidcVerifier::identity_of(c), want) {
                (Ok(id), Some(org)) => {
                    assert_eq!(
                        (id.subject.as_str(), id.org.as_deref(), id.expires_at),
                        ("user-1", org, 2_000_000_000),
                        "{what}"
                    );
                    assert_eq!(id.issuer, "https://idp.example.test", "{what}");
                }
                (Err(e), None) => assert_eq!(e.reason().code, "auth.invalid_token", "{what}"),
                (got, _) => panic!("{what}: {got:?}"),
            }
        }
        // `sub`, `iss` and `exp` are required to read the claims at all (`decode` refuses the token otherwise).
        for k in ["sub", "iss", "exp"] {
            assert!(
                serde_json::from_value::<Claims>(without(k)).is_err(),
                "{k} required"
            );
        }
        assert!(
            serde_json::from_value::<Claims>(with("sub", json!(1))).is_err(),
            "sub must be text"
        );
    }

    /// The scheme in any letter case, then one space, then the token as sent (lesson signin-9).
    #[test]
    fn bearer_scheme_table() {
        let cases: &[(Option<&str>, Option<&str>)] = &[
            (None, None),
            (Some(""), None),
            (Some("Bearer"), None),
            (Some("Basic dTpw"), None),
            (Some("Bearerabc"), None),
            (Some("Bearer\tabc"), None),
            (Some("Bearer abc"), Some("abc")),
            (Some("bearer abc"), Some("abc")),
            (Some("BEARER abc"), Some("abc")),
            (Some("bEaReR abc"), Some("abc")),
            (Some("Bearer "), Some("")),
            (Some("Bearer  abc"), Some(" abc")),
            (Some("Bearer a b"), Some("a b")),
        ];
        for (header, want) in cases {
            assert_eq!(bearer(*header), *want, "scheme of {header:?}");
        }
    }
}
