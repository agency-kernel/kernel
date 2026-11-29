//! Sign-in tokens (ADR 006, `server::oidc`) against a local key set: RSA keys made per run, served by a local HTTP
//! server that counts fetches and can withdraw keys or fail. No identity provider and nothing paid.
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use rsa::pkcs1::EncodeRsaPrivateKey;
use rsa::traits::PublicKeyParts;
use rsa::{RsaPrivateKey, RsaPublicKey};
use serde_json::{Value, json};
use server::oidc::{IdpIdentity, OidcConfig, OidcVerifier};

const ISSUER: &str = "https://id.example.test";
const AUDIENCE: &str = "platform-project";

struct Key {
    kid: &'static str,
    private: RsaPrivateKey,
}

impl Key {
    fn new(kid: &'static str) -> Self {
        let private = RsaPrivateKey::new(&mut rand::thread_rng(), 2048).expect("rsa key");
        Self { kid, private }
    }
    fn encoding(&self) -> EncodingKey {
        EncodingKey::from_rsa_der(self.private.to_pkcs1_der().expect("der").as_bytes())
    }
    fn jwk(&self) -> Value {
        let p = RsaPublicKey::from(&self.private);
        json!({
            "kty": "RSA", "use": "sig", "alg": "RS256", "kid": self.kid,
            "n": URL_SAFE_NO_PAD.encode(p.n().to_bytes_be()),
            "e": URL_SAFE_NO_PAD.encode(p.e().to_bytes_be()),
        })
    }
}

/// Key generation is slow in a debug build: three keys for the whole file.
static TRUSTED: LazyLock<Key> = LazyLock::new(|| Key::new("k1"));
static ROTATED: LazyLock<Key> = LazyLock::new(|| Key::new("k2"));
static ATTACKER: LazyLock<Key> = LazyLock::new(|| Key::new("k1"));

/// What the local key set serves.
#[derive(Default)]
struct Jwks {
    keys: Mutex<Vec<Value>>,
    fetches: AtomicUsize,
    /// 0: serve the set; otherwise answer with this status.
    fail: Mutex<u16>,
    /// Serve this body instead of the set.
    body: Mutex<Option<String>>,
}

async fn serve(State(j): State<Arc<Jwks>>) -> impl IntoResponse {
    j.fetches.fetch_add(1, Ordering::SeqCst);
    let fail = *j.fail.lock().unwrap();
    if fail != 0 {
        return (StatusCode::from_u16(fail).unwrap(), String::new());
    }
    if let Some(b) = j.body.lock().unwrap().clone() {
        return (StatusCode::OK, b);
    }
    let keys = j.keys.lock().unwrap().clone();
    (StatusCode::OK, json!({ "keys": keys }).to_string())
}

struct Idp {
    jwks: Arc<Jwks>,
    url: String,
}

