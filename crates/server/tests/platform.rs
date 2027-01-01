//! The platform operator's door over HTTP (ADR 029, `server::platform`): a local key set (RSA key made per run; no
//! identity provider, nothing paid) signs tokens for the tenants' audience, the operators' and both. Every refusal
//! comes after the positive case on the same data (GQ1).
#![cfg(feature = "testkit")]

use std::sync::{Arc, LazyLock};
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
use kernel::testkit::TestDb;
use kernel::{Kernel, SystemClock};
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
const TENANTS: &str = "tenant-project";
const OPERATORS: &str = "operator-project";

static KEY: LazyLock<RsaPrivateKey> =
    LazyLock::new(|| RsaPrivateKey::new(&mut rand::thread_rng(), 2048).unwrap());

fn token(sub: &str, aud: J) -> String {
    let mut h = Header::new(Algorithm::RS256);
    h.kid = Some("k1".into());
    let now = chrono::Utc::now().timestamp();
    let c = json!({ "iss": ISS, "aud": aud, "sub": sub, "client_id": "c", "jti": Uuid::new_v4(), "iat": now, "exp": now + 300 });
    let k = EncodingKey::from_rsa_der(KEY.to_pkcs1_der().unwrap().as_bytes());
    jsonwebtoken::encode(&h, &c, &k).unwrap()
}

/// Who the provider says the token's subject is: `<sub>@example.test`, verified unless the subject says otherwise.
async fn userinfo(h: axum::http::HeaderMap) -> String {
    let t = h["authorization"].to_str().unwrap();
    let body = URL_SAFE_NO_PAD
        .decode(t.split('.').nth(1).unwrap())
        .unwrap();
    let claims: J = serde_json::from_slice(&body).unwrap();
    let sub = claims["sub"].as_str().unwrap();
    json!({ "sub": sub, "email": format!("{sub}@example.test"), "email_verified": sub != "unverified" }).to_string()
}

/// The provider's published keys and userinfo, on a loopback address.
async fn provider() -> String {
    let p = RsaPublicKey::from(&*KEY);
    let keys = json!({ "keys": [{ "kty": "RSA", "alg": "RS256", "kid": "k1",
        "n": URL_SAFE_NO_PAD.encode(p.n().to_bytes_be()), "e": URL_SAFE_NO_PAD.encode(p.e().to_bytes_be()) }] })
    .to_string();
    let r = Router::new()
        .route("/keys", get(move || async move { keys.clone() }))
        .route("/userinfo", get(userinfo));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, r).await.unwrap() });
    base
}

fn sign_in(base: &str) -> SignIn {
    let cfg = OidcConfig {
        issuer: ISS.into(),
        audience: TENANTS.into(),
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

struct W {
    db: TestDb,
    base: String,
    tenant: TenantId,
}

/// One tenant whose admin is subject `staff-1`, and one operator, subject `op-1`.
async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, false).await;
    let (net, staff, account) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_org(tenant, &[(net, None)]).await;
    let role = manifest::tutoring().pack_config["admin.roles"][0]
        .as_str()
        .unwrap();
    db.bootstrap_member(tenant, ActorId(staff), net, role, &[net])
        .await;
    db.exec(&format!(
        "INSERT INTO accounts (id, issuer, subject) VALUES ('{account}', '{ISS}', 'staff-1');
         INSERT INTO account_links (tenant_id, id, account_id, actor_id) VALUES ('{}', '{}', '{account}', '{staff}');
         INSERT INTO platform_operators (id, issuer, subject, email, role)
           VALUES ('{}', '{ISS}', 'op-1', 'op-1@example.test', 'platform_admin')",
        tenant.0,
        Uuid::new_v4(),
        Uuid::new_v4()
    ))
    .await;
    Some(W {
        db,
        base: provider().await,
        tenant,
    })
}

impl W {
    fn state(&self, auth: SignIn, kernel: impl FnOnce(Kernel) -> Kernel) -> Shared {
        let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
        let clock: Arc<dyn Clock> = test_clock.clone();
        let m = manifest::tutoring();
        Arc::new(AppState {
            kernel: Arc::new(kernel(self.db.kernel(clock.clone()))),
            channels: Arc::new(CaptureChannels::new()),
            clock,
            manifest: m,
            occurrence_blueprint: Arc::new(m.blueprint("occurrence").cloned().unwrap()),
            auth: Auth::Oidc(Box::new(auth)),
            edge: Default::default(),
            test_clock,
        })
    }

    fn open(&self) -> Shared {
        self.state(
            sign_in(&self.base).with_operators(OPERATORS).unwrap(),
            |k| k,
        )
    }

    async fn call(&self, s: &Shared, method: &str, path: &str, tok: Option<&str>) -> (u16, J) {
        self.send(s, method, path, tok, json!({})).await
    }

    async fn send(
        &self,
        s: &Shared,
        method: &str,
        path: &str,
        tok: Option<&str>,
        body: J,
    ) -> (u16, J) {
        self.send_in(self.tenant.0, s, method, path, tok, body)
            .await
    }

    /// The same, naming `tenant`.
    async fn send_in(
        &self,
        tenant: Uuid,
        s: &Shared,
        method: &str,
        path: &str,
        tok: Option<&str>,
        body: J,
    ) -> (u16, J) {
        let mut r = Request::builder()
            .method(method)
            .uri(path)
            .header("x-tenant", tenant.to_string())
            .header("content-type", "application/json");
        if let Some(t) = tok {
            r = r.header("authorization", format!("Bearer {t}"));
        }
        let r = app(s.clone())
            .oneshot(r.body(Body::from(body.to_string())).unwrap())
            .await
            .unwrap();
        let status = r.status().as_u16();
        let b = r.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&b).unwrap_or(J::Null))
    }
}

/// (method, path) of every entry of the registry's `section`, `{...}` filled with an id.
fn declared(section: &str) -> Vec<(String, String)> {
    let reg: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(include_str!("../routes.yaml")).unwrap();
    let fill = |path: &str| -> String {
        path.split('/')
            .map(|p| match p.starts_with('{') {
                true => "00000000-0000-7000-8000-000000000001",
                false => p,
            })
            .collect::<Vec<_>>()
            .join("/")
    };
    reg[section]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|r| {
            let path = r["path"].as_str().unwrap();
            (r["method"].as_str().unwrap().to_string(), fill(path))
        })
        .collect()
}

#[tokio::test]
async fn an_operator_reads_who_they_are_and_the_operators() {
    let Some(w) = world().await else { return };
    let s = w.open();
    let t = token("op-1", json!([OPERATORS]));
    let (st, me) = w.call(&s, "GET", "/v1/platform/me", Some(&t)).await;
    assert_eq!(st, 200, "{me}");
    assert_eq!(
        (&me["email"], &me["role"], &me["can"]),
        (
            &json!("op-1@example.test"),
            &json!("platform_admin"),
            &json!({ "Audit": ["view"], "Grants": ["countersign", "end", "read", "request", "view"], "Health": ["view"], "Operators": ["countersign", "end", "request", "view"], "Packs": ["view"], "Tenants": ["create", "set_status", "view"], "Values": ["edit", "view"] })
        )
    );
    let (st, l) = w.call(&s, "GET", "/v1/platform/operators", Some(&t)).await;
    assert_eq!(st, 200, "{l}");
    assert_eq!(l["items"].as_array().map(Vec::len), Some(1));
    assert_eq!(
        (&l["items"][0]["id"], &l["items"][0]["you"]),
        (&me["id"], &json!(true))
    );
    // The provider's word is not enough: a subject of the operator project that is no listed operator is refused.
    for sub in ["staff-1", "op-2"] {
        let (st, b) = w
            .call(
                &s,
                "GET",
                "/v1/platform/me",
                Some(&token(sub, json!([OPERATORS]))),
            )
            .await;
        assert_eq!(
            (st, &b["code"]),
            (403, &json!("platform.not_operator")),
            "{sub}"
        );
    }
    w.db.drop_db().await;
}

