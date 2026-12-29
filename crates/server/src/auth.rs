//! Sign-in at the edge (ADR 006). A request carries the identity provider's access token
//! (`Authorization: Bearer`) and the tenant it acts in (`X-Tenant`); the token is verified (`oidc`) and the
//! kernel maps its subject to the tenant's person (`Kernel::sign_in`: account, link, membership). The tenant is a
//! choice the client makes and the server checks: a token of a person who is not a member there is
//! `identity.not_member`, never another tenant's data (guard GT4). `X-Acting-For` names the subject when the user
//! acts for someone; the kernel checks it on every request.
//!
//! An invitation is redeemed with the same token and tenant at `POST /v1/sign-in/invitations/{id}/redeem`: the
//! provider's userinfo endpoint gives the verified email the kernel compares with the invited one.
//!
//! `DevAuth` (HS256, a key made at start-up, tenant and actor in the token) exists only with the `testkit` feature:
//! tests and the seeded demo. A production build has no other way in than the identity provider.
use std::str::FromStr;

use axum::http::{HeaderMap, HeaderName};
use kernel::Kernel;
use kernel_api::{ActorId, PortError, Reason, RequestCtx, SYSTEM_ACTOR, TenantId, Uuid};
use serde::Deserialize;

use crate::oidc::{IdpIdentity, OidcConfig, OidcVerifier};

fn header<'a>(h: &'a HeaderMap, name: &str) -> Option<&'a str> {
    h.get(name).and_then(|v| v.to_str().ok())
}

fn tenant_of(h: &HeaderMap) -> Result<TenantId, PortError> {
    header(h, "x-tenant")
        .and_then(|t| Uuid::parse_str(t.trim()).ok())
        .map(TenantId)
        .ok_or_else(|| PortError::Invalid(Reason::new("auth.tenant_missing")))
}

/// The context of a verified actor, acting for themself or for the subject the header names.
fn acting(
    tenant: TenantId,
    actor: ActorId,
    acting_for: Option<&str>,
) -> Result<RequestCtx, PortError> {
    // The system principal is never a user.
    if actor == SYSTEM_ACTOR {
        return Err(PortError::Invalid(Reason::new("auth.invalid_token")));
    }
    let subject = match acting_for {
        Some(s) => ActorId(
            Uuid::parse_str(s).map_err(|_| PortError::Invalid(Reason::new("auth.bad_subject")))?,
        ),
        None => actor,
    };
    Ok(RequestCtx::on_behalf(tenant, actor, subject))
}

/// How requests sign in.
pub enum Auth {
    /// The identity provider (every production build's api role).
    Oidc(Box<SignIn>),
    /// Nobody signs in: the worker and migrate roles serve no requests.
    Closed,
    /// Dev tokens: tests and the seeded demo only.
    #[cfg(feature = "testkit")]
    Dev(DevAuth),
}

impl Auth {
    /// The request's context: verified token, checked tenant membership, optional acting-for subject.
    pub async fn verify(&self, kernel: &Kernel, h: &HeaderMap) -> Result<RequestCtx, PortError> {
        self.verify_as(kernel, h, header(h, "x-acting-for")).await
    }

    /// The verified caller acting for themself (the edge limits key on the caller, not on whom they act for).
    pub async fn caller(&self, kernel: &Kernel, h: &HeaderMap) -> Result<RequestCtx, PortError> {
        self.verify_as(kernel, h, None).await
    }

    /// The client's address as the trusted edge sent it, for limits on callers who are nobody in a tenant. `None`
    /// where the deployment reads none (no identity provider: tests and dev tokens); missing where it does is refused.
    pub(crate) fn client_address(&self, h: &HeaderMap) -> Result<Option<String>, PortError> {
        match self {
            Auth::Oidc(s) => match &s.address_header {
                Some(name) => client_address(h, name)
                    .map(Some)
                    .ok_or_else(address_missing),
                None => Ok(None),
            },
            _ => Ok(None),
        }
    }

    async fn verify_as(
        &self,
        kernel: &Kernel,
        h: &HeaderMap,
        acting_for: Option<&str>,
    ) -> Result<RequestCtx, PortError> {
        match self {
            Auth::Oidc(s) => {
                let id = s.verifier.verify(header(h, "authorization")).await?;
                let tenant = tenant_of(h)?;
                let actor = kernel.sign_in(tenant, &id.issuer, &id.subject).await?;
                acting(tenant, actor, acting_for)
            }
            Auth::Closed => Err(crate::oidc::missing_token()),
            #[cfg(feature = "testkit")]
            Auth::Dev(d) => d.verify(header(h, "authorization"), acting_for),
        }
    }

    /// The subject an operator token proves (ADR 029); without an operator door, no platform route exists.
    pub(crate) async fn operator(&self, token: Option<&str>) -> Result<IdpIdentity, PortError> {
        let closed = || PortError::Refused(Reason::new("route.not_found"));
        match self {
            Auth::Oidc(s) => {
                let door = s.operators.as_ref().ok_or_else(closed)?;
                door.verify(token).await
            }
            Auth::Closed => Err(closed()),
            #[cfg(feature = "testkit")]
            Auth::Dev(d) if d.has_operators() => d.verify_operator(token),
            #[cfg(feature = "testkit")]
            Auth::Dev(_) => Err(closed()),
        }
    }
}

