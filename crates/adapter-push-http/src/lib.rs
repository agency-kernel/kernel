//! Firebase Cloud Messaging HTTP v1 (ADR 045 decision 3), one [`Service`] of the push gate. The tenant's service
//! account signs a short assertion (RS256), `oauth2.googleapis.com` exchanges it for an access token, and
//! `fcm.googleapis.com` sends the push. Nothing else is called: the `token_uri` of the key is never followed. Nothing
//! here logs a token, a key or a text, and no answer of Google's is passed on in its own words.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use adapter_channels::push::{Failure, Line, Push, Reply, Service};
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use kernel_api::connections::{
    Connection, ConnectionTester, Outcome, ProviderDecl, SettingDecl, SettingType, SettingValue,
    Tested, Trial,
};
use kernel_api::secrets::{OpenedSecrets, SecretValue};
use kernel_api::{ConfigKey, Reason};
use reqwest::header::HeaderValue;
use reqwest::{StatusCode, Url};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const ID: &str = "firebase";
/// The service account key, as the Firebase console gives it (JSON).
pub const KEY: ConfigKey = ConfigKey("push.firebase.service_account");
/// The Firebase project the pushes are sent from. It routes the key: a new project means a new test.
pub const PROJECT: &str = "project_id";
const OAUTH: &str = "oauth2.googleapis.com";
const FCM: &str = "fcm.googleapis.com";
const SCOPE: &str = "https://www.googleapis.com/auth/firebase.messaging";
const AUDIENCE: &str = "https://oauth2.googleapis.com/token";
const GRANT: &str = "urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer";
/// How long an assertion is good for; Google allows one hour at most.
const ASSERTION: Duration = Duration::from_secs(3600);
/// An access token is used until this long before it ends.
const MARGIN: Duration = Duration::from_secs(300);
/// A push, or the token for it, is answered within this or not at all; an admin's test waits for it too.
const TIMEOUT: Duration = Duration::from_secs(10);
/// The device a test sends to: no phone holds it, so a test reaches nobody (`validate_only` as well).
const NO_DEVICE: &str = "connection-test";
/// The reference of a push whose answer was lost.
pub const UNCONFIRMED: &str = "firebase:unconfirmed";

const SETTINGS: &[SettingDecl] = &[SettingDecl {
    name: PROJECT,
    ty: SettingType::Text,
    required: true,
    routes_credential: true,
    retest: true,
}];

pub const DECLARATION: ProviderDecl = ProviderDecl {
    kind: adapter_channels::push::KIND,
    id: ID,
    settings: SETTINGS,
    secrets: &[KEY.0],
    hosts: &[OAUTH, FCM],
    templates: None,
};

/// What is read of the key. No `Debug`: it holds the private key.
#[derive(Deserialize)]
struct Account {
    /// The SHA-256 of the whole key file: what its access token is kept under. The email and key id are no secret, so
    /// a file that only repeats them never reaches another agency's token.
    #[serde(skip)]
    id: [u8; 32],
    client_email: String,
    private_key: String,
    #[serde(default)]
    private_key_id: String,
}

#[derive(Serialize)]
struct Claims<'a> {
    iss: &'a str,
    scope: &'a str,
    aud: &'a str,
    iat: u64,
    exp: u64,
}

#[derive(Deserialize)]
struct Granted {
    access_token: String,
    expires_in: u64,
}

struct Cached {
    token: String,
    until: Instant,
}

/// Clones share the access tokens. No `Debug`: it holds them.
#[derive(Clone)]
pub struct Firebase {
    oauth: Url,
    fcm: Url,
    http: reqwest::Client,
    /// Access tokens by key file, so one push is one call while the token lasts.
    tokens: Arc<Mutex<BTreeMap<[u8; 32], Cached>>>,
}

impl Firebase {
    pub fn new() -> Result<Self, String> {
        Self::at(&format!("https://{OAUTH}"), &format!("https://{FCM}"))
    }

    /// A stand-in for both hosts on this machine, for tests.
    pub fn on_loopback(port: u16) -> Result<Self, String> {
        let base = format!("http://127.0.0.1:{port}");
        Self::at(&base, &base)
    }

    fn at(oauth: &str, fcm: &str) -> Result<Self, String> {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(TIMEOUT)
            .build()
            .map_err(|e| format!("push: HTTP client: {e}"))?;
        let url = |u: &str| Url::parse(u).map_err(|e| format!("push: address: {e}"));
        Ok(Self {
            oauth: url(oauth)?,
            fcm: url(fcm)?,
            http,
            tokens: Arc::default(),
        })
    }