/// The worker's round deletes the reports past the tenant's retention and keeps the others (k-client-diagnostics).
#[tokio::test]
async fn a_worker_round_purges_the_reports_past_their_retention() {
    let Some(w) = world().await else { return };
    let s = w.open();
    let staff = token("staff-1", json!([TENANTS]));
    let report = |m: &str| json!({ "kind": "crash", "client": "web", "app_version": "1", "platform": "web", "message": m });
    for m in ["old", "new"] {
        let (st, b) = w
            .send(&s, "POST", "/v1/diagnostics", Some(&staff), report(m))
            .await;
        assert_eq!((st, &b["kept"]), (200, &json!(true)), "{b}");
    }
    let count = |only: &str| {
        format!(
            "SELECT count(*) FROM client_diagnostics WHERE tenant_id = '{}'{only}",
            w.tenant.0
        )
    };
    w.db.exec(&format!(
        "UPDATE client_diagnostics SET hour = hour - interval '400 days' WHERE tenant_id = '{}' AND message = 'old'",
        w.tenant.0
    ))
    .await;
    w.db.exec(&format!(
        "INSERT INTO command_replays (tenant_id, id, actor_id, replay_key, fingerprint, created_at) \
         SELECT '{}', gen_random_uuid(), gen_random_uuid(), 'k', 'f', now() - interval '400 days'",
        w.tenant.0
    ))
    .await;
    let jobs = server::worker::Jobs::new(&s).expect("jobs");
    let failed = server::worker::Rounds::round(&jobs).await;
    assert!(failed.is_empty(), "{failed:?}");
    assert_eq!(
        w.db.scalar(&count(" AND message = 'old'")).await,
        0,
        "DIAGNOSTICS: THE WORKER'S ROUND PURGES"
    );
    assert_eq!(
        w.db.scalar(&count("")).await,
        1,
        "the report within the retention stays"
    );
    assert_eq!(
        w.db.count(w.tenant, "command_replays").await,
        0,
        "THE WORKER'S ROUND LETS THE COPIES GO"
    );
    w.db.drop_db().await;
}

/// The worker's round deletes the sign-ins past the days the tenant keeps them, and no other (k-person-history).
#[tokio::test]
async fn a_worker_round_purges_the_sign_ins_past_their_days() {
    let Some(w) = world().await else { return };
    let s = w.open();
    w.db.exec(&format!(
        "INSERT INTO sign_ins (tenant_id, id, actor_id, at, device, os, browser) \
         SELECT '{}', gen_random_uuid(), gen_random_uuid(), now() - d * interval '1 day', 'phone', 'ios', 'safari' \
         FROM unnest(ARRAY[1, 400, 500]) d",
        w.tenant.0
    ))
    .await;
    let jobs = server::worker::Jobs::new(&s).expect("jobs");
    let failed = server::worker::Rounds::round(&jobs).await;
    assert!(failed.is_empty(), "{failed:?}");
    let left = w.db.scalar("SELECT count(*) FROM sign_ins").await;
    assert_eq!(left, 1, "SIGN-INS: THE WORKER'S ROUND PURGES");
    w.db.drop_db().await;
}

/// The tenant's admin, on every platform route the registry declares: refused, with the tenant's token and with one
/// that names both audiences.
#[tokio::test]
async fn a_tenant_token_opens_no_platform_route() {
    let Some(w) = world().await else { return };
    let s = w.open();
    let staff = token("staff-1", json!([TENANTS]));
    let (st, b) = w.call(&s, "GET", "/v1/settings", Some(&staff)).await;
    assert_eq!(st, 200, "the tenant's admin reads their settings: {b}");
    let routes = declared("platform");
    assert!(routes.len() >= 2, "{routes:?}");
    for (m, p) in routes {
        assert_eq!(
            w.call(&s, &m, &p, None).await.0,
            401,
            "{m} {p} without a token"
        );
        let (st, b) = w
            .call(&s, &m, &p, Some(&token("op-1", json!(TENANTS))))
            .await;
        assert_eq!(
            (st, &b["code"]),
            (401, &json!("auth.invalid_token")),
            "PLATFORM ROUTE OPEN to a tenant token: {m} {p}"
        );
        let both = token("op-1", json!([OPERATORS, TENANTS]));
        let (st, b) = w.call(&s, &m, &p, Some(&both)).await;
        assert_eq!(
            (st, &b["code"]),
            (401, &json!("auth.invalid_token")),
            "PLATFORM ROUTE OPEN to a token of both audiences: {m} {p}"
        );
        // A third application at the same provider: the operators' audience is required, not only the tenants' refused.
        let other = token("op-1", json!(["another-project"]));
        let (st, b) = w.call(&s, &m, &p, Some(&other)).await;
        assert_eq!(
            (st, &b["code"]),
            (401, &json!("auth.invalid_token")),
            "PLATFORM ROUTE OPEN to another application's token: {m} {p}"
        );
    }
    w.db.drop_db().await;
}

/// The reverse: an operator's token, and one naming both audiences, on every kernel resource route of a tenant and a
/// records route, for the subject that is the tenant's admin.
#[tokio::test]
async fn an_operator_token_opens_no_tenant_route() {
    let Some(w) = world().await else { return };
    let s = w.open();
    let mut routes = declared("kernel");
    routes.push(("GET".into(), "/v1/occurrences".into()));
    let staff = token("staff-1", json!([TENANTS]));
    let (st, _) = w.call(&s, "GET", "/v1/occurrences", Some(&staff)).await;
    assert_eq!(st, 200, "the tenant's admin reads");
    for (m, p) in routes {
        for aud in [json!([OPERATORS]), json!(OPERATORS)] {
            let (st, b) = w.call(&s, &m, &p, Some(&token("staff-1", aud))).await;
            assert_eq!(
                (st, &b["code"]),
                (401, &json!("auth.invalid_token")),
                "TENANT ROUTE OPEN to an operator token: {m} {p}"
            );
        }
        let both = token("staff-1", json!([TENANTS, OPERATORS]));
        let (st, b) = w.call(&s, &m, &p, Some(&both)).await;
        assert_eq!(
            (st, &b["code"]),
            (401, &json!("auth.invalid_token")),
            "TENANT ROUTE OPEN to a token of both audiences: {m} {p}"
        );
    }
    w.db.drop_db().await;
}

#[tokio::test]
async fn without_an_operator_audience_there_is_no_platform_route() {
    let Some(w) = world().await else { return };
    let s = w.state(sign_in(&w.base), |k| k);
    for (m, p) in declared("platform") {
        for t in [
            token("op-1", json!([OPERATORS])),
            token("op-1", json!([TENANTS])),
        ] {
            let (st, b) = w.call(&s, &m, &p, Some(&t)).await;
            assert_eq!(
                (st, &b["code"]),
                (404, &json!("route.not_found")),
                "{m} {p}"
            );
        }
    }
    w.db.drop_db().await;
}