#[cfg(feature = "testkit")]
impl Auth {
    /// A dev token (tests and the test API): refused while the server signs in with the identity provider.
    pub fn issue(
        &self,
        tenant: TenantId,
        actor: ActorId,
        ttl_seconds: i64,
    ) -> Result<String, PortError> {
        match self {
            Auth::Dev(d) => d.issue(tenant, actor, ttl_seconds),
            _ => Err(PortError::Refused(Reason::new(
                "test_api.production_tenant",
            ))),
        }
    }

    /// A dev token of the operator `subject` ([`DevAuth::with_operators`]).
    pub fn issue_operator(&self, subject: &str, ttl_seconds: i64) -> Result<String, PortError> {
        match self {
            Auth::Dev(d) => d.issue_operator(subject, ttl_seconds),
            _ => Err(PortError::Refused(Reason::new("route.not_found"))),
        }
    }

    /// The context of a dev token (tests that need one without a request).
    pub fn verify_dev(
        &self,
        header: Option<&str>,
        acting_for: Option<&str>,
    ) -> Result<RequestCtx, PortError> {
        match self {
            Auth::Dev(d) => d.verify(header, acting_for),
            _ => Err(PortError::Invalid(Reason::new("auth.invalid_token"))),
        }
    }
}

#[cfg(feature = "testkit")]
impl From<DevAuth> for Auth {
    fn from(d: DevAuth) -> Self {
        Auth::Dev(d)
    }
}

/// The verified caller of one request, computed once by the edge (`crate::edge`) and read by the module gate and the
/// handler from the request's extensions: sign-in runs once per request.
#[derive(Clone)]
pub struct SignedIn(pub Result<RequestCtx, PortError>);

impl SignedIn {
    /// The handler's context: the caller, acting for the subject the request names (checked by the kernel).
    pub fn with_acting_for(&self, h: &HeaderMap) -> Result<RequestCtx, PortError> {
        let c = self.0.clone()?;
        acting(c.tenant, c.actor, header(h, "x-acting-for"))
    }
}

/// Redeem attempts allowed per minute: by the signed-in subject and by the client address. A redeemer is nobody
/// in the tenant yet, so the edge's per-member limits do not hold them (review of sign-in, lesson signin-4).
#[derive(Debug, Clone, Copy)]
pub struct RedeemLimits {
    pub per_subject: u32,
    pub per_address: u32,
    /// Most keys each limiter map keeps (one map for subjects, one for addresses): a memory bound; at it, expired
    /// windows go first, then the oldest live one (`Windows::take`).
    pub keys_max: usize,
}

pub const REDEEM_PER_SUBJECT: kernel_api::ConfigKey =
    kernel_api::ConfigKey("identity.redeem_per_minute_subject");
pub const REDEEM_PER_ADDRESS: kernel_api::ConfigKey =
    kernel_api::ConfigKey("identity.redeem_per_minute_address");
const WINDOW: std::time::Duration = std::time::Duration::from_secs(60);
pub const REDEEM_KEYS_MAX: kernel_api::ConfigKey =
    kernel_api::ConfigKey("identity.redeem_limiter_keys_max");

/// The declared bound of each limiter map's keys.
pub(crate) fn keys_max(kernel: &Kernel) -> Result<usize, PortError> {
    kernel
        .platform_setting(REDEEM_KEYS_MAX)?
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| PortError::Internal(format!("config {}: not a limit", REDEEM_KEYS_MAX.0)))
}

/// Fixed one-minute windows per key. At the declared key bound, expired windows are dropped first, then the oldest
/// live window is evicted (a flood of new addresses cannot grow the map without bound; an evicted key starts afresh).
#[derive(Default)]
pub(crate) struct Windows(
    std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, u32)>>,
);

impl Windows {
    /// Seconds until `key`'s window ends, when it already holds `max` attempts. Counts nothing.
    pub(crate) fn over(&self, key: &str, max: u32, now: std::time::Instant) -> Option<u64> {
        let m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let (start, n) = *m.get(key)?;
        let age = now.duration_since(start);
        (age < WINDOW && n >= max).then(|| (WINDOW - age).as_secs().max(1))
    }

    /// Counts one attempt for `key`; the refusal says how many seconds until its window ends.
    pub(crate) fn take(
        &self,
        key: String,
        max: u32,
        keys_max: usize,
        now: std::time::Instant,
    ) -> Result<(), u64> {
        let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if m.len() >= keys_max {
            m.retain(|_, (start, _)| now.duration_since(*start) < WINDOW);
        }
        while m.len() >= keys_max {
            let Some(oldest) = m
                .iter()
                .min_by_key(|(_, (start, _))| *start)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            m.remove(&oldest);
        }
        let e = m.entry(key).or_insert((now, 0));
        if now.duration_since(e.0) >= WINDOW {
            *e = (now, 0);
        }
        if e.1 >= max {
            return Err((WINDOW - now.duration_since(e.0)).as_secs().max(1));
        }
        e.1 += 1;
        Ok(())
    }
}

/// The one log line of a refused sign-in: the stable reason code and nothing else. Never the token, the email, the
/// subject, a header value or the reason's params (lesson signin-8): a log reader learns why, not who or with what.
fn refusal_log(e: &PortError) -> String {
    format!("sign-in refused: {}", e.reason().code)
}

/// Refusal when the edge sent no client address: without it every client would share one window.
fn address_missing() -> PortError {
    PortError::Unavailable(Reason::new("edge.client_address_missing"))
}

