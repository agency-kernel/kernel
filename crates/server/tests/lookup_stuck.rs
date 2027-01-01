//! A lookup whose service never answers (ADR 035 decision 9): the form gets its answer in time, empty. A test binary of
//! its own: the service is set once per process.
#![cfg(feature = "testkit")]

use std::collections::BTreeMap;
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

/// `tutor`, `parent` and `child` are at the site, `manager` and the coordinator who changes settings on the network;
/// `other` manages another agency.
const PEOPLE: [&str; 6] = ["manager", "coord", "tutor", "parent", "child", "other"];
struct W {
    s: Shared,
    _db: TestDb,
    tok: BTreeMap<&'static str, String>,
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org_named(
        tenant,
        &[(net, None, "Network"), (site, Some(net), "North site")],
    )
    .await;
    let id: BTreeMap<&'static str, Uuid> = PEOPLE.iter().map(|k| (*k, Uuid::new_v4())).collect();
    for (who, unit, role, scope) in [
        ("manager", net, "manager", vec![]),
        // The admin role (`admin.roles`) is the manager: the admin who sets the agency's values holds it too.
        ("coord", site, "manager", vec![net]),
        ("coord", site, "coordinator", vec![net]),
        ("tutor", site, "tutor", vec![]),
        ("parent", site, "parent", vec![]),
        ("child", site, "learner", vec![]),
    ] {
        db.bootstrap_member(tenant, ActorId(id[who]), unit, role, &scope)
            .await;
    }
    let other_tenant = TenantId(Uuid::new_v4());
    db.add_tenant(other_tenant, true).await;
    let other_site = Uuid::new_v4();
    db.add_org(other_tenant, &[(other_site, None)]).await;
    db.bootstrap_member(
        other_tenant,
        ActorId(id["other"]),
        other_site,
        "manager",
        &[],
    )
    .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let man = manifest::tutoring();
    let s = Arc::new(AppState {
        kernel: Arc::new(db.kernel(clock.clone())),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        test_clock,
        edge: Default::default(),
    });
    let mut tok = BTreeMap::new();
    for who in PEOPLE {
        let t = if who == "other" { other_tenant } else { tenant };
        tok.insert(who, s.auth.issue(t, ActorId(id[who]), 3600).unwrap());
    }
    Some(W { s, _db: db, tok })
}

impl W {
    async fn call(&self, method: &str, path: &str, who: &str, body: Option<J>) -> (StatusCode, J) {
        let b = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {}", self.tok[who]));
        let req = match body {
            Some(j) => b
                .header("content-type", "application/json")
                .body(Body::from(j.to_string()))
                .unwrap(),
            None => b.body(Body::empty()).unwrap(),
        };
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    /// Asks for suggestions as `who`: status and answer.
    async fn ask(&self, who: &str, kind: &str, text: &str) -> (StatusCode, J) {
        let body = json!({ "text": text });
        self.call("POST", &format!("/v1/lookups/{kind}"), who, Some(body))
            .await
    }

    /// Changes agency settings as `who`, an admin of the agency (`admin.roles`).
    async fn set(&self, who: &str, values: J) {
        let (_, cur) = self.call("GET", "/v1/settings", who, None).await;
        let body = json!({ "version": cur["version"], "values": values });
        let (st, j) = self.call("PATCH", "/v1/settings", who, Some(body)).await;
        assert_eq!(st, StatusCode::OK, "{j}");
    }
}

#[tokio::test]
async fn a_service_that_never_answers_leaves_the_form_free() {
    server::lookup::configure(server::lookup::Service::Stuck);
    let Some(w) = world().await else { return };
    w.set(
        "coord",
        json!({ "lookup.address_enabled": true, "lookup.timeout_ms": 200 }),
    )
    .await;
    let asked = tokio::time::timeout(
        std::time::Duration::from_secs(20),
        w.ask("manager", "address", "quay street"),
    );
    let (st, j) = asked.await.expect("an answer in time");
    assert_eq!(
        (st, j),
        (StatusCode::OK, json!({ "state": "failed", "items": [] }))
    );
}

/// A question that waits for its service holds no database connection: more of them than the pool has (4) leave the
/// rest of the server answering.
#[tokio::test]
async fn questions_that_wait_hold_no_connection() {
    server::lookup::configure(server::lookup::Service::Stuck);
    let Some(w) = world().await else { return };
    w.set(
        "coord",
        json!({ "lookup.address_enabled": true, "lookup.timeout_ms": 2000 }),
    )
    .await;
    let w = Arc::new(w);
    let asked: Vec<_> = (0..8)
        .map(|_| {
            let w = w.clone();
            tokio::spawn(async move { w.ask("manager", "address", "quay street").await })
        })
        .collect();
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    let (st, j) = w.call("GET", "/v1/settings", "coord", None).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let waiting = asked.iter().filter(|a| !a.is_finished()).count();
    assert_eq!(waiting, 8, "the server answered only after the questions");
    for a in asked {
        let (st, j) = a.await.unwrap();
        assert_eq!((st, &j["state"]), (StatusCode::OK, &json!("failed")), "{j}");
    }
}