/// A tenant admin's change with its reason, on both sides of the log: their own `/v1/audit`, the operator's by tenant.
#[tokio::test]
async fn a_change_is_read_in_the_tenants_log_and_the_operators() {
    let Some(w) = world().await else { return };
    let s = w.open();
    let staff = token("staff-1", json!([TENANTS]));
    let op = token("op-1", json!([OPERATORS]));
    let patch = |version: i64, reason: J| json!({ "version": version, "values": { "tenant.time_zone": "Europe/Paris" }, "reason": reason });
    let (st, b) = w
        .send(
            &s,
            "PATCH",
            "/v1/settings",
            Some(&staff),
            patch(0, json!("moved")),
        )
        .await;
    assert_eq!(st, 200, "{b}");
    for (reason, want) in [
        (json!(" "), "field.missing"),
        (json!(3), "field.wrong_type"),
    ] {
        let (st, b) = w
            .send(&s, "PATCH", "/v1/settings", Some(&staff), patch(1, reason))
            .await;
        assert_eq!((st, &b["code"]), (422, &json!(want)), "{b}");
    }
    let (st, mine) = w.call(&s, "GET", "/v1/audit", Some(&staff)).await;
    assert_eq!(st, 200, "{mine}");
    let e = &mine["items"][0];
    assert_eq!(
        (
            &e["object"],
            &e["from"],
            &e["to"],
            &e["reason"],
            &e["by_operator"]
        ),
        (
            &json!("tenant.time_zone"),
            &J::Null,
            &json!("Europe/Paris"),
            &json!("moved"),
            &json!(false)
        )
    );
    let of = |t: &str| format!("/v1/platform/audit?tenant={t}");
    let (st, theirs) = w
        .call(&s, "GET", &of(&w.tenant.0.to_string()), Some(&op))
        .await;
    assert_eq!((st, &theirs["items"]), (200, &mine["items"]));
    let (st, all) = w.call(&s, "GET", "/v1/platform/audit", Some(&op)).await;
    assert_eq!((st, &all["items"]), (200, &mine["items"]));
    // The next page of the last row is empty; the platform has no row of its own yet.
    let next = format!("/v1/audit?before={}", mine["next"].as_str().unwrap());
    for (p, t) in [(next, &staff), (of("platform"), &op)] {
        let (st, l) = w.call(&s, "GET", &p, Some(t)).await;
        assert_eq!((st, l), (200, json!({ "items": [], "next": null })), "{p}");
    }
    for (p, want) in [
        (of("nope"), (422, "field.wrong_type")),
        (
            of(&Uuid::new_v4().to_string()),
            (404, "platform.unknown_tenant"),
        ),
        (
            "/v1/platform/audit?before=x".into(),
            (422, "field.wrong_type"),
        ),
        (
            "/v1/platform/audit?limit=0".into(),
            (422, "field.wrong_type"),
        ),
        ("/v1/platform/audit?who=x".into(), (422, "field.unknown")),
    ] {
        let (st, b) = w.call(&s, "GET", &p, Some(&op)).await;
        assert_eq!((st, b["code"].as_str().unwrap()), want, "{p}");
    }
    w.db.drop_db().await;
}

/// The list, and suspending and reopening over HTTP: the tenant's people are out at once and back in after.
#[tokio::test]
async fn an_operator_suspends_and_reopens_a_tenant() {
    let Some(w) = world().await else { return };
    let s = w.open();
    let staff = token("staff-1", json!([TENANTS]));
    let op = token("op-1", json!([OPERATORS]));
    let id = w.tenant.0.to_string();
    let path = format!("/v1/platform/tenants/{id}/status");
    let (st, l) = w.call(&s, "GET", "/v1/platform/tenants", Some(&op)).await;
    assert_eq!(
        (st, &l["items"][0]["id"], &l["items"][0]["suspended"]),
        (200, &json!(id), &json!(false)),
        "{l}"
    );
    for on in [true, false] {
        for (body, want) in [
            (json!({ "suspended": on }), "field.missing"),
            (json!({ "reason": "why" }), "field.missing"),
            (json!({ "suspended": on, "reason": " " }), "field.missing"),
            (json!({ "suspended": on, "reason": 3 }), "field.wrong_type"),
            (
                json!({ "suspended": "yes", "reason": "why" }),
                "field.wrong_type",
            ),
            (
                json!({ "suspended": on, "reason": "x", "name": "y" }),
                "field.unknown",
            ),
        ] {
            let (st, b) = w.send(&s, "PUT", &path, Some(&op), body).await;
            assert_eq!((st, &b["code"]), (422, &json!(want)), "{b}");
        }
        let body = json!({ "suspended": on, "reason": "why" });
        let (st, t) = w.send(&s, "PUT", &path, Some(&op), body).await;
        assert_eq!((st, &t["suspended"]), (200, &json!(on)), "{t}");
        let got = w.call(&s, "GET", "/v1/settings", Some(&staff)).await;
        if on {
            let (path, t) = ("/v1/settings", Some(staff.as_str()));
            let unknown = w
                .send_in(Uuid::new_v4(), &s, "GET", path, t, json!({}))
                .await;
            assert_eq!(
                got, unknown,
                "A SUSPENDED TENANT answers unlike an unknown one"
            );
        } else {
            assert_eq!(got.0, 200, "reopened: {}", got.1);
        }
    }
    for bad in [Uuid::new_v4().to_string(), "nope".into()] {
        let p = format!("/v1/platform/tenants/{bad}/status");
        let body = json!({ "suspended": true, "reason": "why" });
        let (st, b) = w.send(&s, "PUT", &p, Some(&op), body).await;
        assert_eq!((st, &b["code"]), (404, &json!("platform.unknown_tenant")));
    }
    w.db.drop_db().await;
}

/// A new tenant over HTTP, with the invitation to hand over.
#[tokio::test]
async fn an_operator_adds_a_tenant() {
    let Some(w) = world().await else { return };
    let s = w.open();
    let op = token("op-1", json!([OPERATORS]));
    let path = "/v1/platform/tenants";
    let good = json!({
        "name": "North", "environment": "production", "admin_email": "first@example.test",
        "reason": "signed", "settings": { "tenant.week_starts_on": "sunday" },
    });
    let (st, b) = w.send(&s, "POST", path, Some(&op), good.clone()).await;
    assert_eq!((st, &b["tenant"]["name"]), (201, &json!("North")), "{b}");
    assert_eq!(b["tenant"]["suspended"], json!(false));
    assert!(b["invitation"]["id"].is_string() && b["invitation"]["expires_at"].is_string());
    let (_, l) = w.call(&s, "GET", path, Some(&op)).await;
    assert_eq!(l["items"].as_array().unwrap().len(), 2);
    let (st, b) = w.send(&s, "POST", path, Some(&op), good.clone()).await;
    assert_eq!((st, &b["code"]), (409, &json!("platform.tenant_exists")));
    for (field, value, want) in [
        ("name", J::Null, "field.wrong_type"),
        ("settings", json!([]), "field.wrong_type"),
        ("placement", json!("own_schema"), "field.unknown"),
    ] {
        let mut bad = good.clone();
        bad[field] = value;
        let (st, b) = w.send(&s, "POST", path, Some(&op), bad).await;
        assert_eq!((st, &b["code"]), (422, &json!(want)), "{field}");
    }
    for field in ["name", "environment", "admin_email", "reason"] {
        let mut bad = good.clone();
        bad.as_object_mut().unwrap().remove(field);
        let (st, b) = w.send(&s, "POST", path, Some(&op), bad).await;
        assert_eq!((st, &b["code"]), (422, &json!("field.missing")), "{field}");
    }
    w.db.drop_db().await;
}

