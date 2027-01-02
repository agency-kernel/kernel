//! A person whose sign-in cannot be looked up, because the database fails the read, is told of a fault of the server
//! and never that they are not signed in: an app that reads 401 drops a good session and asks for the password again.
#![cfg(feature = "testkit")]

use std::sync::Arc;
use std::time::Duration;

use adapter_channels::CaptureChannels;
use axum::Router;
use axum::body::Body;
use axum::http::Request;
use axum::routing::get;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use http_body_util::BodyExt;
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, TenantId, Uuid};
use rsa::pkcs1::EncodeRsaPrivateKey;
use rsa::traits::PublicKeyParts;
use rsa::{RsaPrivateKey, RsaPublicKey};
use serde_json::{Value as J, json};
use server::auth::{Auth, RedeemLimits, SignIn};
use server::oidc::OidcConfig;
use server::{AppState, Shared, app};
use tower::ServiceExt;

const ISS: &str = "https://id.example.test";
const AUD: &str = "platform-project";

/// The local provider's key set, and a token it signed for `sub`.
fn signed(sub: &str) -> (String, String) {
    let key = RsaPrivateKey::new(&mut rand::thread_rng(), 2048).unwrap();
    let p = RsaPublicKey::from(&key);
    let keys = json!({ "keys": [{ "kty": "RSA", "alg": "RS256", "kid": "k1",
        "n": URL_SAFE_NO_PAD.encode(p.n().to_bytes_be()), "e": URL_SAFE_NO_PAD.encode(p.e().to_bytes_be()) }] });
    let mut h = Header::new(Algorithm::RS256);
    h.kid = Some("k1".into());
    let now = chrono::Utc::now().timestamp();
    let claims = json!({ "iss": ISS, "aud": [AUD], "sub": sub, "client_id": "client-1", "jti": Uuid::new_v4(),
        "iat": now, "exp": now + 300 });
    let signer = EncodingKey::from_rsa_der(key.to_pkcs1_der().unwrap().as_bytes());
    (
        keys.to_string(),
        jsonwebtoken::encode(&h, &claims, &signer).unwrap(),
    )
}

async fn sign_in(keys: String) -> SignIn {
    let r = Router::new().route("/keys", get(move || async move { keys.clone() }));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, r).await.unwrap() });
    let cfg = OidcConfig {
        issuer: ISS.into(),
        audience: AUD.into(),
        jwks_url: format!("{base}/keys"),
        cache: Duration::from_secs(600),
        refetch: Duration::from_secs(30),
        leeway_seconds: 30,
        max_bytes: 65536,
        fetch_timeout: Duration::from_secs(5),
    };
    let limits = RedeemLimits {
        per_subject: 50,
        per_address: 500,
        keys_max: 10_000,
    };
    SignIn::new(cfg, format!("{base}/userinfo"), limits, None).unwrap()
}

async fn read(s: &Shared, tenant: TenantId, token: &str) -> (u16, J) {
    let req = Request::builder()
        .uri("/v1/records/individual")
        .header("authorization", format!("Bearer {token}"))
        .header("x-tenant", tenant.0.to_string())
        .body(Body::empty())
        .unwrap();
    let resp = app(s.clone()).oneshot(req).await.unwrap();
    let st = resp.status().as_u16();
    let b = resp.into_body().collect().await.unwrap().to_bytes();
    (st, serde_json::from_slice(&b).unwrap_or(J::Null))
}

#[tokio::test]
async fn a_lookup_the_database_fails_is_a_server_error_and_no_sign_out() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let (tenant, net, staff) = (TenantId(Uuid::new_v4()), Uuid::new_v4(), Uuid::new_v4());
    db.add_tenant(tenant, false).await;
    db.add_org(tenant, &[(net, None)]).await;
    db.bootstrap_member(tenant, ActorId(staff), net, "coordinator", &[net])
        .await;
    let account = Uuid::new_v4();
    db.exec(&format!(
        "INSERT INTO accounts (id, issuer, subject) VALUES ('{account}', '{ISS}', 'staff-1');
         INSERT INTO account_links (tenant_id, id, account_id, actor_id) VALUES ('{}', '{}', '{account}', '{staff}')",
        tenant.0,
        Uuid::new_v4()
    ))
    .await;
    let (keys, token) = signed("staff-1");
    let man = manifest::tutoring();
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let s: Shared = Arc::new(AppState {
        kernel: Arc::new(db.kernel(clock.clone()).with_manifest(man)),
        channels: Arc::new(CaptureChannels::new()),
        clock: clock.clone(),
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: Auth::Oidc(Box::new(sign_in(keys).await)),
        edge: Default::default(),
        test_clock: Arc::new(testkit::ControlledClock::new(clock)),
    });
    assert_eq!(read(&s, tenant, &token).await.0, 200);

    // Every table the lookup reads, in this test's own database: the account, its link here, the roles.
    for table in ["accounts", "account_links", "memberships"] {
        db.exec(&format!("ALTER TABLE {table} RENAME TO {table}_away"))
            .await;
        let (status, body) = read(&s, tenant, &token).await;
        assert!(
            status >= 500,
            "A DATABASE FAULT IS TOLD AS NOT SIGNED IN: {table}: {status} {body}"
        );
        let told = body.to_string();
        assert!(
            !told.contains(table) && !told.contains("relation"),
            "THE ANSWER TELLS OF THE DATABASE: {told}"
        );
        db.exec(&format!("ALTER TABLE {table}_away RENAME TO {table}"))
            .await;
        // The same token goes on once the database answers again.
        assert_eq!(read(&s, tenant, &token).await.0, 200, "{table}");
    }

    // Against a server error for everybody: an account nobody knows is refused as such.
    db.exec("DELETE FROM account_links").await;
    let (status, body) = read(&s, tenant, &token).await;
    assert!((400..500).contains(&status), "{status} {body}");
}
