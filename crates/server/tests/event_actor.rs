//! F18 over HTTP on a real database: an automation condition reads who made the write (`event.actor`), so the
//! family is told of a cancellation the session's provider made and not of one the staff made. The provider case
//! is asserted first, on the same data, so the staff case cannot pass by construction (GQ1).
#![cfg(feature = "testkit")]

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

const CANCELLED: &str = "message.occurrence.cancelled";

struct W {
    db: TestDb,
    s: Shared,
    tenant: TenantId,
    site: Uuid,
    admin: String,
}

fn uuid(j: &J) -> Uuid {
    Uuid::parse_str(j.as_str().unwrap_or_else(|| panic!("not a uuid: {j}"))).unwrap()
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org(tenant, &[(net, None), (site, Some(net))]).await;
    let admin = Uuid::new_v4();
    db.bootstrap_member(tenant, ActorId(admin), net, "coordinator", &[net])
        .await;
    db.bootstrap_member(tenant, ActorId(admin), net, "test_admin", &[])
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
    let admin = s.auth.issue(tenant, ActorId(admin), 3600).unwrap();
    Some(W {
        db,
        s,
        tenant,
        site,
        admin,
    })
}

impl W {
    async fn req(&self, path: &str, tok: &str, body: Option<J>) -> (StatusCode, J) {
        let b = Request::builder()
            .method(if body.is_some() { "POST" } else { "GET" })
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
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    async fn ok(&self, path: &str, body: Option<J>) -> J {
        let (st, j) = self.req(path, &self.admin.clone(), body).await;
        assert!(st.is_success(), "{path}: {st} {j}");
        j
    }

    /// (recipient, channel) of every cancellation message, after the due jobs and sends have run.
    async fn cancellations(&self) -> Vec<(String, String)> {
        let j = self.ok("/test/timers/run", Some(json!({}))).await;
        assert_eq!(j["jobs"]["dead"], json!(0), "no dead job: {j}");
        let j = self.ok("/test/messages", None).await;
        let mut v: Vec<(String, String)> = j["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["template"] == CANCELLED)
            .map(|m| {
                (
                    m["to"].as_str().unwrap_or_default().to_string(),
                    m["channel"].as_str().unwrap_or_default().to_string(),
                )
            })
            .collect();
        v.sort();
        v
    }

    /// Who was told in the app that the tutor cancelled.
    async fn guardians_told(&self) -> Vec<String> {
        let j = self.ok("/test/messages", None).await;
        let of = |m: &&J| m["template"] == "message.occurrence.cancelled_by_lead";
        let told = j["items"].as_array().unwrap().iter().filter(of);
        let mut to: Vec<String> = told
            .map(|m| {
                assert_eq!(m["channel"], json!("in_app"), "{m}");
                m["to"].as_str().unwrap_or_default().to_string()
            })
            .collect();
        to.sort();
        to
    }

    async fn done(self) {
        let W { db, s, .. } = self;
        drop(s);
        db.drop_db().await;
    }
}

#[tokio::test]
async fn family_told_of_a_provider_cancel_not_of_a_staff_cancel() {
    let Some(w) = world().await else { return };
    let t = w
        .ok(
            "/test/scenarios/provider_ready",
            Some(json!({ "site": w.site })),
        )
        .await;
    let (tutor, tutor_tok) = (uuid(&t["tutor"]), t["token"].as_str().unwrap().to_string());
    let f = w
        .ok(
            "/test/scenarios/family_with_child",
            Some(json!({ "site": w.site })),
        )
        .await;
    let (parent, child) = (uuid(&f["parent"]), uuid(&f["child"]));
    // A second guardian, and a tutor who is one too: each reads it in the app but whoever cancelled.
    let other = Uuid::new_v4();
    for g in [other, tutor] {
        w.db.add_guardian(w.tenant, ActorId(g), w.site, &[child])
            .await;
    }
    // The child has no phone: the family SMS goes to the parent (fallback `guardian`).
    w.db.add_contact_point(
        w.tenant,
        kernel::testkit::ContactPoint::verified(parent, "sms", "+15550101", &["session_updates"]),
    )
    .await;
    w.ok(
        "/test/clock",
        Some(json!({ "set": "2026-12-01T10:00:00Z" })),
    )
    .await;
    let session = |day: &str| {
        json!({ "site_id": w.site, "provider_id": tutor, "beneficiary_id": child, "title": "Maths",
                "starts_at": format!("2026-12-{day}T16:00:00Z"), "ends_at": format!("2026-12-{day}T17:00:00Z") })
    };
    let by_provider = uuid(&w.ok("/v1/occurrences", Some(session("08"))).await["id"]);
    let by_staff = uuid(&w.ok("/v1/occurrences", Some(session("09"))).await["id"]);
    let cancel = |id: Uuid, reason: &str| {
        (
            format!("/v1/commands/occurrences/{id}/cancel"),
            json!({ "inputs": { "reason": reason } }),
        )
    };
    let pupil = (child.to_string(), "in_app".to_string());
    let family = (parent.to_string(), "sms".to_string());
    let provider = (tutor.to_string(), "in_app".to_string());

    // The provider cancels: the pupil and the family are told once each, the tutor is not told of their own act.
    let (path, body) = cancel(by_provider, "provider_unavailable");
    let (st, j) = w.req(&path, &tutor_tok, Some(body)).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let mut want = vec![pupil.clone(), family.clone()];
    want.sort();
    assert_eq!(
        w.cancellations().await,
        want,
        "a provider cancel tells the family"
    );
    let mut guardians = vec![parent.to_string(), other.to_string()];
    guardians.sort();
    assert_eq!(
        w.guardians_told().await,
        guardians,
        "EACH GUARDIAN IS TOLD IN THE APP, ONCE, AND NOT WHO CANCELLED"
    );

    // The staff cancel the other session: the pupil and the tutor are told, the family is not.
    let (path, body) = cancel(by_staff, "site_closed");
    let (st, j) = w.req(&path, &w.admin.clone(), Some(body)).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let mut want2 = want.clone();
    want2.extend([pupil, provider]);
    want2.sort();
    assert_eq!(
        w.cancellations().await,
        want2,
        "a staff cancel does not tell the family"
    );
    assert_eq!(
        w.guardians_told().await,
        guardians,
        "A STAFF CANCEL IS NOT THE TUTOR'S: NO GUARDIAN IS TOLD"
    );
    w.done().await;
}