/// The settings a new tenant can start with, before it exists; and one of them given as listed.
#[tokio::test]
async fn an_operator_reads_what_a_new_tenant_can_start_with() {
    let Some(w) = world().await else { return };
    let s = w.open();
    let op = token("op-1", json!([OPERATORS]));
    let read = async |locale: &str| {
        let path = format!("/v1/platform/tenant-settings?locale={locale}");
        let (st, b) = w.call(&s, "GET", &path, Some(&op)).await;
        assert_eq!(st, 200, "{b}");
        let l = b["items"].as_array().unwrap();
        let i = l.iter().find(|i| i["key"] == "tenant.week_starts_on");
        i.expect("the key").clone()
    };
    let (en, fr) = (read("en").await, read("fr").await);
    let label = |i: &J| i["label"].as_str().unwrap().to_string();
    assert!(!label(&en).contains("tenant.week"), "A CODE for a label");
    assert_ne!(label(&en), label(&fr), "NOT IN THE READER'S LANGUAGE");
    let want = json!({
        "key": "tenant.week_starts_on", "type": en["type"], "label": label(&en), "value": en["value"],
        "min": null, "max": null, "options": en["options"], "pairs": false, "unit": null,
        "format": null, "member_of": null,
    });
    assert_eq!(en, want);
    let options = en["options"].as_array().unwrap();
    let other = options
        .iter()
        .find(|o| **o != en["value"])
        .expect("a choice");
    let new = json!({
        "name": "North", "environment": "test", "admin_email": "first@example.test", "reason": "signed",
        "settings": { "tenant.week_starts_on": other },
    });
    let (st, b) = w
        .send(&s, "POST", "/v1/platform/tenants", Some(&op), new)
        .await;
    assert_eq!(st, 201, "WHAT IS LISTED IS REFUSED: {b}");
    w.db.drop_db().await;
}

/// The state of every tenant's provider connections: exactly these fields, whatever the row holds.
#[tokio::test]
async fn an_operator_reads_the_state_of_the_connections() {
    let Some(w) = world().await else { return };
    let s = w.open();
    w.db.exec(&format!(
        "INSERT INTO tenant_connections (tenant_id, id, kind, provider, state, settings, version, proven, last_failure, changed_by)
         VALUES ('{}', gen_random_uuid(), 'email', 'smtp', 'failing', '{{\"host\": \"mail.example.test\"}}', 7, true,          'connection.refused', gen_random_uuid())",
        w.tenant.0
    ))
    .await;
    let away = Uuid::new_v4();
    w.db.exec(&format!(
        "INSERT INTO tenants (id, name, environment, placement, database_key) VALUES ('{away}', 'away', 'test', 'own_database', 'away')"
    ))
    .await;
    let path = "/v1/platform/connections";
    let op = token("op-1", json!([OPERATORS]));
    let (st, b) = w.call(&s, "GET", path, Some(&op)).await;
    assert_eq!(st, 200, "{b}");
    let l = b["items"].as_array().unwrap();
    let mut t = l
        .iter()
        .find(|t| t["id"] == json!(w.tenant.0))
        .expect("the tenant")
        .clone();
    let c = &mut t["connections"][0];
    assert!(c["changed_at"].is_string());
    c["changed_at"] = J::Null;
    let want = json!({
        "id": w.tenant.0, "name": t["name"], "environment": t["environment"], "suspended_at": null, "reachable": true,
        "connections": [{
            "kind": "email", "provider": "smtp", "state": "failing", "last_failure": "connection.refused",
            "changed_at": null,
        }],
    });
    assert_eq!(t, want, "MORE THAN THE STATE of a connection");
    let down = l.iter().find(|t| t["id"] == json!(away));
    let want = json!({
        "id": away, "name": "away", "environment": "test", "suspended_at": null, "reachable": false,
        "connections": [],
    });
    assert_eq!(
        down,
        Some(&want),
        "A DATABASE THAT IS DOWN shown as reachable"
    );
    w.db.drop_db().await;
}

/// The numbers of the home page: exactly these, and no name.
#[tokio::test]
async fn an_operator_reads_the_overview() {
    let Some(w) = world().await else { return };
    let s = w.open();
    let op = token("op-1", json!([OPERATORS]));
    w.db.exec(
        "INSERT INTO tenants (id, name, environment, placement, database_key)
         VALUES (gen_random_uuid(), 'away', 'test', 'own_database', 'away')",
    )
    .await;
    let path = "/v1/platform/overview";
    let (st, before) = w.call(&s, "GET", path, Some(&op)).await;
    assert_eq!(st, 200, "{before}");
    let ask = format!("/v1/platform/tenants/{}/support", w.tenant.0);
    let body = json!({ "minutes": 10, "reason": "a wrong total" });
    let (st, b) = w.send(&s, "POST", &ask, Some(&op), body).await;
    assert_eq!(st, 201, "{b}");
    let (_, after) = w.call(&s, "GET", path, Some(&op)).await;
    let mut want = before.clone();
    want["support_live"] = json!(before["support_live"].as_i64().unwrap() + 1);
    assert_eq!(after, want);
    let shape = json!({
        "tenants_active": after["tenants_active"], "tenants_suspended": 0, "support_live": 1,
        "support_waiting": 0, "operator_requests_waiting": 0, "unreachable": 1,
    });
    assert_eq!(
        after["unreachable"], 1,
        "A TENANT NOT COUNTED and the page is not told"
    );
    assert_eq!(after, shape, "MORE THAN COUNTS in the overview");
    w.db.drop_db().await;
}

/// Platform values over HTTP: the list, a change with a reason, and taking it back.
#[tokio::test]
async fn an_operator_changes_a_platform_value() {
    let Some(w) = world().await else { return };
    let s = w.open();
    let op = token("op-1", json!([OPERATORS]));
    let path = "/v1/platform/values";
    let key = "bulk.max_items";
    let value = |b: &J| {
        let l = b["items"].as_array().unwrap();
        let i = l.iter().find(|i| i["key"] == json!(key)).unwrap();
        (i["value"].clone(), i["set"].clone())
    };
    let (st, b) = w.call(&s, "GET", path, Some(&op)).await;
    assert_eq!((st, &b["version"]), (200, &json!(0)), "{b}");
    let (default, set) = value(&b);
    assert_eq!(set, json!(false));
    let good = json!({ "version": 0, "values": { key: 2 }, "reason": "load" });
    let (st, b) = w.send(&s, "PATCH", path, Some(&op), good.clone()).await;
    assert_eq!((st, value(&b)), (200, (json!(2), json!(true))), "{b}");
    let (st, b) = w.send(&s, "PATCH", path, Some(&op), good.clone()).await;
    assert_eq!((st, &b["code"]), (409, &json!("record.stale")));
    for (field, v, want) in [
        ("version", json!("1"), "field.wrong_type"),
        ("values", json!([]), "field.wrong_type"),
        ("extra", json!(1), "field.unknown"),
        (
            "values",
            json!({ "kernel.list_limit_max": 100 }),
            "platform.value_read_at_start",
        ),
    ] {
        let mut bad = good.clone();
        bad[field] = v;
        let (st, b) = w.send(&s, "PATCH", path, Some(&op), bad).await;
        assert_eq!((st, &b["code"]), (422, &json!(want)), "{field}");
    }
    let undo = json!({ "version": 1, "values": { key: null }, "reason": "back" });
    let (st, b) = w.send(&s, "PATCH", path, Some(&op), undo).await;
    assert_eq!((st, value(&b)), (200, (default, json!(false))), "{b}");
    w.db.drop_db().await;
}