    /// How many access tokens are kept, ended ones included: for the tests.
    pub fn cached_tokens(&self) -> usize {
        self.cache(|c| c.len())
    }

    fn cache<T>(&self, f: impl FnOnce(&mut BTreeMap<[u8; 32], Cached>) -> T) -> T {
        f(&mut self.tokens.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// An access token for the account: the cached one while it lasts, else a new one. Nothing is sent before it, so a
    /// failure here never hides a push that left.
    async fn access(&self, account: &Account) -> Result<String, Failure> {
        let id = account.id;
        let now = Instant::now();
        let cached = self.cache(|c| {
            c.get(&id)
                .filter(|t| t.until > now)
                .map(|t| t.token.clone())
        });
        if let Some(token) = cached {
            return Ok(token);
        }
        let assertion = assertion(account)?;
        let mut url = self.oauth.clone();
        url.set_path("/token");
        let answer = self
            .http
            .post(url)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(format!("grant_type={GRANT}&assertion={assertion}"))
            .send()
            .await;
        let answer = answer.map_err(|_| Failure::NotReached)?;
        let status = answer.status();
        if !status.is_success() {
            return Err(match status.as_u16() {
                400..=403 => Failure::KeyRefused,
                _ => Failure::NotReached,
            });
        }
        let body = answer.bytes().await.map_err(|_| Failure::NotReached)?;
        let granted: Granted = serde_json::from_slice(&body).map_err(|_| Failure::NotReached)?;
        // Never longer than an assertion: an absurd `expires_in` cannot overflow the clock.
        let lasts = Duration::from_secs(granted.expires_in.min(ASSERTION.as_secs()));
        let lasts = lasts.saturating_sub(MARGIN);
        let token = granted.access_token;
        let until = now + lasts;
        self.cache(|c| {
            // A key replaced or removed would leave its token here until the process stops: an ended one goes now.
            c.retain(|_, t| t.until > now);
            c.insert(
                id,
                Cached {
                    token: token.clone(),
                    until,
                },
            )
        });
        Ok(token)
    }

    /// One `messages:send`; the answer is the message's name.
    async fn post(&self, line: &Line<'_>, message: Value) -> Result<String, Said> {
        let account = account(line.key)?;
        let project = project(line)?;
        let token = self.access(&account).await?;
        let mut bearer =
            HeaderValue::try_from(format!("Bearer {token}")).map_err(|_| Failure::KeyRefused)?;
        bearer.set_sensitive(true);
        let mut url = self.fcm.clone();
        url.set_path(&format!("/v1/projects/{project}/messages:send"));
        let answer = self
            .http
            .post(url)
            .header("authorization", bearer)
            .header("content-type", "application/json")
            .body(message.to_string())
            .send()
            .await;
        let answer = answer.map_err(|e| {
            // Not connected: nothing left. Any later error: it may have.
            if e.is_connect() {
                Failure::NotReached
            } else {
                Failure::NoAnswer
            }
        })?;
        let status = answer.status();
        let body = answer.bytes().await.map_err(|_| Failure::NoAnswer)?;
        if status.is_success() {
            #[derive(Deserialize)]
            struct Sent {
                name: String,
            }
            let sent: Sent = serde_json::from_slice(&body).map_err(|_| Failure::NoAnswer)?;
            return Ok(sent.name);
        }
        let said = refusal(status, &body);
        if said == Said::Failed(Failure::KeyRefused) {
            // The token was revoked or ended early: the next try asks for a new one.
            self.cache(|c| c.remove(&account.id));
        }
        Err(said)
    }
}

fn account(key: Option<&SecretValue>) -> Result<Account, Failure> {
    let key = key.ok_or(Failure::KeyRefused)?.expose();
    let mut account: Account = serde_json::from_str(key).map_err(|_| Failure::KeyRefused)?;
    let digest = ring::digest::digest(&ring::digest::SHA256, key.as_bytes());
    account.id.copy_from_slice(digest.as_ref());
    Ok(account)
}

/// The project id, as Google writes them: lower-case letters, digits and hyphens. Anything else would change the path.
fn project<'a>(line: &'a Line<'_>) -> Result<&'a str, Failure> {
    match line.settings.get(PROJECT) {
        Some(SettingValue::Text(p))
            if !p.is_empty()
                && p.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') =>
        {
            Ok(p)
        }
        _ => Err(Failure::KeyRefused),
    }
}

fn assertion(account: &Account) -> Result<String, Failure> {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    let iat = since.map_err(|_| Failure::NotReached)?.as_secs();
    let claims = Claims {
        iss: &account.client_email,
        scope: SCOPE,
        aud: AUDIENCE,
        iat,
        exp: iat + ASSERTION.as_secs(),
    };
    let mut header = Header::new(Algorithm::RS256);
    header.kid = (!account.private_key_id.is_empty()).then(|| account.private_key_id.clone());
    let key = EncodingKey::from_rsa_pem(account.private_key.as_bytes());
    let key = key.map_err(|_| Failure::KeyRefused)?;
    encode(&header, &claims, &key).map_err(|_| Failure::KeyRefused)
}

/// What FCM said, for a push and for a test.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Said {
    Failed(Failure),
    /// The project is not found, or the token is another project's: the agency connected a project other than its
    /// app's. Nothing is deleted (ADR 045 decision 4 deletes only a token no longer registered), and the test fails.
    WrongProject,
}

impl From<Failure> for Said {
    fn from(f: Failure) -> Self {
        Said::Failed(f)
    }
}

/// What an error of FCM means. Its `errorCode` first, then the status.
fn refusal(status: StatusCode, body: &[u8]) -> Said {
    let said: Value = serde_json::from_slice(body).unwrap_or_default();
    let details = said["error"]["details"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let code = |c: &str| details.iter().any(|d| d["errorCode"] == c);
    // The app was removed: that device is gone.
    if code("UNREGISTERED") {
        return Failure::DeviceGone.into();
    }
    if code("SENDER_ID_MISMATCH") || status == StatusCode::NOT_FOUND {
        return Said::WrongProject;
    }
    Said::Failed(match status.as_u16() {
        401 | 403 => Failure::KeyRefused,
        429 | 500..=599 => Failure::Busy,
        400..=499 => Failure::Refused,
        _ => Failure::NoAnswer,
    })
}

impl Service for Firebase {
    fn declaration(&self) -> ProviderDecl {
        DECLARATION
    }

    /// FCM keeps no key. The gate never sends again after a lost answer (it asks [`Service::find`] first). A 5xx is
    /// tried again, as Google asks: had Google taken that push all the same, it shows twice.
    fn send<'a>(&'a self, line: Line<'a>, push: &'a Push<'a>) -> Reply<'a, String> {
        let message = json!({ "message": {
            "token": push.token,
            "notification": { "title": push.title, "body": push.text },
            "data": { "delivery": push.delivery },
        }});
        Box::pin(async move {
            self.post(&line, message).await.map_err(|said| match said {
                Said::Failed(f) => f,
                Said::WrongProject => Failure::Refused,
            })
        })
    }

    /// FCM cannot be asked what it sent. A push whose answer was lost counts as sent: it is not sent again for that.
    fn find<'a>(&'a self, _: Line<'a>, _: &'a str) -> Reply<'a, Option<String>> {
        Box::pin(async { Ok(Some(UNCONFIRMED.to_string())) })
    }
}

