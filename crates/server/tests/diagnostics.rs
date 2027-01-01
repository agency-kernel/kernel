//! `POST /v1/diagnostics` (k-client-diagnostics): every member's app sends crash reports and failed calls to its own
//! agency only (Cedar `create` on `Diagnostics`); a report outside the schema is refused at its field; nothing is kept
//! where the agency turned diagnostics off.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, app};
use tower::ServiceExt;

struct W {
    db: TestDb,
    s: Arc<AppState>,
}

impl W {
    async fn call(&self, method: &str, path: &str, tok: &str, body: Option<J>) -> (u16, J) {
        let b = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {tok}"));
        let req = match body {
            Some(j) => b
                .header("content-type", "application/json")
                .body(Body::from(j.to_string()))
                .unwrap(),
            None => b.body(Body::empty()).unwrap(),
        };
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status().as_u16();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    /// A tenant with a coordinator (the pack's admin role), a tutor and a parent: its id and their tokens.
    async fn tenant(&self) -> (TenantId, [String; 3]) {
        let tenant = TenantId(Uuid::new_v4());
        self.db.add_tenant(tenant, true).await;
        let net = Uuid::new_v4();
        self.db
            .add_org_named(tenant, &[(net, None, "Network")])
            .await;
        let mut toks = vec![];
        for (role, scope) in [
            ("coordinator", vec![net]),
            ("tutor", vec![]),
            ("parent", vec![]),
        ] {
            let a = ActorId(Uuid::new_v4());
            if role == "coordinator" {
                // The admin role (`admin.roles`) is the manager: the admin holds it beside the coordinator role.
                self.db.bootstrap_admin(tenant, a, net, &scope).await;
            } else {
                self.db.bootstrap_member(tenant, a, net, role, &scope).await;
            }
            toks.push(self.s.auth.issue(tenant, a, 3600).unwrap());
        }
        (tenant, toks.try_into().unwrap())
    }
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let man = manifest::tutoring();
    let s = Arc::new(AppState {
        kernel: Arc::new(db.kernel(clock.clone()).with_manifest(man)),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    Some(W { db, s })
}

const PATH: &str = "/v1/diagnostics";

fn crash() -> J {
    json!({ "kind": "crash", "client": "native", "app_version": "1.4.2", "platform": "android 15",
            "message": "no user ada@example.test" })
}

#[tokio::test]
async fn every_members_app_reports_to_its_own_agency_only() {
    let Some(w) = world().await else { return };
    let (a, [admin, tutor, parent]) = w.tenant().await;
    let (b, _) = w.tenant().await;
    for tok in [&admin, &tutor, &parent] {
        let (st, d) = w.call("POST", PATH, tok, Some(crash())).await;
        assert_eq!(
            (st, &d),
            (200, &json!({ "kept": true })),
            "DIAGNOSTICS: EVERY MEMBER SENDS: {d}"
        );
    }
    assert_eq!(w.db.count(a, "client_diagnostics").await, 3);
    assert_eq!(
        w.db.count(b, "client_diagnostics").await,
        0,
        "a report reached another agency"
    );
    let mut bad = crash();
    bad["email"] = json!("ada@example.test");
    let (st, d) = w.call("POST", PATH, &tutor, Some(bad)).await;
    assert_eq!(
        (st, &d["code"], &d["params"]["field"]),
        (422, &json!("diagnostics.invalid"), &json!("email"))
    );
    let (st, _) = w.call("POST", PATH, "not-a-token", Some(crash())).await;
    assert_eq!(st, 401);
    assert_eq!(w.db.count(a, "client_diagnostics").await, 3);
}

#[tokio::test]
async fn an_agency_that_turns_diagnostics_off_keeps_none() {
    let Some(w) = world().await else { return };
    let (a, [admin, tutor, _]) = w.tenant().await;
    let (_, d) = w.call("GET", "/v1/settings", &admin, None).await;
    let off = json!({ "version": d["version"], "values": { "diagnostics.enabled": false } });
    let (st, d) = w.call("PATCH", "/v1/settings", &admin, Some(off)).await;
    assert_eq!(st, 200, "{d}");
    let (st, d) = w.call("POST", PATH, &tutor, Some(crash())).await;
    assert_eq!((st, &d), (200, &json!({ "kept": false })), "{d}");
    assert_eq!(
        w.db.count(a, "client_diagnostics").await,
        0,
        "kept where the agency turned diagnostics off"
    );
}