/// Support access over HTTP: asked, approved by another operator, used, seen and ended by the tenant's admin.
#[tokio::test]
async fn an_operator_reads_a_tenant_under_a_grant_its_admin_can_end() {
    let Some(w) = world().await else { return };
    w.db.exec(&format!(
        "INSERT INTO platform_operators (id, issuer, subject, email, role)
         VALUES ('{}', '{ISS}', 'op-2', 'op-2@example.test', 'support')",
        Uuid::new_v4()
    ))
    .await;
    let s = w.open();
    let (op, second) = (
        token("op-1", json!([OPERATORS])),
        token("op-2", json!([OPERATORS])),
    );
    let staff = token("staff-1", json!([TENANTS]));
    let base = format!("/v1/platform/tenants/{}/support", w.tenant.0);
    let ask = json!({ "minutes": 60, "reason": "a wrong total" });
    let (st, g) = w.send(&s, "POST", &base, Some(&op), ask.clone()).await;
    assert_eq!((st, &g["state"]), (201, &json!("waiting")), "{g}");
    let one = format!("{base}/{}", g["id"].as_str().unwrap());
    let members = format!("{one}/records/membership");
    let (st, b) = w.call(&s, "GET", &members, Some(&op)).await;
    assert_eq!((st, &b["code"]), (403, &json!("platform.no_grant")));
    let why = json!({ "reason": "checked" });
    let approve = format!("{one}/countersign");
    let (st, b) = w.send(&s, "POST", &approve, Some(&op), why.clone()).await;
    assert_eq!((st, &b["code"]), (403, &json!("platform.own_request")));
    let (st, b) = w
        .send(&s, "POST", &approve, Some(&second), why.clone())
        .await;
    assert_eq!((st, &b["state"]), (200, &json!("live")), "{b}");

    let (st, b) = w.call(&s, "GET", &members, Some(&op)).await;
    assert_eq!((st, &b["total"]), (200, &json!(1)), "{b}");
    let record = format!("{members}/{}", b["items"][0]["id"].as_str().unwrap());
    let (st, b) = w.call(&s, "GET", &record, Some(&op)).await;
    assert_eq!(st, 200, "{b}");
    let (st, _) = w.call(&s, "GET", &record, Some(&staff)).await;
    assert_eq!(st, 401, "a tenant's token on a support read");
    for (body, want) in [
        (json!({ "reason": "x" }), "field.missing"),
        (json!({ "minutes": "5", "reason": "x" }), "field.wrong_type"),
        (
            json!({ "minutes": 5, "reason": "x", "role": "manager" }),
            "field.unknown",
        ),
    ] {
        let (st, b) = w.send(&s, "POST", &base, Some(&op), body).await;
        assert_eq!((st, &b["code"]), (422, &json!(want)));
    }
    let (_, b) = w
        .call(&s, "GET", "/v1/platform/support", Some(&second))
        .await;
    assert_eq!(b["items"].as_array().unwrap().len(), 1);

    // The tenant's side.
    let (st, b) = w.call(&s, "GET", "/v1/support-grants", Some(&staff)).await;
    assert_eq!((st, &b["items"][0]["state"]), (200, &json!("live")), "{b}");
    let (_, log) = w.call(&s, "GET", "/v1/audit", Some(&staff)).await;
    let read = log["items"].as_array().unwrap();
    assert!(read.iter().any(|e| e["object"] == json!(record)), "{log}");
    let end = format!("/v1/support-grants/{}/end", g["id"].as_str().unwrap());
    let (st, b) = w.call(&s, "POST", &end, Some(&staff)).await;
    assert_eq!((st, &b["state"]), (200, &json!("revoked")), "{b}");
    let (st, b) = w.call(&s, "GET", &members, Some(&op)).await;
    assert_eq!((st, &b["code"]), (403, &json!("platform.no_grant")));
    w.db.drop_db().await;
}