/// The client address from the last line of `name`, last comma-separated value: the one the trusted edge added
/// (earlier values of an appending header come from the client). Split on the raw bytes, so a non-text earlier
/// value cannot hide the edge's one. Only an IP address counts (`None` otherwise: refused as missing); IPv4-mapped
/// IPv6 is the IPv4 address, and IPv6 addresses are keyed by their /64, the block one client usually holds.
fn client_address(h: &HeaderMap, name: &HeaderName) -> Option<String> {
    let last = h.get_all(name).iter().next_back()?.as_bytes();
    let v = last.rsplit(|b| *b == b',').next()?;
    let v = std::str::from_utf8(v).ok()?.trim();
    // Only an IP address is a client address: anything else (empty, or a misconfigured header) is none, never a key
    // of its own that a client could vary freely.
    let Ok(ip) = v.parse::<std::net::IpAddr>() else {
        return None;
    };
    // An IPv4-mapped IPv6 address is that IPv4 address (one client, one window).
    Some(match ip.to_canonical() {
        std::net::IpAddr::V6(a) => {
            let n = u128::from(a) & !((1u128 << 64) - 1);
            format!("{}/64", std::net::Ipv6Addr::from(n))
        }
        a => a.to_string(),
    })
}

/// `AP_CLIENT_ADDRESS_HEADER`'s value as a header name; empty or not a header name is a start-up error.
pub fn address_header_name(v: &str) -> Result<HeaderName, String> {
    let v = v.trim();
    if v.is_empty() {
        return Err(
            "AP_CLIENT_ADDRESS_HEADER is empty: set the edge's client-address header".into(),
        );
    }
    HeaderName::from_str(v)
        .map_err(|_| format!("AP_CLIENT_ADDRESS_HEADER {v:?} is not a valid header name"))
}

/// `AP_CLIENT_ADDRESS_HEADER`: missing, empty or not a header name is a start-up error.
pub fn address_header_from_env() -> Result<HeaderName, String> {
    let v = std::env::var("AP_CLIENT_ADDRESS_HEADER")
        .map_err(|_| "set AP_CLIENT_ADDRESS_HEADER (the edge's client-address header)")?;
    address_header_name(&v)
}

/// The round of the link opened, `{ "round": 2 }`. No body, or none named, is the first: what an app that knows no
/// rounds sends.
fn redeem_round(body: &[u8]) -> Result<i64, PortError> {
    #[derive(Default, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Opened {
        round: Option<i64>,
    }
    let wrong = |_| PortError::Invalid(Reason::new("field.wrong_type").with("field", "round"));
    let opened: Opened = match body {
        [] => Opened::default(),
        b => serde_json::from_slice(b).map_err(wrong)?,
    };
    Ok(opened.round.unwrap_or(1))
}

fn redeem_limited(scope: &str, retry_after: u64) -> PortError {
    PortError::Refused(
        Reason::new("edge.rate_limited")
            .with("class", "write")
            .with("scope", scope)
            .with("retry_after", retry_after),
    )
}

/// The identity provider: token verification and the userinfo endpoint for invitations.
pub struct SignIn {
    pub verifier: OidcVerifier,
    /// The platform operators' verifier, its own audience (ADR 029); `None`: this deployment has no operator door.
    pub(crate) operators: Option<OidcVerifier>,
    userinfo_url: String,
    http: reqwest::Client,
    limits: RedeemLimits,
    /// The header the edge puts the client's address in (`AP_CLIENT_ADDRESS_HEADER`, required by the api role; see
    /// `client_address`). A request without it is refused (`edge.client_address_missing`); there is no peer-address
    /// fallback, which behind the edge would put every client in one window. `None` (tests only) skips the limit.
    address_header: Option<HeaderName>,
    subjects: Windows,
    addresses: Windows,
    /// Where refusals are logged: standard error, or a test's sink (`with_log`).
    log: LogSink,
}

/// Where sign-in writes its log lines (one line per call).
pub type LogSink = std::sync::Arc<dyn Fn(&str) + Send + Sync>;

#[derive(Deserialize)]
struct UserInfo {
    sub: String,
    email: Option<String>,
    /// A boolean, or (some providers) the text "true"/"false"; anything but true is unverified.
    #[serde(default)]
    email_verified: Option<Flag>,
}

/// `email_verified` as providers send it.
#[derive(Deserialize)]
#[serde(untagged)]
enum Flag {
    Bool(bool),
    Text(String),
}

impl UserInfo {
    fn verified(&self) -> bool {
        match &self.email_verified {
            Some(Flag::Bool(b)) => *b,
            Some(Flag::Text(s)) => s.eq_ignore_ascii_case("true"),
            None => false,
        }
    }
}