async fn idp(keys: &[&Key]) -> Idp {
    let jwks = Arc::new(Jwks::default());
    *jwks.keys.lock().unwrap() = keys.iter().map(|k| k.jwk()).collect();
    let app = Router::new()
        .route("/oauth/v2/keys", get(serve))
        .with_state(jwks.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/oauth/v2/keys", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    Idp { jwks, url }
}

impl Idp {
    fn config(&self) -> OidcConfig {
        OidcConfig {
            issuer: ISSUER.into(),
            audience: AUDIENCE.into(),
            jwks_url: self.url.clone(),
            cache: Duration::from_secs(600),
            refetch: Duration::from_secs(30),
            leeway_seconds: 30,
            max_bytes: 65536,
            fetch_timeout: Duration::from_secs(5),
        }
    }
    fn verifier(&self) -> OidcVerifier {
        OidcVerifier::new(self.config()).unwrap()
    }
    fn fetches(&self) -> usize {
        self.jwks.fetches.load(Ordering::SeqCst)
    }
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// An access token's claims as the provider issues them.
fn claims() -> Value {
    json!({
        "iss": ISSUER, "aud": [AUDIENCE, "client-1"], "sub": "user-1", "client_id": "client-1",
        "jti": "t-1", "iat": now(), "exp": now() + 300,
        "urn:zitadel:iam:user:resourceowner:id": "org-1",
    })
}

fn with(mut c: Value, k: &str, v: Value) -> Value {
    c[k] = v;
    c
}

fn sign(key: &Key, c: &Value) -> String {
    let mut h = Header::new(Algorithm::RS256);
    h.kid = Some(key.kid.into());
    jsonwebtoken::encode(&h, c, &key.encoding()).unwrap()
}

fn bearer(t: &str) -> String {
    format!("Bearer {t}")
}

async fn code(v: &OidcVerifier, token: &str) -> String {
    match v.verify(Some(&bearer(token))).await {
        Ok(i) => format!("accepted {}", i.subject),
        Err(e) => e.reason().code,
    }
}

#[tokio::test]
async fn a_valid_access_token_gives_the_providers_subject() {
    let p = idp(&[&TRUSTED]).await;
    let v = p.verifier();
    // One clock read for the whole test: `iat` and `exp` from the same instant, and the expected expiry is the
    // token's own (each `now()` can straddle a second; two reads made the expiry differ by one in CI).
    let t = now();
    let c = with(with(claims(), "iat", json!(t)), "exp", json!(t + 300));
    let id = v.verify(Some(&bearer(&sign(&TRUSTED, &c)))).await.unwrap();
    assert_eq!(
        id,
        IdpIdentity {
            issuer: ISSUER.into(),
            subject: "user-1".into(),
            org: Some("org-1".into()),
            expires_at: c["exp"].as_i64().unwrap(),
        }
    );
}

#[tokio::test]
async fn a_forged_token_is_refused() {
    // Same key id, another key: the signature does not verify against the published key.
    let p = idp(&[&TRUSTED]).await;
    assert_eq!(
        code(&p.verifier(), &sign(&ATTACKER, &claims())).await,
        "auth.invalid_token",
        "forged signature refused"
    );
}

#[tokio::test]
async fn a_token_from_another_issuer_is_refused() {
    let p = idp(&[&TRUSTED]).await;
    let t = sign(
        &TRUSTED,
        &with(claims(), "iss", json!("https://other.example.test")),
    );
    assert_eq!(
        code(&p.verifier(), &t).await,
        "auth.invalid_token",
        "wrong issuer refused"
    );
}

#[tokio::test]
async fn a_token_for_another_audience_is_refused() {
    let p = idp(&[&TRUSTED]).await;
    let t = sign(&TRUSTED, &with(claims(), "aud", json!(["another-project"])));
    assert_eq!(
        code(&p.verifier(), &t).await,
        "auth.invalid_token",
        "wrong audience refused"
    );
}

#[tokio::test]
async fn an_expired_token_is_refused_beyond_the_leeway() {
    let p = idp(&[&TRUSTED]).await;
    let v = p.verifier();
    // Within the 30 s leeway: accepted; beyond it: refused.
    let late = sign(&TRUSTED, &with(claims(), "exp", json!(now() - 10)));
    assert_eq!(code(&v, &late).await, "accepted user-1");
    let expired = sign(&TRUSTED, &with(claims(), "exp", json!(now() - 120)));
    assert_eq!(
        code(&v, &expired).await,
        "auth.invalid_token",
        "expired token refused"
    );
    let early = sign(&TRUSTED, &with(claims(), "nbf", json!(now() + 600)));
    assert_eq!(
        code(&v, &early).await,
        "auth.invalid_token",
        "token before nbf refused"
    );
}

#[tokio::test]
async fn other_algorithms_and_shapes_are_refused() {
    let p = idp(&[&TRUSTED]).await;
    let v = p.verifier();
    // HMAC keyed with the public key (algorithm confusion).
    let public = TRUSTED.jwk().to_string();
    let mut h = Header::new(Algorithm::HS256);
    h.kid = Some("k1".into());
    let hs =
        jsonwebtoken::encode(&h, &claims(), &EncodingKey::from_secret(public.as_bytes())).unwrap();
    assert_eq!(code(&v, &hs).await, "auth.invalid_token", "HS256 refused");
    // alg none, unsigned.
    let none = format!(
        "{}.{}.",
        URL_SAFE_NO_PAD.encode(r#"{"alg":"none","kid":"k1"}"#),
        URL_SAFE_NO_PAD.encode(claims().to_string())
    );
    assert_eq!(
        code(&v, &none).await,
        "auth.invalid_token",
        "alg none refused"
    );
    // No key id.
    let no_kid = jsonwebtoken::encode(
        &Header::new(Algorithm::RS256),
        &claims(),
        &TRUSTED.encoding(),
    )
    .unwrap();
    assert_eq!(
        code(&v, &no_kid).await,
        "auth.invalid_token",
        "token without kid refused"
    );
    // An ID token of the same client: same keys and audience, but not an access token.
    let id_token = sign(&TRUSTED, &with(claims(), "nonce", json!("n-1")));
    assert_eq!(
        code(&v, &id_token).await,
        "auth.invalid_token",
        "ID token refused"
    );
    for k in ["jti", "client_id"] {
        let mut c = claims();
        c.as_object_mut().unwrap().remove(k);
        assert_eq!(
            code(&v, &sign(&TRUSTED, &c)).await,
            "auth.invalid_token",
            "token without {k} refused"
        );
    }
    let no_sub = sign(&TRUSTED, &with(claims(), "sub", json!(" ")));
    assert_eq!(
        code(&v, &no_sub).await,
        "auth.invalid_token",
        "empty subject refused"
    );
    assert_eq!(code(&v, "not-a-jwt").await, "auth.invalid_token");
    let missing = v.verify(None).await.unwrap_err().reason().code;
    assert_eq!(missing, "auth.missing_token");
    let basic = v.verify(Some("Basic abc")).await.unwrap_err().reason().code;
    assert_eq!(basic, "auth.missing_token");
}

#[tokio::test]
async fn keys_are_cached_and_unknown_key_ids_refetch_at_most_once_per_window() {
    let p = idp(&[&TRUSTED]).await;
    let v = p.verifier();
    let t = sign(&TRUSTED, &claims());
    assert_eq!(code(&v, &t).await, "accepted user-1");
    assert_eq!(code(&v, &t).await, "accepted user-1");
    assert_eq!(
        p.fetches(),
        1,
        "the key set is fetched once while it is fresh"
    );
    // A key id the fresh set does not hold, inside the refetch window: refused without a fetch.
    let unknown = sign(&ROTATED, &claims());
    for _ in 0..5 {
        assert_eq!(code(&v, &unknown).await, "auth.invalid_token");
    }
    assert_eq!(
        p.fetches(),
        1,
        "unknown key ids inside the refetch window cause no fetch"
    );
}

#[tokio::test]
async fn a_rotated_key_is_fetched_and_a_withdrawn_key_stops_working() {
    let p = idp(&[&TRUSTED]).await;
    let v = OidcVerifier::new(OidcConfig {
        refetch: Duration::ZERO,
        ..p.config()
    })
    .unwrap();
    assert_eq!(
        code(&v, &sign(&TRUSTED, &claims())).await,
        "accepted user-1"
    );
    // The provider rotates: the new key is found by refetching.
    *p.jwks.keys.lock().unwrap() = vec![ROTATED.jwk()];
    assert_eq!(
        code(&v, &sign(&ROTATED, &claims())).await,
        "accepted user-1"
    );
    assert_eq!(p.fetches(), 2);
    // The cached set is now the rotated one: the withdrawn key is refused.
    assert_eq!(
        code(&v, &sign(&TRUSTED, &claims())).await,
        "auth.invalid_token",
        "withdrawn key refused"
    );
}

#[tokio::test]
async fn an_expired_key_set_is_fetched_again_and_never_used_when_the_fetch_fails() {
    let p = idp(&[&TRUSTED]).await;
    let v = OidcVerifier::new(OidcConfig {
        cache: Duration::from_millis(200),
        refetch: Duration::from_millis(300),
        ..p.config()
    })
    .unwrap();
    let t = sign(&TRUSTED, &claims());
    assert_eq!(code(&v, &t).await, "accepted user-1");
    tokio::time::sleep(Duration::from_millis(400)).await;
    *p.jwks.fail.lock().unwrap() = 500;
    assert_eq!(
        code(&v, &t).await,
        "auth.idp_unavailable",
        "an expired key set is not used when the provider is down"
    );
    assert_eq!(p.fetches(), 2);
    *p.jwks.fail.lock().unwrap() = 0;
    // Back after the failure backoff (`refetch`).
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(code(&v, &t).await, "accepted user-1");
}

#[tokio::test]
async fn a_failing_provider_is_not_asked_again_within_the_refetch_window() {
    let p = idp(&[&TRUSTED]).await;
    *p.jwks.fail.lock().unwrap() = 503;
    let v = p.verifier();
    let t = sign(&TRUSTED, &claims());
    for _ in 0..5 {
        assert_eq!(code(&v, &t).await, "auth.idp_unavailable");
    }
    assert_eq!(
        p.fetches(),
        1,
        "requests during the failure backoff cause no fetch"
    );
}

/// A key set served chunked, without a Content-Length, by a bare HTTP/1.1 server: only the chunk count can hold the cap.
async fn chunked_key_set(body: String) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/keys", l.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut c, _)) = l.accept().await {
            let body = body.clone();
            tokio::spawn(async move {
                let mut req = [0u8; 4096];
                let _ = c.read(&mut req).await;
                let _ = c
                    .write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n")
                    .await;
                for part in body.as_bytes().chunks(1024) {
                    let _ = c
                        .write_all(format!("{:x}\r\n", part.len()).as_bytes())
                        .await;
                    let _ = c.write_all(part).await;
                    let _ = c.write_all(b"\r\n").await;
                }
                let _ = c.write_all(b"0\r\n\r\n").await;
            });
        }
    });
    url
}