/// A tenant's client diagnostics are read only under the operator's own live grant (owner decision O, 26 Dec), and each
/// read is in the tenant's log under its path.
#[tokio::test]
async fn an_operator_reads_a_tenants_diagnostics_only_under_a_grant() {
    let Some(w) = world().await else { return };
    w.db.exec(&format!(
        "INSERT INTO platform_operators (id, issuer, subject, email, role)
         VALUES ('{}', '{ISS}', 'op-2', 'op-2@example.test', 'support')",
        Uuid::new_v4()
    ))
    .await;
    let s = w.open();
    let (op, second) = (
        token("op-1", json!([OPERATORS])),
        token("op-2", json!([OPERATORS])),
    );
    let staff = token("staff-1", json!([TENANTS]));
    let report = |m: &str| json!({ "kind": "crash", "client": "web", "app_version": "1", "platform": "web", "message": m });
    for m in ["first", "second"] {
        let (st, b) = w
            .send(&s, "POST", "/v1/diagnostics", Some(&staff), report(m))
            .await;
        assert_eq!((st, &b["kept"]), (200, &json!(true)), "{b}");
    }
    let base = format!("/v1/platform/tenants/{}/support", w.tenant.0);
    let ask = json!({ "minutes": 60, "reason": "a crash on the planning screen" });
    let (_, g) = w.send(&s, "POST", &base, Some(&op), ask).await;
    let one = format!("{base}/{}", g["id"].as_str().unwrap());
    let read = format!("{one}/diagnostics");
    let (st, b) = w.call(&s, "GET", &read, Some(&op)).await;
    assert_eq!(
        (st, &b["code"]),
        (403, &json!("platform.no_grant")),
        "DIAGNOSTICS: A GRANT THAT WAITS OPENS THEM"
    );
    let why = json!({ "reason": "checked" });
    let (st, b) = w
        .send(
            &s,
            "POST",
            &format!("{one}/countersign"),
            Some(&second),
            why,
        )
        .await;
    assert_eq!((st, &b["state"]), (200, &json!("live")), "{b}");

    let (st, b) = w.call(&s, "GET", &read, Some(&op)).await;
    assert_eq!(st, 200, "{b}");
    // Newest hour first; within one hour, no order is promised.
    let mut kept: Vec<String> = (b["items"].as_array().unwrap().iter())
        .map(|r| r["message"].as_str().unwrap().to_string())
        .collect();
    kept.sort();
    assert_eq!(kept, ["first", "second"], "{b}");
    assert_eq!(
        b.get("next"),
        Some(&J::Null),
        "DIAGNOSTICS: THE ANSWER SAYS NEXT, {b}"
    );
    assert_eq!(b["more"], json!(false), "{b}");
    // Page by page: `next` comes in the answer and `after` reaches the kernel.
    let (st, b) = w
        .call(&s, "GET", &format!("{read}?limit=1"), Some(&op))
        .await;
    assert_eq!((st, &b["more"]), (200, &json!(true)), "{b}");
    let next = b["next"]
        .as_str()
        .expect("DIAGNOSTICS: NEXT PAST THE LIMIT")
        .to_string();
    let first = b["items"][0]["message"].clone();
    let (st, b) = w
        .call(
            &s,
            "GET",
            &format!("{read}?limit=1&after={next}"),
            Some(&op),
        )
        .await;
    assert_eq!(st, 200, "{b}");
    let rest: Vec<&J> = b["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["message"])
        .collect();
    assert_eq!(rest.len(), 1, "{b}");
    assert_ne!(
        rest[0], &first,
        "DIAGNOSTICS: AFTER READS ON PAST THE PAGE, {b}"
    );
    assert_eq!((&b["more"], &b["next"]), (&json!(false), &J::Null), "{b}");
    let (st, b) = w.call(&s, "GET", &read, Some(&second)).await;
    assert_eq!(
        (st, &b["code"]),
        (403, &json!("platform.no_grant")),
        "DIAGNOSTICS: ANOTHER OPERATOR'S GRANT OPENS THEM"
    );
    let (st, _) = w.call(&s, "GET", &read, Some(&staff)).await;
    assert_eq!(st, 401, "a tenant's token on a support read");
    for (q, code, field) in [
        ("kind=nope", "diagnostics.invalid", "kind"),
        ("since=yesterday", "diagnostics.invalid", "since"),
        ("type=call", "field.unknown", "type"),
        ("limit=abc", "field.wrong_type", "limit"),
        ("limit=-1", "field.wrong_type", "limit"),
        ("after=nope", "field.wrong_type", "after"),
    ] {
        let (st, b) = w.call(&s, "GET", &format!("{read}?{q}"), Some(&op)).await;
        assert_eq!(
            (st, &b["code"], &b["params"]["field"]),
            (422, &json!(code), &json!(field)),
            "DIAGNOSTICS: A MISTYPED PARAMETER IS REFUSED: {b}"
        );
    }

    // The tenant's admin sees the read under its path, and ends the grant.
    let (_, log) = w.call(&s, "GET", "/v1/audit", Some(&staff)).await;
    let reads = log["items"].as_array().unwrap();
    assert!(
        reads
            .iter()
            .any(|e| e["action"] == json!("support.read") && e["object"] == json!(read)),
        "DIAGNOSTICS: A SUPPORT READ IS LOGGED UNDER ITS PATH: {log}"
    );
    let end = format!("/v1/support-grants/{}/end", g["id"].as_str().unwrap());
    let (st, _) = w.call(&s, "POST", &end, Some(&staff)).await;
    assert_eq!(st, 200);
    let (st, b) = w.call(&s, "GET", &read, Some(&op)).await;
    assert_eq!((st, &b["code"]), (403, &json!("platform.no_grant")));
    w.db.drop_db().await;
}

/// Operators are held to the platform's edge limits; the tenants' requests are counted apart.
#[tokio::test]
async fn an_operator_is_rate_limited_apart_from_the_tenants() {
    let Some(w) = world().await else { return };
    let s = w.state(sign_in(&w.base).with_operators(OPERATORS).unwrap(), |k| {
        k.with_platform_setting("edge.read_burst", json!(2))
            .unwrap()
            .with_platform_setting("edge.read_per_minute", json!(1))
            .unwrap()
    });
    let t = token("op-1", json!([OPERATORS]));
    for _ in 0..2 {
        assert_eq!(w.call(&s, "GET", "/v1/platform/me", Some(&t)).await.0, 200);
    }
    let (st, b) = w.call(&s, "GET", "/v1/platform/me", Some(&t)).await;
    assert_eq!(
        (st, &b["code"]),
        (429, &json!("edge.rate_limited")),
        "OPERATOR REQUESTS NOT LIMITED"
    );
    let staff = token("staff-1", json!([TENANTS]));
    assert_eq!(w.call(&s, "GET", "/v1/settings", Some(&staff)).await.0, 200);
    w.db.drop_db().await;
}

/// Invited by one admin, confirmed by another, joined with the invited person's own operator token; then removed.
#[tokio::test]
async fn an_operator_is_invited_joins_and_is_removed_over_http() {
    let Some(w) = world().await else { return };
    let s = w.open();
    w.db.exec(&format!(
        "INSERT INTO platform_operators (id, issuer, subject, email, role)
           VALUES (gen_random_uuid(), '{ISS}', 'op-2', 'op-2@example.test', 'platform_admin')"
    ))
    .await;
    let (one, two) = (
        token("op-1", json!([OPERATORS])),
        token("op-2", json!([OPERATORS])),
    );
    let all = "/v1/platform/operator-requests";
    let ask = |email: &str| json!({ "email": email, "role": "support", "reason": "joins us" });
    let why = json!({ "reason": "known to me" });
    for (body, want) in [
        (
            json!({ "email": "a@example.test", "role": "support" }),
            "field.missing",
        ),
        (
            json!({ "email": "a@example.test", "role": "support", "reason": "r", "x": 1 }),
            "field.unknown",
        ),
        (
            json!({ "email": 1, "role": "support", "reason": "r" }),
            "field.wrong_type",
        ),
        (
            json!({ "operator": "nobody", "reason": "r" }),
            "platform.unknown_operator",
        ),
    ] {
        let (_, b) = w.send(&s, "POST", all, Some(&one), body).await;
        assert_eq!(b["code"], want, "{b}");
    }
    let mut ids = vec![];
    for email in ["new@example.test", "unverified@example.test"] {
        let (st, q) = w.send(&s, "POST", all, Some(&one), ask(email)).await;
        assert_eq!(
            (st, &q["state"], &q["kind"]),
            (201, &json!("waiting"), &json!("add")),
            "{q}"
        );
        let id = q["id"].as_str().unwrap().to_string();
        let path = format!("{all}/{id}/countersign");
        let (st, b) = w.send(&s, "POST", &path, Some(&one), why.clone()).await;
        assert_eq!((st, &b["code"]), (403, &json!("platform.own_request")));
        let (st, b) = w.send(&s, "POST", &path, Some(&two), why.clone()).await;
        assert_eq!((st, &b["state"]), (200, &json!("live")), "{b}");
        ids.push(id);
    }
    let join = |id: &str| format!("{all}/{id}/join");
    for (sub, id, what) in [
        ("other", &ids[0], "another person"),
        (
            "unverified",
            &ids[1],
            "an address the provider did not verify",
        ),
        ("new", &"no-id".to_string(), "an id that is none"),
    ] {
        let t = token(sub, json!([OPERATORS]));
        let (st, b) = w.call(&s, "POST", &join(id), Some(&t)).await;
        assert_eq!(
            (st, &b["code"]),
            (403, &json!("platform.no_invitation")),
            "JOINED: {what}"
        );
    }
    let new = token("new", json!([OPERATORS]));
    let (st, me) = w.call(&s, "POST", &join(&ids[0]), Some(&new)).await;
    assert_eq!((st, &me["role"]), (200, &json!("support")), "{me}");
    assert_eq!(
        w.call(&s, "GET", "/v1/platform/me", Some(&new)).await.0,
        200
    );

    let end = format!("{all}/{}/end", ids[1]);
    let (st, b) = w.send(&s, "POST", &end, Some(&one), why.clone()).await;
    assert_eq!((st, &b["state"]), (200, &json!("revoked")), "{b}");
    let gone = json!({ "operator": me["id"], "reason": "left" });
    let (st, b) = w.send(&s, "POST", all, Some(&one), gone).await;
    assert_eq!(
        (st, &b["state"], &b["kind"]),
        (201, &json!("used"), &json!("remove")),
        "{b}"
    );
    let (st, b) = w.call(&s, "GET", "/v1/platform/me", Some(&new)).await;
    assert_eq!((st, &b["code"]), (403, &json!("platform.not_operator")));
    let (st, l) = w.call(&s, "GET", all, Some(&two)).await;
    assert_eq!(
        (st, l["items"].as_array().map(Vec::len)),
        (200, Some(3)),
        "{l}"
    );
    w.db.drop_db().await;
}

/// Joining is asked by people who are no operators yet: their attempts are limited like a tenant's redeem.
#[tokio::test]
async fn joining_is_limited_per_subject() {
    let Some(w) = world().await else { return };
    let s = w.open();
    let t = token("guesser", json!([OPERATORS]));
    let path = format!("/v1/platform/operator-requests/{}/join", Uuid::new_v4());
    let mut last = 0;
    for _ in 0..51 {
        last = w.call(&s, "POST", &path, Some(&t)).await.0;
    }
    assert_eq!(last, 429, "JOIN ATTEMPTS NOT LIMITED");
    w.db.drop_db().await;
}

#[test]
fn equal_operator_and_tenant_audiences_stop_start_up() {
    let s = || sign_in("http://127.0.0.1:9");
    assert!(s().with_operators(OPERATORS).is_ok());
    for same in [TENANTS.to_string(), format!(" {TENANTS} ")] {
        let e = s().with_operators(&same).err();
        assert!(
            e.is_some_and(|e| e.contains("AP_OIDC_OPERATOR_AUDIENCE equals")),
            "EQUAL AUDIENCES ACCEPTED: {same:?}"
        );
    }
    assert!(s().with_operators("  ").is_err(), "a blank audience");
}

/// The same check on the server process: the api role reads both variables and stops before it listens.
#[test]
fn the_api_role_does_not_start_with_equal_audiences() {
    use std::io::{BufRead, BufReader};
    let first = |operators: &str| -> String {
        let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_server"))
            .env("AP_ROLE", "api")
            .env("LISTEN", "127.0.0.1:0")
            .env("AP_ORIGIN_HEADER", "x-edge-origin")
            .env(
                "AP_ORIGIN_SECRET",
                "test-only-origin-secret-0123456789abcdef",
            )
            .env("AP_CLIENT_ADDRESS_HEADER", "cf-connecting-ip")
            // Nothing listens there: start-up reaches the listener without a database.
            .env("DATABASE_URL", "postgres://u:p@127.0.0.1:9/none")
            .env("AP_OIDC_ISSUER", ISS)
            .env("AP_OIDC_AUDIENCE", TENANTS)
            .env("AP_OIDC_OPERATOR_AUDIENCE", operators)
            .env("AP_OIDC_JWKS_URL", "http://127.0.0.1:9/keys")
            .env("AP_OIDC_USERINFO_URL", "http://127.0.0.1:9/userinfo")
            .env_remove("AP_PACKS_PATH")
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        // It either listens or says why not, and stops: the first of the two ends the read.
        let line = BufReader::new(child.stderr.take().unwrap())
            .lines()
            .map_while(Result::ok)
            .find(|l| l.contains("listening on") || l.contains("AP_OIDC_OPERATOR_AUDIENCE"));
        let _ = child.kill();
        let _ = child.wait();
        line.unwrap_or_default()
    };
    assert!(first(OPERATORS).contains("listening on"));
    let said = first(TENANTS);
    assert!(
        said.contains("AP_OIDC_OPERATOR_AUDIENCE equals"),
        "THE API STARTED with equal audiences: {said:?}"
    );
}

/// A copy of `from` at `to`, every file.
fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let t = to.join(e.file_name());
        if e.path().is_dir() {
            copy_dir(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), t).unwrap();
        }
    }
}