/// The test of a connection (ADR 037 decision 3): a token, then a push FCM only checks (`validate_only`) to a device
/// no phone holds. Refused for that device means the account works; another project's, or none, means it does not.
impl ConnectionTester for Firebase {
    fn provider(&self) -> &'static str {
        ID
    }

    fn test<'a>(
        &'a self,
        connection: &'a Connection,
        secrets: &'a OpenedSecrets,
        _: Option<&'a Trial>,
    ) -> Tested<'a> {
        Box::pin(async move {
            let line = Line {
                settings: &connection.settings,
                key: secrets.get(KEY.0),
            };
            let message = json!({
                "validate_only": true,
                "message": { "token": NO_DEVICE, "notification": { "title": "", "body": "" } },
            });
            let failed = |code| Outcome::Failed(Reason::new(code));
            match self.post(&line, message).await {
                Ok(_) | Err(Said::Failed(Failure::DeviceGone | Failure::Refused)) => {
                    Outcome::Succeeded
                }
                Err(Said::WrongProject | Said::Failed(Failure::KeyRefused)) => {
                    failed("connection.key_refused")
                }
                Err(Said::Failed(Failure::Busy | Failure::NotReached | Failure::NoAnswer)) => {
                    failed("connection.no_answer")
                }
            }
        })
    }
}
