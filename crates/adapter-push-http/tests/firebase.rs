//! Firebase against a stand-in for `oauth2.googleapis.com` and `fcm.googleapis.com` on this machine: what is signed,
//! what is sent, and what each answer becomes. Nothing here reaches Google. The service account is made for the run.
use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock, Mutex};

use adapter_channels::push::{Failure, Line, Push, Service};
use adapter_push_http::{DECLARATION, Firebase, KEY, PROJECT, UNCONFIRMED};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::{Router, extract::State, response::IntoResponse};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode};
use kernel_api::connections::{
    Connection, ConnectionState, ConnectionTester, Outcome, SettingValue,
};
use kernel_api::secrets::{OpenedSecrets, SecretValue};
use rsa::pkcs8::{EncodePrivateKey, EncodePublicKey, LineEnding};
use serde_json::{Value as J, json};

const EMAIL: &str = "pusher@project-1.example.test";

/// A key pair for the run: 1024 bits keeps a debug build quick; the signing is the same.
static PAIR: LazyLock<(String, String)> = LazyLock::new(|| {
    let private = rsa::RsaPrivateKey::new(&mut rand::thread_rng(), 1024).unwrap();
    let public = private.to_public_key();
    let private = private.to_pkcs8_pem(LineEnding::LF).unwrap().to_string();
    (private, public.to_public_key_pem(LineEnding::LF).unwrap())
});

fn account() -> SecretValue {
    let key = json!({
        "type": "service_account",
        "client_email": EMAIL,
        "private_key_id": "kid-1",
        "private_key": PAIR.0,
        "token_uri": "https://elsewhere.example.test/token",
    });
    SecretValue::new(key.to_string())
}

#[derive(Default)]
struct Seen {
    grants: usize,
    pushes: Vec<(String, J)>,
    /// What `/token` and `messages:send` answer next, in order; empty: success.
    token_says: Vec<(u16, J)>,
    fcm_says: Vec<(u16, J)>,
}

#[derive(Clone, Default)]
struct Stand(Arc<Mutex<Seen>>);

async fn google(State(s): State<Stand>, uri: Uri, h: HeaderMap, body: String) -> impl IntoResponse {
    let mut seen = s.0.lock().unwrap();
    let path = uri.path().to_string();
    let (status, answer) = if path == "/token" {
        let assertion = body.split("assertion=").nth(1).unwrap_or_default();
        assert!(
            body.starts_with("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer&")
        );
        let public = DecodingKey::from_rsa_pem(PAIR.1.as_bytes()).unwrap();
        let mut rules = Validation::new(Algorithm::RS256);
        rules.set_audience(&["https://oauth2.googleapis.com/token"]);
        rules.set_issuer(&[EMAIL]);
        let claims = decode::<J>(assertion, &public, &rules);
        assert!(
            claims.is_ok(),
            "PUSH: THE ASSERTION IS NOT SIGNED BY THE ACCOUNT"
        );
        let claims = claims.unwrap();
        assert_eq!(claims.header.kid.as_deref(), Some("kid-1"));
        assert_eq!(
            claims.claims["scope"],
            "https://www.googleapis.com/auth/firebase.messaging"
        );
        seen.grants += 1;
        let n = seen.grants;
        match seen.token_says.pop() {
            Some(said) => said,
            None => (
                200,
                json!({ "access_token": format!("at-{n}"), "expires_in": 3599 }),
            ),
        }
    } else {
        let bearer = h["authorization"].to_str().unwrap().to_string();
        assert!(
            bearer.starts_with("Bearer at-"),
            "PUSH: FCM WAS CALLED WITHOUT THE TOKEN"
        );
        seen.pushes
            .push((path, serde_json::from_str(&body).unwrap()));
        match seen.fcm_says.pop() {
            Some(said) => said,
            None => (200, json!({ "name": "projects/project-1/messages/1" })),
        }
    };
    (StatusCode::from_u16(status).unwrap(), answer.to_string())
}

impl Stand {
    async fn start() -> (Self, Firebase) {
        let s = Stand::default();
        let app = Router::new().fallback(google).with_state(s.clone());
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        (s, Firebase::on_loopback(port).unwrap())
    }
    fn with<T>(&self, f: impl FnOnce(&mut Seen) -> T) -> T {
        f(&mut self.0.lock().unwrap())
    }
}

fn settings(project: &str) -> BTreeMap<String, SettingValue> {
    [(PROJECT.to_string(), SettingValue::Text(project.into()))].into()
}

fn push<'a>(key: &'a str) -> Push<'a> {
    Push {
        key,
        token: "tok-phone",
        title: "Reminder".into(),
        text: "Maths at 17:00".into(),
        delivery: "d-1".into(),
    }
}

async fn send(f: &Firebase, project: &str, key: Option<&SecretValue>) -> Result<String, Failure> {
    let s = settings(project);
    let line = Line { settings: &s, key };
    f.send(line, &push("k1")).await
}