/// The packs route (row bo-packs-versions): the loaded packs with their digest and the contract version, the
/// candidates, and the dry run of a candidate on one tenant's own stored values, writing nothing.
#[tokio::test]
async fn an_operator_reads_the_packs_and_dry_runs_a_candidate_on_one_tenant() {
    let Some(w) = world().await else { return };
    let op = token("op-1", json!([OPERATORS]));
    let staff = token("staff-1", json!([TENANTS]));
    let of = |t: &str| format!("/v1/platform/packs/tutoring/dry-run?tenant={t}");

    // No candidate path: the list says so, and there is nothing to dry run.
    let loaded = manifest::load_packs(None).unwrap();
    let plain = w.state(sign_in(&w.base).with_operators(OPERATORS).unwrap(), |k| {
        k.with_packs(loaded.clone(), None)
    });
    let (st, l) = w.call(&plain, "GET", "/v1/platform/packs", Some(&op)).await;
    assert_eq!(st, 200, "{l}");
    assert_eq!(
        (
            &l["items"][0]["id"],
            &l["items"][0]["origin"],
            &l["items"][0]["digest"],
            &l["candidates"]
        ),
        (
            &json!("tutoring"),
            &json!("built-in"),
            &json!(loaded[0].digest),
            &J::Null
        )
    );
    assert!(l["contract"].as_u64().unwrap_or(0) > 0, "{l}");
    let (st, b) = w
        .call(&plain, "GET", &of(&w.tenant.0.to_string()), Some(&op))
        .await;
    assert_eq!(
        (st, &b["code"]),
        (404, &json!("platform.no_candidates")),
        "{b}"
    );

    // The next version of tutoring changes one pack value.
    let dir = std::env::temp_dir().join(format!("packs-route-{}", Uuid::new_v4()));
    let next = dir.join("tutoring");
    copy_dir(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/tutoring"),
        &next,
    );
    let cfg = next.join("config.yaml");
    let text = std::fs::read_to_string(&cfg).unwrap();
    assert!(text.contains("occurrence.late_alert_minutes: 5"));
    std::fs::write(
        &cfg,
        text.replace(
            "occurrence.late_alert_minutes: 5",
            "occurrence.late_alert_minutes: 9",
        ),
    )
    .unwrap();
    // ...and drops one flow, which the tenant's open draft pauses below.
    let flows = next.join("automations.yaml");
    let text = std::fs::read_to_string(&flows).unwrap();
    let (from, to) = (
        text.find("  # A cancellation asked for").unwrap(),
        text.find("  # Working days at 18:00").unwrap(),
    );
    std::fs::write(&flows, format!("{}{}", &text[..from], &text[to..])).unwrap();
    // ...and shows no birth date on a learner, which the tenant's live overlay hides below.
    let page = next.join("ui/pages/learners.yaml");
    let text = std::fs::read_to_string(&page).unwrap();
    let detail = "fields: [first_name, last_name, level, mode, email, birth_date, notes]";
    assert!(text.contains(detail));
    std::fs::write(
        &page,
        text.replace(
            detail,
            "fields: [first_name, last_name, level, mode, email, notes]",
        ),
    )
    .unwrap();
    // ...and a policy of its own whose residual the translator cannot read (rev8 #731).
    std::fs::write(
        next.join("access/policies.d/next.cedar"),
        "permit (principal in Role::\"parent\", action == Action::\"view\", resource is Occurrence)\n    when { resource.tenant == principal.tenant && resource.mode like \"a*\" };\n",
    )
    .unwrap();
    let candidates = manifest::load_candidates(Some(next.as_os_str()), &loaded)
        .unwrap_or_else(|e| panic!("{e}"));
    let _ = std::fs::remove_dir_all(&dir);
    let s = w.state(sign_in(&w.base).with_operators(OPERATORS).unwrap(), |k| {
        k.with_packs(loaded.clone(), candidates)
    });
    let (st, l) = w.call(&s, "GET", "/v1/platform/packs", Some(&op)).await;
    assert_eq!(st, 200, "{l}");
    let c = &l["candidates"][0];
    assert_eq!(
        (&c["id"], &c["origin"]),
        (&json!("tutoring"), &json!("tutoring"))
    );
    assert_ne!(
        c["digest"], l["items"][0]["digest"],
        "A CHANGED PACK KEPT ITS DIGEST"
    );
    assert!(
        !l.to_string().contains(&dir.display().to_string()),
        "A SERVER PATH SHOWN: {l}"
    );

    let changed = |b: &J| {
        b["findings"].as_array().unwrap().iter().any(|f| {
            f["kind"] == json!("default_changed")
                && f["code"] == json!("upgrade.default_changed")
                && f["params"]["key"] == json!("occurrence.late_alert_minutes")
        })
    };
    let (_, before) = w.call(&s, "GET", "/v1/settings", Some(&staff)).await;
    let audit = format!("/v1/platform/audit?tenant={}", w.tenant.0);
    let (_, log_before) = w.call(&s, "GET", &audit, Some(&op)).await;
    let (st, b) = w
        .call(&s, "GET", &of(&w.tenant.0.to_string()), Some(&op))
        .await;
    assert_eq!(st, 200, "{b}");
    assert_eq!(
        (&b["pack"], &b["tenant"]),
        (&json!("tutoring"), &json!(w.tenant.0))
    );
    assert_eq!(b["candidate"]["digest"], c["digest"]);
    assert!(
        changed(&b),
        "THE TENANT GETS THE NEW PACK VALUE, NOT REPORTED: {b}"
    );
    let own = b["findings"].as_array().unwrap().iter().any(|f| {
        f["kind"] == json!("access_refused") && f["code"] == json!("upgrade.pack_access_refused")
    });
    assert!(own, "THE CANDIDATE'S OWN POLICIES WERE NOT CHECKED: {b}");
    // The run wrote nothing: the tenant's settings and the log are as before.
    let (_, after) = w.call(&s, "GET", "/v1/settings", Some(&staff)).await;
    assert_eq!(after, before, "A DRY RUN CHANGED THE SETTINGS");
    let (_, log_after) = w.call(&s, "GET", &audit, Some(&op)).await;
    assert_eq!(log_after, log_before);

    // Read from this tenant's open draft: a flow it pauses there is gone from the candidate.
    let (st, d) = w
        .send(&s, "PUT", "/v1/settings/draft", Some(&staff),
            json!({ "base_version": before["version"], "changes": { "automations.paused": ["requested_cancellation"] } }))
        .await;
    assert_eq!(st, 200, "{d}");
    let (st, b) = w
        .call(&s, "GET", &of(&w.tenant.0.to_string()), Some(&op))
        .await;
    assert_eq!(st, 200, "{b}");
    let drafted = b["findings"].as_array().unwrap().iter().any(|f| {
        f["kind"] == json!("refused")
            && f["params"]["key"] == json!("automations.paused")
            && f["params"]["level"] == json!("unpublished")
    });
    assert!(drafted, "THE DRY RUN DID NOT READ THE TENANT'S DRAFT: {b}");

    // Read from this tenant's own values: one that sets the key keeps its value, so the change is not theirs.
    let (st, p) = w
        .send(&s, "PATCH", "/v1/settings", Some(&staff),
            json!({ "version": before["version"], "values": { "occurrence.late_alert_minutes": 30 }, "reason": "ours" }))
        .await;
    assert_eq!(st, 200, "{p}");
    let (st, b) = w
        .call(&s, "GET", &of(&w.tenant.0.to_string()), Some(&op))
        .await;
    assert_eq!(st, 200, "{b}");
    assert!(
        !changed(&b),
        "THE DRY RUN DID NOT READ THE TENANT'S OWN VALUE: {b}"
    );

    // Read from this tenant's live overlay: a field it hides that the candidate drops makes that line stale.
    let stale = |b: &J| -> Vec<J> {
        b["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["code"] == json!("upgrade.overlay_stale"))
            .cloned()
            .collect()
    };
    assert_eq!(stale(&b), Vec::<J>::new(), "{b}");
    let draft = json!({ "version": 0, "draft": { "format": "screen-overlays/1",
        "nodes": [{ "page": "page.learners", "node": "detail", "hide_fields": ["birth_date"] }] } });
    let (st, d) = w
        .send(&s, "PUT", "/v1/screen-overlays/draft", Some(&staff), draft)
        .await;
    assert_eq!(st, 200, "{d}");
    let (st, d) = w
        .send(
            &s,
            "POST",
            "/v1/screen-overlays/publish",
            Some(&staff),
            json!({ "version": d["version"], "reason": "no birth date" }),
        )
        .await;
    assert_eq!(st, 200, "{d}");
    let (st, b) = w
        .call(&s, "GET", &of(&w.tenant.0.to_string()), Some(&op))
        .await;
    assert_eq!(st, 200, "{b}");
    assert_eq!(
        stale(&b),
        vec![json!({ "kind": "stale", "code": "upgrade.overlay_stale",
            "params": { "path": "nodes.0.hide_fields.0" } })],
        "THE DRY RUN DID NOT READ THE TENANT'S LIVE OVERLAY: {b}"
    );

    for (path, want) in [
        (
            format!("/v1/platform/packs/nope/dry-run?tenant={}", w.tenant.0),
            (404, "platform.unknown_pack"),
        ),
        (
            of(&Uuid::new_v4().to_string()),
            (404, "platform.unknown_tenant"),
        ),
        (
            "/v1/platform/packs/tutoring/dry-run".to_string(),
            (422, "field.missing"),
        ),
        (of("not-a-uuid"), (422, "field.wrong_type")),
        (
            format!("{}&x=1", of(&w.tenant.0.to_string())),
            (422, "field.unknown"),
        ),
    ] {
        let (st, b) = w.call(&s, "GET", &path, Some(&op)).await;
        assert_eq!(
            (st, b["code"].as_str().unwrap_or("")),
            want,
            "REFUSAL {} MISSING for {path}: {b}",
            want.1
        );
    }

    // An external pack is loaded and validated, but no tenant runs it: its candidate is not dry-run on one.
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/packs/facilities");
    let ext = manifest::load_packs(Some(fixture.as_os_str())).unwrap_or_else(|e| panic!("{e}"));
    let dir = std::env::temp_dir().join(format!("packs-route-{}", Uuid::new_v4()));
    let next = dir.join("facilities");
    copy_dir(&fixture, &next);
    let candidates =
        manifest::load_candidates(Some(next.as_os_str()), &ext).unwrap_or_else(|e| panic!("{e}"));
    let _ = std::fs::remove_dir_all(&dir);
    let s = w.state(sign_in(&w.base).with_operators(OPERATORS).unwrap(), |k| {
        k.with_packs(ext, candidates)
    });
    let path = format!(
        "/v1/platform/packs/facilities/dry-run?tenant={}",
        w.tenant.0
    );
    let (st, b) = w.call(&s, "GET", &path, Some(&op)).await;
    assert_eq!(
        (st, b["code"].as_str().unwrap_or("")),
        (409, "platform.pack_not_run"),
        "AN EXTERNAL PACK NO TENANT RUNS WAS DRY-RUN ON A TENANT: {b}"
    );
    w.db.drop_db().await;
}
