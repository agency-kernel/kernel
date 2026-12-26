//! ADR 045 over HTTP on a real database: `/v1/me/devices`, the signed-in person's own push devices. A device is the
//! caller's only: a person named in the body is refused, another person's list holds none of mine, another tenant's
//! nothing; no answer holds a token; acting for someone is refused.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, Record, Records, RequestCtx, TenantId, Uuid, Value};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

struct W {
    db: TestDb,
    s: Shared,
    tenant: TenantId,
    site: Uuid,
    admin: Uuid,
    me: Uuid,
    colleague: Uuid,
    /// A person of another agency.
    other: Uuid,
    other_tenant: TenantId,
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org(tenant, &[(net, None), (site, Some(net))]).await;
    let (admin, me, colleague) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.bootstrap_member(tenant, ActorId(admin), net, "coordinator", &[net])
        .await;
    for c in [me, colleague] {
        db.bootstrap_member(tenant, ActorId(c), site, "coordinator", &[site])
            .await;
    }
    let other_tenant = TenantId(Uuid::new_v4());
    db.add_tenant(other_tenant, true).await;
    let (other_site, other) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org(other_tenant, &[(other_site, None)]).await;
    db.bootstrap_member(other_tenant, ActorId(other), other_site, "manager", &[])
        .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let m = manifest::tutoring();
    let s = Arc::new(AppState {
        kernel: Arc::new(db.kernel(clock.clone()).with_manifest(m)),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: m,
        occurrence_blueprint: Arc::new(m.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    Some(W {
        db,
        s,
        tenant,
        site,
        admin,
        me,
        colleague,
        other,
        other_tenant,
    })
}

impl W {
    async fn call(
        &self,
        method: &str,
        path: &str,
        who: Uuid,
        acting_for: Option<Uuid>,
        body: Option<J>,
    ) -> (StatusCode, J) {
        let t = if who == self.other {
            self.other_tenant
        } else {
            self.tenant
        };
        let tok = self.s.auth.issue(t, ActorId(who), 3600).unwrap();
        let mut b = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {tok}"));
        if let Some(s) = acting_for {
            b = b.header("x-acting-for", s.to_string());
        }
        let req = match body {
            None => b.body(Body::empty()).unwrap(),
            Some(j) => b
                .header("content-type", "application/json")
                .body(Body::from(j.to_string()))
                .unwrap(),
        };
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    async fn put(&self, who: Uuid, device: Uuid, body: J) -> (StatusCode, J) {
        let path = format!("/v1/me/devices/{device}");
        self.call("PUT", &path, who, None, Some(body)).await
    }

    async fn list(&self, who: Uuid) -> J {
        let (st, j) = self.call("GET", "/v1/me/devices", who, None, None).await;
        assert_eq!(st, StatusCode::OK, "GET: {j}");
        j
    }

    async fn done(self) {
        let W { db, s, .. } = self;
        drop(s);
        db.drop_db().await;
    }
}

/// My devices are mine: the body cannot name another person, another person's list and another tenant's hold none of
/// mine, and no answer holds the token.
#[tokio::test]
async fn devices_are_the_callers_own() {
    let Some(w) = world().await else { return };
    let phone = Uuid::new_v4();
    let (st, j) = w
        .put(
            w.me,
            phone,
            json!({ "token": "secret-token-1", "platform": "ios" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(j[0]["device"], json!(phone));
    assert_eq!(j[0]["platform"], "ios");
    assert!(
        !j.to_string().contains("secret-token-1"),
        "a token in the answer: {j}"
    );
    assert!(!w.list(w.me).await.to_string().contains("secret-token-1"));

    // A person named in the body is not a field of a registration.
    let body = json!({ "token": "t2", "platform": "web", "party_id": w.colleague });
    let (st, j) = w.put(w.me, Uuid::new_v4(), body).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("field.wrong_type")),
        "{j}"
    );
    assert_eq!(w.list(w.me).await.as_array().unwrap().len(), 1);

    assert_eq!(
        w.list(w.colleague).await,
        json!([]),
        "a colleague lists my device"
    );
    assert_eq!(
        w.list(w.other).await,
        json!([]),
        "another tenant lists my device"
    );
    // The other tenant's person registers the same device id: their own row, in their tenant.
    let (st, _) = w
        .put(
            w.other,
            phone,
            json!({ "token": "secret-token-1", "platform": "web" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        w.list(w.me).await[0]["platform"],
        "ios",
        "the other tenant moved my device"
    );

    // A colleague's DELETE of my device id removes nothing of mine.
    let path = format!("/v1/me/devices/{phone}");
    let (st, j) = w.call("DELETE", &path, w.colleague, None, None).await;
    assert_eq!((st, j), (StatusCode::OK, json!([])));
    assert_eq!(w.list(w.me).await.as_array().unwrap().len(), 1);
    let (st, j) = w.call("DELETE", &path, w.me, None, None).await;
    assert_eq!((st, j), (StatusCode::OK, json!([])));
    w.done().await;
}

/// Nobody lists or registers devices while acting for someone.
#[tokio::test]
async fn nobody_registers_a_device_while_acting_for_someone() {
    let Some(w) = world().await else { return };
    w.s.kernel
        .create(
            &RequestCtx::user(w.tenant, ActorId(w.admin)),
            "delegations",
            Record::from([
                ("actor_id".to_string(), Value::Uuid(w.colleague)),
                ("subject_id".to_string(), Value::Uuid(w.me)),
                ("org_unit_id".to_string(), Value::Uuid(w.site)),
                ("until".to_string(), Value::Null),
            ]),
        )
        .await
        .expect("delegation");
    let path = format!("/v1/me/devices/{}", Uuid::new_v4());
    let body = json!({ "token": "t", "platform": "web" });
    for (method, path, body) in [
        ("GET", "/v1/me/devices", None),
        ("PUT", path.as_str(), Some(body)),
        ("DELETE", path.as_str(), None),
    ] {
        let (st, j) = w.call(method, path, w.colleague, Some(w.me), body).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (StatusCode::FORBIDDEN, Some("access.forbidden")),
            "{method} acting for me: {j}"
        );
    }
    assert_eq!(w.db.count(w.tenant, "contact_points").await, 0);
    w.done().await;
}

/// A caller who is not signed in hears 401 before anything about the request: a malformed body, no content type, a
/// bad device id. Signed in, the same requests are 422 `field.wrong_type`.
#[tokio::test]
async fn a_caller_not_signed_in_hears_401_first() {
    let Some(w) = world().await else { return };
    let good = format!("/v1/me/devices/{}", Uuid::new_v4());
    let cases: [(&str, &str, Option<&str>, &str); 6] = [
        ("GET", "/v1/me/devices", None, ""),
        ("PUT", good.as_str(), Some("application/json"), "{not json"),
        (
            "PUT",
            good.as_str(),
            None,
            r#"{"token":"t","platform":"web"}"#,
        ),
        (
            "PUT",
            "/v1/me/devices/not-a-uuid",
            Some("application/json"),
            r#"{"token":"t","platform":"web"}"#,
        ),
        ("DELETE", good.as_str(), None, ""),
        ("DELETE", "/v1/me/devices/not-a-uuid", None, ""),
    ];
    for (method, path, ctype, body) in cases {
        for auth in [None, Some("Bearer not-a-valid-token")] {
            let mut b = Request::builder().method(method).uri(path);
            if let Some(a) = auth {
                b = b.header("authorization", a);
            }
            if let Some(c) = ctype {
                b = b.header("content-type", c);
            }
            let resp = app(w.s.clone())
                .oneshot(b.body(Body::from(body.to_string())).unwrap())
                .await
                .unwrap();
            assert_eq!(
                resp.status(),
                StatusCode::UNAUTHORIZED,
                "{method} {path} {ctype:?} {body:?} with {auth:?}"
            );
        }
    }
    // Signed in, each malformed request names what is wrong.
    for (method, path, body, field) in [
        ("PUT", good.as_str(), Some(json!("{not json")), "body"),
        (
            "PUT",
            "/v1/me/devices/not-a-uuid",
            Some(json!({"token": "t", "platform": "web"})),
            "device",
        ),
        ("DELETE", "/v1/me/devices/not-a-uuid", None, "device"),
    ] {
        let (st, j) = w.call(method, path, w.me, None, body).await;
        assert_eq!(
            (st, j["code"].as_str(), j["params"]["field"].as_str()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Some("field.wrong_type"),
                Some(field)
            ),
            "{method} {path}: {j}"
        );
    }
    w.done().await;
}

/// Firebase is not on offer yet; what it declares (kind `push`, its setting and secret key, two hosts) is what the
/// core pack knows, beside the simulator that is.
#[tokio::test]
async fn the_core_pack_takes_the_firebase_declaration() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let k = db
        .kernel(Arc::new(SystemClock))
        .with_manifest(manifest::tutoring())
        .with_providers(vec![
            adapter_channels::push::simulator::DECLARATION,
            adapter_push_http::DECLARATION,
        ]);
    assert!(k.is_ok(), "{:?}", k.err());
}