impl SignIn {
    /// `userinfo_url` must be HTTPS (HTTP to loopback only), like the key set URL.
    pub fn new(
        cfg: OidcConfig,
        userinfo_url: String,
        limits: RedeemLimits,
        address_header: Option<&str>,
    ) -> Result<Self, String> {
        let address_header = address_header.map(address_header_name).transpose()?;
        OidcConfig {
            jwks_url: userinfo_url.clone(),
            ..cfg.clone()
        }
        .checked()
        .map_err(|e| e.replace("AP_OIDC_JWKS_URL", "AP_OIDC_USERINFO_URL"))?;
        let http = reqwest::Client::builder()
            .timeout(cfg.fetch_timeout)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| format!("http client: {e}"))?;
        Ok(Self {
            verifier: OidcVerifier::new(cfg)?,
            operators: None,
            userinfo_url,
            http,
            limits,
            address_header,
            subjects: Windows::default(),
            addresses: Windows::default(),
            log: std::sync::Arc::new(|line: &str| eprintln!("{line}")),
        })
    }

    /// Logs to `sink` instead of standard error (tests read what a refusal logs).
    pub fn with_log(mut self, sink: LogSink) -> Self {
        self.log = sink;
        self
    }

    /// From the declared environment variables and platform config (`setting` reads one key).
    pub fn from_env(
        setting: impl Fn(kernel_api::ConfigKey) -> Result<serde_json::Value, PortError>,
    ) -> Result<Self, String> {
        let userinfo =
            std::env::var("AP_OIDC_USERINFO_URL").map_err(|_| "set AP_OIDC_USERINFO_URL")?;
        let n = |k: kernel_api::ConfigKey| {
            setting(k)
                .ok()
                .and_then(|v| v.as_u64())
                .and_then(|v| u32::try_from(v).ok())
                .ok_or_else(|| format!("config key {} has no platform value", k.0))
        };
        let limits = RedeemLimits {
            per_subject: n(REDEEM_PER_SUBJECT)?,
            per_address: n(REDEEM_PER_ADDRESS)?,
            keys_max: n(REDEEM_KEYS_MAX)? as usize,
        };
        let address_header = address_header_from_env()?;
        let s = Self::new(
            OidcConfig::from_env(setting)?,
            userinfo,
            limits,
            Some(address_header.as_str()),
        )?;
        match crate::platform::audience_from_env() {
            Some(a) => s.with_operators(&a),
            None => Ok(s),
        }
    }

    /// The provider's verified email of the token's subject, if it has one; `authorization` is the header sent to the
    /// provider's userinfo endpoint.
    async fn verified_email(
        &self,
        authorization: &str,
        id: &IdpIdentity,
    ) -> Result<Option<String>, PortError> {
        let unavailable = || PortError::Unavailable(Reason::new("auth.idp_unavailable"));
        let r = self
            .http
            .get(&self.userinfo_url)
            .header("authorization", authorization)
            .send()
            .await
            .map_err(|_| unavailable())?;
        // The provider refusing the token is the token's fault, not an outage.
        if matches!(r.status().as_u16(), 401 | 403) {
            return Err(PortError::Invalid(Reason::new("auth.invalid_token")));
        }
        if !r.status().is_success() {
            return Err(unavailable());
        }
        let body = crate::oidc::read_capped(r, self.verifier.config().max_bytes).await?;
        let info: UserInfo = serde_json::from_slice(&body).map_err(|_| unavailable())?;
        // The answer must be about the token's subject: anything else is not this person's email.
        if info.sub != id.subject {
            return Err(PortError::Invalid(Reason::new("auth.invalid_token")));
        }
        let verified = info.verified();
        Ok(info.email.filter(|_| verified))
    }

    /// Redeems an invitation for the signed-in subject; returns the person it now signs in as. A refusal is logged by
    /// its reason code only (`refusal_log`); the answer is the refusal itself, unchanged.
    pub async fn redeem(
        &self,
        kernel: &Kernel,
        h: &HeaderMap,
        invitation: &str,
        body: &[u8],
    ) -> Result<ActorId, PortError> {
        let r = self.redeem_checked(kernel, h, invitation, body).await;
        if let Err(e) = &r {
            (self.log)(&refusal_log(e));
        }
        r
    }

    /// The invitation behind a link, for someone signed out (kernel `identity::shown`): one attempt of the client's
    /// address, in the redeem's own window. An id or a round that is no such thing answers like any link that does
    /// not work.
    pub async fn shown_invitation(
        &self,
        kernel: &Kernel,
        h: &HeaderMap,
        invitation: &str,
        round: Option<&str>,
    ) -> Result<kernel::InvitationShown, PortError> {
        async {
            self.take_address(h)?;
            let tenant = tenant_of(h)?;
            let link = kernel_api::Uuid::parse_str(invitation)
                .ok()
                .zip(round.unwrap_or("1").parse().ok());
            let (invitation, round) = link
                .ok_or_else(|| PortError::Refused(Reason::new("identity.invitation_unusable")))?;
            Ok(kernel.shown_invitation(tenant, invitation, round).await?)
        }
        .await
        .inspect_err(|e| (self.log)(&refusal_log(e)))
    }

    /// The redeem itself. The invitation id from the path is parsed first (`field.wrong_type`, logged like every other
    /// refusal). Cheap checks next:
    /// the client address's and the subject's attempts, the tenant, the token, then that the invitation exists in that
    /// tenant (answered like an unknown tenant otherwise); only then the provider's userinfo. Its state is judged after
    /// the email, so someone who is not the invitee learns only `identity.invitation_email_mismatch`.
    async fn redeem_checked(
        &self,
        kernel: &Kernel,
        h: &HeaderMap,
        invitation: &str,
        body: &[u8],
    ) -> Result<ActorId, PortError> {
        let invitation = crate::records::bad_id(invitation).map_err(|p| p.0)?.0;
        let round = redeem_round(body)?;
        let (tenant, token, id) = self.admitted(h).await?;
        kernel.invitation_exists(tenant, invitation).await?;
        // The provider gets the token under the scheme's usual spelling, whatever letter case the client sent.
        let email = self.verified_email(&format!("Bearer {token}"), &id).await?;
        Ok(kernel
            .accept_invitation_round(
                (tenant, invitation, round),
                &id.issuer,
                &id.subject,
                email.as_deref(),
            )
            .await?)
    }

    /// Files a self sign-up request for the signed-in subject in the tenant the request names (`X-Tenant`); `body`
    /// holds the requester's own fields (the kernel types them and refuses any other, once admitted). Limited and
    /// logged like a redeem: the same attempt windows, so a stream of requests and redeems shares one budget per
    /// subject and per client address, and every refusal is counted.
    pub async fn sign_up(
        &self,
        kernel: &Kernel,
        h: &HeaderMap,
        body: &serde_json::Value,
    ) -> Result<(kernel_api::RecordId, bool), PortError> {
        async {
            let (tenant, token, id) = self.admitted(h).await?;
            let fields = kernel.signup_fields(body)?;
            let verified = self.verified_email(&format!("Bearer {token}"), &id).await?;
            Ok(kernel
                .request_signup(tenant, &id.issuer, &id.subject, verified.as_deref(), fields)
                .await?)
        }
        .await
        .inspect_err(|e| (self.log)(&refusal_log(e)))
    }

    /// What the sign-up screen reads (k-signup-screen): the agency's terms version and the caller's own open request.
    /// The same checks and attempt windows as a request, and every refusal is logged like one.
    pub async fn signup_status(
        &self,
        kernel: &Kernel,
        h: &HeaderMap,
    ) -> Result<kernel::SignupStatus, PortError> {
        async {
            let (tenant, _, id) = self.admitted(h).await?;
            Ok(kernel
                .signup_status(tenant, &id.issuer, &id.subject)
                .await?)
        }
        .await
        .inspect_err(|e| (self.log)(&refusal_log(e)))
    }

    /// Sends a sign-up code to `address` on `channel` (`email`, `sms`) for the signed-in subject, through the
    /// dispatcher's channel adapters (kernel `identity::codes`). Admitted and logged like a sign-up.
    pub async fn signup_code(
        &self,
        dispatcher: &kernel::Dispatcher,
        h: &HeaderMap,
        channel: &str,
        address: &str,
    ) -> Result<(), PortError> {
        async {
            let (tenant, _, id) = self.admitted(h).await?;
            dispatcher
                .send_signup_code(tenant, (&id.issuer, &id.subject), channel, address)
                .await
        }
        .await
        .inspect_err(|e| (self.log)(&refusal_log(e)))
    }

    /// Checks a sign-up code the signed-in subject got; returns the one-use proof of the address.
    pub async fn signup_code_check(
        &self,
        kernel: &Kernel,
        h: &HeaderMap,
        (channel, address, code): (&str, &str, &str),
    ) -> Result<String, PortError> {
        async {
            let (tenant, _, id) = self.admitted(h).await?;
            Ok(kernel
                .check_signup_code(tenant, (&id.issuer, &id.subject), channel, address, code)
                .await?)
        }
        .await
        .inspect_err(|e| (self.log)(&refusal_log(e)))
    }

    /// The cheap checks of a caller who is nobody in the tenant yet, in order: the client address's attempts, the
    /// tenant, the token, the subject's attempts. Returns the tenant, the verified token and its identity.
    async fn admitted<'h>(
        &self,
        h: &'h HeaderMap,
    ) -> Result<(kernel_api::TenantId, &'h str, IdpIdentity), PortError> {
        self.take_address(h)?;
        let tenant = tenant_of(h)?;
        let (token, id) = self.take_subject(h, &self.verifier).await?;
        Ok((tenant, token, id))
    }

    /// The identity and the verified email of someone who joins the operators by an invitation: an operator token
    /// only, within the same attempt windows as a redeem, and the provider is asked last.
    pub(crate) async fn joining_operator(
        &self,
        h: &HeaderMap,
    ) -> Result<(IdpIdentity, Option<String>), PortError> {
        let door = self
            .operators
            .as_ref()
            .ok_or_else(|| PortError::Refused(Reason::new("route.not_found")))?;
        self.take_address(h)?;
        let (token, id) = self.take_subject(h, door).await?;
        let bearer = format!("Bearer {token}");
        let email = self.verified_email(&bearer, &id).await?;
        Ok((id, email))
    }

    /// One attempt of the client's address.
    fn take_address(&self, h: &HeaderMap) -> Result<(), PortError> {
        if let Some(name) = &self.address_header {
            let Some(address) = client_address(h, name) else {
                // The edge always sets it: a request without it did not come the way the deployment says (logged by
                // `redeem` as `edge.client_address_missing`, without the header's value).
                return Err(address_missing());
            };
            let now = std::time::Instant::now();
            self.addresses
                .take(address, self.limits.per_address, self.limits.keys_max, now)
                .map_err(|wait| redeem_limited("address", wait))?;
        }
        Ok(())
    }

    /// The token `door` accepts and its identity, after one attempt of that subject.
    async fn take_subject<'h>(
        &self,
        h: &'h HeaderMap,
        door: &OidcVerifier,
    ) -> Result<(&'h str, IdpIdentity), PortError> {
        // Parsed once: the token verified here is the one the provider's userinfo gets.
        let token = crate::oidc::bearer(header(h, "authorization"))
            .ok_or_else(crate::oidc::missing_token)?;
        let id = door.verify_token(token).await?;
        self.subjects
            .take(
                format!("{}\u{0}{}", id.issuer, id.subject),
                self.limits.per_subject,
                self.limits.keys_max,
                std::time::Instant::now(),
            )
            .map_err(|wait| redeem_limited("subject", wait))?;
        Ok((token, id))
    }
}