fn error(status: u16, code: &str) -> (u16, J) {
    let details = json!([{ "@type": "type.googleapis.com/google.firebase.fcm.v1.FcmError", "errorCode": code }]);
    (
        status,
        json!({ "error": { "code": status, "details": details } }),
    )
}

#[test]
fn the_declaration_names_only_googles_two_hosts() {
    assert_eq!(
        DECLARATION.hosts,
        ["oauth2.googleapis.com", "fcm.googleapis.com"]
    );
    assert_eq!(DECLARATION.secrets, [KEY.0]);
    assert!(DECLARATION.settings.iter().all(|s| s.routes_credential));
}

/// ADR 045 decision 5: the title, the text and the delivery id, to the one device; no record data. One token for
/// many pushes while it lasts.
#[tokio::test]
async fn a_push_reaches_fcm_with_its_title_text_and_delivery() {
    let (s, f) = Stand::start().await;
    let key = account();
    let name = send(&f, "project-1", Some(&key)).await.unwrap();
    assert_eq!(name, "projects/project-1/messages/1");
    send(&f, "project-1", Some(&key)).await.unwrap();
    let (grants, pushes) = s.with(|s| (s.grants, s.pushes.clone()));
    assert_eq!(grants, 1, "PUSH: A NEW TOKEN WAS ASKED FOR EVERY PUSH");
    let (path, body) = &pushes[0];
    assert_eq!(path, "/v1/projects/project-1/messages:send");
    assert_eq!(
        body,
        &json!({ "message": {
            "token": "tok-phone",
            "notification": { "title": "Reminder", "body": "Maths at 17:00" },
            "data": { "delivery": "d-1" },
        }}),
        "PUSH: FCM GOT ANOTHER MESSAGE"
    );
}

/// What each error of FCM becomes for the gate.
#[tokio::test]
async fn each_error_of_fcm() {
    for (said, want) in [
        (error(400, "UNREGISTERED"), Failure::DeviceGone),
        // Another project's token, or no such project: the agency's setting is wrong, not the device.
        ((404, json!({})), Failure::Refused),
        (error(403, "SENDER_ID_MISMATCH"), Failure::Refused),
        (error(400, "INVALID_ARGUMENT"), Failure::Refused),
        (error(401, "THIRD_PARTY_AUTH_ERROR"), Failure::KeyRefused),
        (error(403, "PERMISSION_DENIED"), Failure::KeyRefused),
        (error(429, "QUOTA_EXCEEDED"), Failure::Busy),
        (error(503, "UNAVAILABLE"), Failure::Busy),
    ] {
        let (s, f) = Stand::start().await;
        s.with(|s| s.fcm_says.push(said.clone()));
        let got = send(&f, "project-1", Some(&account())).await;
        assert_eq!(got, Err(want), "PUSH: WRONG FAILURE FOR {said:?}");
    }
}

/// An access token FCM no longer takes is dropped: the next push asks for a new one.
#[tokio::test]
async fn a_token_fcm_refuses_is_not_used_again() {
    let (s, f) = Stand::start().await;
    let key = account();
    s.with(|s| s.fcm_says.push(error(401, "UNAUTHENTICATED")));
    assert_eq!(
        send(&f, "project-1", Some(&key)).await,
        Err(Failure::KeyRefused)
    );
    send(&f, "project-1", Some(&key)).await.unwrap();
    assert_eq!(
        s.with(|s| s.grants),
        2,
        "PUSH: A REFUSED TOKEN WAS USED AGAIN"
    );
}

/// A key or project that cannot be right never reaches FCM, and the key's own `token_uri` is never followed.
#[tokio::test]
async fn a_bad_key_or_project_never_reaches_fcm() {
    let (s, f) = Stand::start().await;
    let no_json = SecretValue::new("not json");
    let no_pem = SecretValue::new(json!({ "client_email": EMAIL, "private_key": "x" }).to_string());
    let good = account();
    for (project, key) in [
        ("project-1", None),
        ("project-1", Some(&no_json)),
        ("project-1", Some(&no_pem)),
        ("../other/x", Some(&good)),
        ("", Some(&good)),
    ] {
        let got = send(&f, project, key).await;
        assert_eq!(
            got,
            Err(Failure::KeyRefused),
            "PUSH: A BAD KEY OR PROJECT REACHED FCM: {project}"
        );
    }
    s.with(|s| {
        s.token_says
            .push((400, json!({ "error": "invalid_grant" })))
    });
    assert_eq!(
        send(&f, "project-1", Some(&good)).await,
        Err(Failure::KeyRefused)
    );
    let pushes = s.with(|s| s.pushes.len());
    assert_eq!(pushes, 0, "PUSH: A BAD KEY OR PROJECT REACHED FCM");
}

#[tokio::test]
async fn nobody_listening_is_not_reached() {
    // Held, never listening: a freed port can be given to another test's server, which then answers.
    let closed = tokio::net::TcpSocket::new_v4().unwrap();
    closed.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let port = closed.local_addr().unwrap().port();
    let f = Firebase::on_loopback(port).unwrap();
    let got = send(&f, "project-1", Some(&account())).await;
    assert_eq!(got, Err(Failure::NotReached));
}