#[tokio::test]
async fn an_oversized_answer_is_refused_while_it_is_read() {
    // No declared length: the cap counts the bytes read chunk by chunk (`read_capped`).
    let p = idp(&[&TRUSTED]).await;
    let pad = format!(
        r#"{{"keys":[{}],"pad":"{}"}}"#,
        TRUSTED.jwk(),
        "x".repeat(70_000)
    );
    let v = OidcVerifier::new(OidcConfig {
        jwks_url: chunked_key_set(pad).await,
        max_bytes: 4096,
        ..p.config()
    })
    .unwrap();
    assert_eq!(
        code(&v, &sign(&TRUSTED, &claims())).await,
        "auth.idp_unavailable",
        "oversized key set refused"
    );
    // The same chunked server under the cap works (the refusal above is the cap, not the transport).
    let v = OidcVerifier::new(OidcConfig {
        jwks_url: chunked_key_set(json!({ "keys": [TRUSTED.jwk()] }).to_string()).await,
        ..p.config()
    })
    .unwrap();
    assert_eq!(
        code(&v, &sign(&TRUSTED, &claims())).await,
        "accepted user-1"
    );
}

#[tokio::test]
async fn a_key_published_for_encryption_is_not_used() {
    let p = idp(&[&TRUSTED]).await;
    let t = sign(&TRUSTED, &claims());
    let mut enc = TRUSTED.jwk();
    enc["use"] = json!("enc");
    *p.jwks.body.lock().unwrap() = Some(json!({ "keys": [enc] }).to_string());
    assert_eq!(
        code(&p.verifier(), &t).await,
        "auth.invalid_token",
        "encryption key not used"
    );
    *p.jwks.body.lock().unwrap() = None;
    assert_eq!(code(&p.verifier(), &t).await, "accepted user-1");
}