#[cfg(feature = "testkit")]
pub use dev::{DevAuth, OPERATOR_ISSUER};

/// Dev JWT auth. HS256 with a key generated at start-up (or by the test); the token's `tenant` claim is the
/// tenant, `sub` the actor.
#[cfg(feature = "testkit")]
mod dev {
    use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation};
    use kernel_api::{ActorId, PortError, Reason, RequestCtx, TenantId, Uuid};
    use rand::RngCore;
    use serde::{Deserialize, Serialize};

    use crate::oidc::IdpIdentity;

    const ISSUER: &str = "agency-platform-dev";
    /// The issuer of dev operator tokens. It tells the two kinds apart, as the audience does in production: each side
    /// refuses the other's.
    pub const OPERATOR_ISSUER: &str = "agency-platform-dev-operators";

    #[derive(Debug, Serialize, Deserialize)]
    pub struct Claims {
        pub sub: Uuid,
        pub tenant: Uuid,
        pub iss: String,
        pub exp: i64,
    }

    #[derive(Debug, Serialize, Deserialize)]
    struct OperatorClaims {
        sub: String,
        iss: String,
        exp: i64,
    }

    pub struct DevAuth {
        enc: EncodingKey,
        dec: DecodingKey,
        operators: bool,
    }

    impl DevAuth {
        /// A fresh random key: tokens from earlier runs are worthless.
        pub fn generate() -> Self {
            let mut key = [0u8; 32];
            rand::thread_rng().fill_bytes(&mut key);
            Self {
                enc: EncodingKey::from_secret(&key),
                dec: DecodingKey::from_secret(&key),
                operators: false,
            }
        }

        /// Opens the operator door for dev operator tokens. Without it there is none, as in a deployment that names no
        /// operator audience.
        pub fn with_operators(mut self) -> Self {
            self.operators = true;
            self
        }

        pub(super) fn has_operators(&self) -> bool {
            self.operators
        }

        fn expiry(ttl_seconds: i64) -> i64 {
            chrono::Utc::now().timestamp() + ttl_seconds
        }

        fn sign(&self, claims: &impl Serialize) -> Result<String, PortError> {
            jsonwebtoken::encode(&Header::new(Algorithm::HS256), claims, &self.enc)
                .map_err(|e| PortError::Internal(e.to_string()))
        }

        /// The claims of a dev token of `issuer`, not expired.
        fn claims<T: serde::de::DeserializeOwned>(
            &self,
            header: Option<&str>,
            issuer: &str,
        ) -> Result<T, PortError> {
            let token = crate::oidc::bearer(header).ok_or_else(crate::oidc::missing_token)?;
            let mut v = Validation::new(Algorithm::HS256);
            v.set_issuer(&[issuer]);
            v.set_required_spec_claims(&["exp", "iss", "sub"]);
            jsonwebtoken::decode::<T>(token, &self.dec, &v)
                .map(|t| t.claims)
                .map_err(|_| PortError::Invalid(Reason::new("auth.invalid_token")))
        }

        pub(super) fn issue_operator(
            &self,
            subject: &str,
            ttl_seconds: i64,
        ) -> Result<String, PortError> {
            self.sign(&OperatorClaims {
                sub: subject.into(),
                iss: OPERATOR_ISSUER.into(),
                exp: Self::expiry(ttl_seconds),
            })
        }

        pub(super) fn verify_operator(
            &self,
            header: Option<&str>,
        ) -> Result<IdpIdentity, PortError> {
            let c: OperatorClaims = self.claims(header, OPERATOR_ISSUER)?;
            Ok(IdpIdentity {
                issuer: c.iss,
                subject: c.sub,
                org: None,
                expires_at: c.exp,
            })
        }

        pub fn issue(
            &self,
            tenant: TenantId,
            actor: ActorId,
            ttl_seconds: i64,
        ) -> Result<String, PortError> {
            self.sign(&Claims {
                sub: actor.0,
                tenant: tenant.0,
                iss: ISSUER.into(),
                exp: Self::expiry(ttl_seconds),
            })
        }

        /// Verifies `Authorization: Bearer <jwt>` and builds the request context.
        pub fn verify(
            &self,
            header: Option<&str>,
            acting_for: Option<&str>,
        ) -> Result<RequestCtx, PortError> {
            let c: Claims = self.claims(header, ISSUER)?;
            super::acting(TenantId(c.tenant), ActorId(c.sub), acting_for)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_principal_is_never_a_signed_in_user() {
        let t = TenantId(Uuid::new_v4());
        assert!(
            acting(t, SYSTEM_ACTOR, None).is_err(),
            "the system principal refused as a user"
        );
        assert!(acting(t, ActorId(Uuid::new_v4()), None).is_ok());
    }

    #[test]
    fn the_limiter_keeps_a_bounded_number_of_keys() {
        let w = Windows::default();
        let now = std::time::Instant::now();
        for i in 0..150 {
            w.take(format!("192.0.2.{i}"), 5, 100, now).unwrap();
        }
        assert!(
            w.0.lock().unwrap().len() <= 100,
            "the limiter map stays within its bound"
        );
    }

    #[test]
    fn the_address_header_must_name_a_header() {
        assert!(address_header_name("").is_err(), "an empty name is refused");
        assert!(
            address_header_name("  ").is_err(),
            "a blank name is refused"
        );
        assert!(
            address_header_name("cf connecting ip").is_err(),
            "a name with spaces is not a header name"
        );
        assert_eq!(
            address_header_name("CF-Connecting-IP").unwrap(),
            HeaderName::from_static("cf-connecting-ip")
        );
    }

    #[test]
    fn the_client_address_is_the_last_value_of_the_last_line() {
        let name = HeaderName::from_static("x-forwarded-for");
        let mut h = HeaderMap::new();
        assert_eq!(client_address(&h, &name), None, "no header, no address");
        h.append(&name, "".parse().unwrap());
        assert_eq!(
            client_address(&h, &name),
            None,
            "an empty value is no address"
        );
        h.append(&name, "198.51.100.1, 198.51.100.2".parse().unwrap());
        h.append(&name, "198.51.100.3,  192.0.2.9 ".parse().unwrap());
        assert_eq!(client_address(&h, &name).as_deref(), Some("192.0.2.9"));
        h.append(&name, "192.0.2.10, ".parse().unwrap());
        assert_eq!(
            client_address(&h, &name),
            None,
            "an empty last value is no address, not an earlier one"
        );
        let mut h = HeaderMap::new();
        h.append(
            &name,
            axum::http::HeaderValue::from_bytes(b"\xff\xfe, 192.0.2.7").unwrap(),
        );
        assert_eq!(
            client_address(&h, &name).as_deref(),
            Some("192.0.2.7"),
            "a non-text earlier value does not hide the edge's one"
        );
    }

    #[test]
    fn only_an_ip_address_is_a_client_address_and_mapped_ipv4_is_ipv4() {
        let name = HeaderName::from_static("cf-connecting-ip");
        let key = |v: &str| {
            let mut h = HeaderMap::new();
            h.insert(&name, v.parse().unwrap());
            client_address(&h, &name)
        };
        assert_eq!(
            key("::ffff:192.0.2.7").as_deref(),
            Some("192.0.2.7"),
            "an IPv4-mapped address is its IPv4 address"
        );
        for v in ["unknown", "192.0.2.7:443", "client-1", "999.0.0.1"] {
            assert_eq!(key(v), None, "{v:?} is not a client address");
        }
    }

    #[test]
    fn ipv6_clients_are_keyed_by_their_64_block() {
        let name = HeaderName::from_static("cf-connecting-ip");
        let key = |v: &str| {
            let mut h = HeaderMap::new();
            h.insert(&name, v.parse().unwrap());
            client_address(&h, &name).unwrap()
        };
        assert_eq!(
            key("2001:db8:1:2:aaaa::1"),
            key("2001:db8:1:2:bbbb::9"),
            "two addresses of one /64 share a sign-in key"
        );
        assert_ne!(key("2001:db8:1:2::1"), key("2001:db8:1:3::1"));
        assert_eq!(key("2001:db8:1:2::1"), "2001:db8:1:2::/64");
    }

    /// The client-address header, case by case (lesson signin-8): `None` is refused as `edge.client_address_missing`.
    #[test]
    fn client_address_header_table() {
        let name = HeaderName::from_static("cf-connecting-ip");
        /// What the case is, the header's lines, the key it gives.
        type Case<'a> = (&'a str, &'a [&'a [u8]], Option<&'a str>);
        let cases: &[Case] = &[
            ("missing", &[], None),
            ("empty", &[b""], None),
            ("blank", &[b"   "], None),
            ("ipv4", &[b"192.0.2.7"], Some("192.0.2.7")),
            ("ipv4 padded", &[b"  192.0.2.7  "], Some("192.0.2.7")),
            (
                "several values: the last",
                &[b"198.51.100.1, 192.0.2.7"],
                Some("192.0.2.7"),
            ),
            (
                "several lines: the last",
                &[b"198.51.100.1", b"192.0.2.7"],
                Some("192.0.2.7"),
            ),
            ("several lines, last empty", &[b"192.0.2.7", b""], None),
            ("several values, last empty", &[b"192.0.2.7,"], None),
            (
                "several values, last garbage",
                &[b"192.0.2.7, unknown"],
                None,
            ),
            ("ipv6", &[b"2001:db8:1:2::1"], Some("2001:db8:1:2::/64")),
            ("ipv6 loopback", &[b"::1"], Some("::/64")),
            (
                "ipv6 upper case",
                &[b"2001:DB8:1:2::1"],
                Some("2001:db8:1:2::/64"),
            ),
            (
                "ipv6 expanded",
                &[b"2001:0db8:0001:0002:0000:0000:0000:0001"],
                Some("2001:db8:1:2::/64"),
            ),
            ("ipv4 leading zeros", &[b"192.000.002.007"], None),
            ("ipv4 octal-looking", &[b"010.0.0.1"], None),
            (
                "ipv4-mapped upper case",
                &[b"::FFFF:192.0.2.7"],
                Some("192.0.2.7"),
            ),
            (
                "ipv4-mapped ipv6",
                &[b"::ffff:192.0.2.7"],
                Some("192.0.2.7"),
            ),
            ("ipv6 in brackets", &[b"[2001:db8::1]"], None),
            ("ipv6 with zone", &[b"fe80::1%eth0"], None),
            ("ipv4 with port", &[b"192.0.2.7:443"], None),
            ("ipv4 out of range", &[b"256.0.0.1"], None),
            ("ipv4 short", &[b"192.0.2"], None),
            ("a hostname", &[b"client.example.test"], None),
            ("garbage", &[b"unknown"], None),
            ("non-text value", &[b"\xff\xfe"], None),
            (
                "non-text earlier value",
                &[b"\xff\xfe, 192.0.2.7"],
                Some("192.0.2.7"),
            ),
            ("a cidr", &[b"192.0.2.0/24"], None),
        ];
        for (what, lines, want) in cases {
            let mut h = HeaderMap::new();
            for l in *lines {
                h.append(&name, axum::http::HeaderValue::from_bytes(l).unwrap());
            }
            assert_eq!(client_address(&h, &name).as_deref(), *want, "{what}");
        }
    }

    /// `X-Tenant`, case by case: anything but a uuid is `auth.tenant_missing`.
    #[test]
    fn tenant_header_table() {
        let id = Uuid::new_v4();
        let cases: &[(&str, Option<String>, Option<Uuid>)] = &[
            ("missing", None, None),
            ("empty", Some(String::new()), None),
            ("garbage", Some("tenant-1".into()), None),
            ("two uuids", Some(format!("{id}, {id}")), None),
            ("a uuid", Some(id.to_string()), Some(id)),
            ("padded", Some(format!(" {id} ")), Some(id)),
            ("upper case", Some(id.to_string().to_uppercase()), Some(id)),
        ];
        for (what, value, want) in cases {
            let mut h = HeaderMap::new();
            if let Some(v) = value {
                h.insert("x-tenant", v.parse().unwrap());
            }
            match (tenant_of(&h), want) {
                (Ok(t), Some(w)) => assert_eq!(t.0, *w, "{what}"),
                (Err(e), None) => assert_eq!(e.reason().code, "auth.tenant_missing", "{what}"),
                (got, _) => panic!("{what}: {got:?}"),
            }
        }
        let mut h = HeaderMap::new();
        h.insert(
            "x-tenant",
            axum::http::HeaderValue::from_bytes(b"\xff").unwrap(),
        );
        assert!(tenant_of(&h).is_err(), "a non-text tenant is no tenant");
    }

    /// `X-Acting-For`, case by case: a uuid names the subject, anything else is `auth.bad_subject`.
    #[test]
    fn acting_for_header_table() {
        let (t, actor, other) = (
            TenantId(Uuid::new_v4()),
            ActorId(Uuid::new_v4()),
            Uuid::new_v4(),
        );
        assert_eq!(
            acting(t, actor, None).unwrap().subject,
            actor,
            "absent: themself"
        );
        assert_eq!(
            acting(t, actor, Some(&other.to_string())).unwrap().subject,
            ActorId(other)
        );
        for bad in ["", " ", "someone", "1234"] {
            assert_eq!(
                acting(t, actor, Some(bad))
                    .map(|c| c.subject)
                    .map_err(|e| e.reason().code),
                Err("auth.bad_subject".to_string()),
                "{bad:?} is not a subject"
            );
        }
    }

    /// A refusal's log line is its reason code and nothing else, whatever the refusal carries (lesson signin-8).
    #[test]
    fn a_refusal_logs_its_code_only() {
        let secret = "eyJhbGciOiJSUzI1NiJ9.secret-token tutor@example.test 192.0.2.7";
        let cases = [
            (
                PortError::Invalid(Reason::new("auth.invalid_token").with("token", secret)),
                "auth.invalid_token",
            ),
            (redeem_limited("address", 42), "edge.rate_limited"),
            (address_missing(), "edge.client_address_missing"),
            (
                PortError::Refused(
                    Reason::new("identity.invitation_email_mismatch").with("email", secret),
                ),
                "identity.invitation_email_mismatch",
            ),
            (PortError::Internal(secret.into()), kernel_api::INTERNAL),
        ];
        for (e, code) in cases {
            assert_eq!(refusal_log(&e), format!("sign-in refused: {code}"), "{e:?}");
        }
    }

    /// Dev tokens take the scheme in any letter case too (one parser, `oidc::bearer`; lesson signin-10).
    #[cfg(feature = "testkit")]
    #[test]
    fn dev_tokens_take_the_scheme_in_any_letter_case() {
        let (t, a) = (TenantId(Uuid::new_v4()), ActorId(Uuid::new_v4()));
        let auth = Auth::from(DevAuth::generate());
        let tok = auth.issue(t, a, 60).unwrap();
        for scheme in ["Bearer", "bearer", "BEARER"] {
            let c = auth.verify_dev(Some(&format!("{scheme} {tok}")), None);
            assert_eq!(
                c.map(|c| (c.tenant, c.actor)).map_err(|e| e.reason().code),
                Ok((t, a)),
                "dev token with scheme {scheme}"
            );
        }
        assert_eq!(
            auth.verify_dev(Some(&format!("Basic {tok}")), None)
                .map_err(|e| e.reason().code)
                .err(),
            Some("auth.missing_token".to_string())
        );
    }
}