/// FCM cannot be asked: a push whose answer was lost counts as sent, once.
#[tokio::test]
async fn a_lost_answer_counts_as_sent() {
    let (_, f) = Stand::start().await;
    let s = settings("project-1");
    let key = account();
    let line = Line {
        settings: &s,
        key: Some(&key),
    };
    assert_eq!(f.find(line, "k1").await, Ok(Some(UNCONFIRMED.to_string())));
}

/// ADR 037 decision 3: the test sends nothing a phone shows (`validate_only`, to no device), and tells a working
/// account from a refused one.
#[tokio::test]
async fn the_connection_test() {
    let connection = Connection {
        kind: "push".into(),
        provider: "firebase".into(),
        state: ConnectionState::Testing,
        version: 1,
        settings: settings("project-1"),
    };
    let secrets = OpenedSecrets::new([(KEY.0.to_string(), account())]);
    let (s, f) = Stand::start().await;
    assert_eq!(
        f.test(&connection, &secrets, None).await,
        Outcome::Succeeded
    );
    s.with(|s| s.fcm_says.push(error(400, "INVALID_ARGUMENT")));
    assert_eq!(
        f.test(&connection, &secrets, None).await,
        Outcome::Succeeded
    );
    let (_, body) = s.with(|s| s.pushes[0].clone());
    assert_eq!(
        body["validate_only"], true,
        "PUSH: THE TEST COULD SHOW ON A PHONE"
    );
    assert_eq!(body["message"]["token"], "connection-test");
    let (s, f) = Stand::start().await;
    s.with(|s| {
        s.token_says
            .push((400, json!({ "error": "invalid_grant" })))
    });
    let refused = Outcome::Failed(kernel_api::Reason::new("connection.key_refused"));
    assert_eq!(
        f.test(&connection, &secrets, None).await,
        refused,
        "PUSH: A REFUSED KEY PASSED THE TEST"
    );
}

/// A file that repeats another agency's email and key id, with no key of its own, never reaches that agency's token.
#[tokio::test]
async fn a_key_file_that_only_repeats_an_account_is_refused() {
    let (s, f) = Stand::start().await;
    send(&f, "project-1", Some(&account())).await.unwrap();
    let forged =
        json!({ "client_email": EMAIL, "private_key_id": "kid-1", "private_key": "not a key" });
    let forged = SecretValue::new(forged.to_string());
    let got = send(&f, "project-1", Some(&forged)).await;
    assert_eq!(
        got,
        Err(Failure::KeyRefused),
        "PUSH: A FORGED KEY FILE USED ANOTHER AGENCY'S TOKEN"
    );
    assert_eq!(s.with(|s| s.pushes.len()), 1);
}

/// A project other than the app's fails the test: the agency hears it before a push is lost. Nothing is deleted.
#[tokio::test]
async fn the_connection_test_fails_on_another_project() {
    let connection = Connection {
        kind: "push".into(),
        provider: "firebase".into(),
        state: ConnectionState::Testing,
        version: 1,
        settings: settings("project-2"),
    };
    let secrets = OpenedSecrets::new([(KEY.0.to_string(), account())]);
    let refused = Outcome::Failed(kernel_api::Reason::new("connection.key_refused"));
    for said in [(404, json!({})), error(403, "SENDER_ID_MISMATCH")] {
        let (s, f) = Stand::start().await;
        s.with(|s| s.fcm_says.push(said.clone()));
        assert_eq!(
            f.test(&connection, &secrets, None).await,
            refused,
            "PUSH: ANOTHER PROJECT PASSED THE TEST: {said:?}"
        );
    }
}

/// An access token said to last for ever is kept an hour at most, and nothing overflows.
#[tokio::test]
async fn an_absurd_lifetime_is_capped() {
    let (s, f) = Stand::start().await;
    let forever = json!({ "access_token": "at-forever", "expires_in": u64::MAX });
    s.with(|s| s.token_says.push((200, forever)));
    send(&f, "project-1", Some(&account())).await.unwrap();
    send(&f, "project-1", Some(&account())).await.unwrap();
    assert_eq!(s.with(|s| s.grants), 1);
}

/// A token whose time is up leaves the cache when the next one comes in: a key replaced leaves nothing behind.
#[tokio::test]
async fn an_ended_token_leaves_the_cache() {
    let (s, f) = Stand::start().await;
    // It lasts no longer than the margin: ended as soon as it is kept.
    let short = json!({ "access_token": "at-short", "expires_in": 300 });
    s.with(|s| s.token_says.push((200, short)));
    send(&f, "project-1", Some(&account())).await.unwrap();
    let mut replaced: J = serde_json::from_str(account().expose()).unwrap();
    replaced["note"] = json!("the same account, its file saved again");
    let replaced = SecretValue::new(replaced.to_string());
    send(&f, "project-1", Some(&replaced)).await.unwrap();
    assert_eq!(
        f.cached_tokens(),
        1,
        "PUSH: AN ENDED ACCESS TOKEN STAYED IN THE CACHE"
    );
}