#[tokio::test]
async fn a_broken_or_oversized_key_set_is_unavailable() {
    let p = idp(&[&TRUSTED]).await;
    let t = sign(&TRUSTED, &claims());
    *p.jwks.body.lock().unwrap() = Some("{not json".into());
    assert_eq!(code(&p.verifier(), &t).await, "auth.idp_unavailable");
    *p.jwks.body.lock().unwrap() = Some(format!(r#"{{"keys":[],"pad":"{}"}}"#, "x".repeat(70_000)));
    assert_eq!(
        code(&p.verifier(), &t).await,
        "auth.idp_unavailable",
        "oversized key set refused"
    );
    // A published key for another algorithm is not used for RS256.
    let mut other = TRUSTED.jwk();
    other["alg"] = json!("RS512");
    *p.jwks.body.lock().unwrap() = Some(json!({ "keys": [other] }).to_string());
    assert_eq!(code(&p.verifier(), &t).await, "auth.invalid_token");
}

#[test]
fn the_key_set_url_must_be_https_except_on_loopback() {
    let base = OidcConfig {
        issuer: ISSUER.into(),
        audience: AUDIENCE.into(),
        jwks_url: "https://id.example.test/oauth/v2/keys".into(),
        cache: Duration::from_secs(600),
        refetch: Duration::from_secs(30),
        leeway_seconds: 30,
        max_bytes: 65536,
        fetch_timeout: Duration::from_secs(5),
    };
    assert!(base.clone().checked().is_ok());
    for ok in [
        "http://127.0.0.1:9/k",
        "http://localhost:9/k",
        "http://[::1]:9/k",
    ] {
        let c = OidcConfig {
            jwks_url: ok.into(),
            ..base.clone()
        };
        assert!(c.checked().is_ok(), "{ok}");
    }
    for bad in [
        "http://id.example.test/k",
        "ftp://id.example.test/k",
        "not a url",
    ] {
        let c = OidcConfig {
            jwks_url: bad.into(),
            ..base.clone()
        };
        assert!(c.checked().is_err(), "{bad} must be refused");
    }
    let no_aud = OidcConfig {
        audience: " ".into(),
        ..base.clone()
    };
    assert!(no_aud.checked().is_err(), "empty audience refused");
    let no_iss = OidcConfig {
        issuer: "".into(),
        ..base
    };
    assert!(no_iss.checked().is_err(), "empty issuer refused");
}
