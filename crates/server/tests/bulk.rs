//! Planning step 6 over HTTP on a real database: bulk commands with a per-item outcome, run as a job on the job
//! table, with a status route. Each item meets the single command's checks (inputs, lifecycle, access residual);
//! nothing runs before the job does; a crashed chunk keeps nothing and the job finishes once; a replay key answers
//! the same job; the status is the sender's only. Refusals are asserted next to the positive case (GQ1).
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::testkit::TestDb;
use kernel::{Automations, SystemClock};
use kernel_api::{ActorId, Clock, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

struct W {
    db: TestDb,
    s: Shared,
    tenant: TenantId,
    site: Uuid,
    admin: String,
}

async fn world(platform: &[(&str, J)]) -> Option<W> {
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
    let mut kernel = db.kernel(clock.clone());
    for (k, v) in platform {
        kernel = kernel.with_platform_setting(k, v.clone()).unwrap();
    }
    let s = Arc::new(AppState {
        kernel: Arc::new(kernel),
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

fn uuid(j: &J) -> Uuid {
    Uuid::parse_str(j.as_str().unwrap_or_else(|| panic!("not a uuid: {j}"))).unwrap()
}

const CANCELLED: &str = "message.occurrence.cancelled";

fn cancel(id: Uuid, reason: &str) -> J {
    json!({ "id": id, "inputs": { "reason": reason } })
}

impl W {
    async fn call(
        &self,
        method: &str,
        path: &str,
        tok: &str,
        key: Option<&str>,
        body: Option<J>,
    ) -> (StatusCode, J) {
        let mut b = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {tok}"));
        if let Some(k) = key {
            b = b.header("idempotency-key", k);
        }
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

    async fn ok(&self, method: &str, path: &str, body: Option<J>) -> J {
        let (st, j) = self
            .call(method, path, &self.admin.clone(), None, body)
            .await;
        assert!(st.is_success(), "{method} {path}: {st} {j}");
        j
    }

    async fn run_jobs(&self) {
        let j = self.ok("POST", "/test/timers/run", None).await;
        assert_eq!(
            (&j["jobs"]["dead"], &j["jobs"]["retried"]),
            (&json!(0), &json!(0)),
            "job failures: {j}"
        );
    }

    async fn sent(&self, template: &str) -> usize {
        let j = self.ok("GET", "/test/messages", None).await;
        j["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["template"] == template)
            .count()
    }

    /// (person id, token) of a scenario.
    async fn scenario(&self, name: &str, who: &str) -> (Uuid, String) {
        let j = self
            .ok(
                "POST",
                &format!("/test/scenarios/{name}"),
                Some(json!({ "site": self.site })),
            )
            .await;
        (uuid(&j[who]), j["token"].as_str().unwrap().to_string())
    }

    async fn occurrence(&self, tutor: Uuid, child: Uuid, day: u32) -> Uuid {
        let o = self
            .ok(
                "POST",
                "/v1/occurrences",
                Some(json!({ "site_id": self.site, "provider_id": tutor, "beneficiary_id": child, "title": "Maths",
                             "starts_at": format!("2100-01-{day:02}T16:00:00Z"),
                             "ends_at": format!("2100-01-{day:02}T17:00:00Z") })),
            )
            .await;
        uuid(&o["id"])
    }

    async fn status_of(&self, id: Uuid) -> J {
        self.ok("GET", &format!("/v1/occurrences/{id}"), None).await["status"].clone()
    }

    async fn done(self) {
        let W { db, s, .. } = self;
        drop(s);
        db.drop_db().await;
    }
}

const BULK: &str = "/v1/bulk/occurrences/cancel";

/// Each item gets its own outcome through the single command's checks; nothing runs before the job; the done item
/// sends its messages once, the refused ones write and send nothing.
#[tokio::test]
async fn each_item_succeeds_or_is_refused_with_its_own_reason() {
    let Some(w) = world(&[]).await else { return };
    let (tutor, _) = w.scenario("provider_ready", "tutor").await;
    let (child, _) = w.scenario("family_with_child", "child").await;
    let (a, b, c) = (
        w.occurrence(tutor, child, 4).await,
        w.occurrence(tutor, child, 5).await,
        w.occurrence(tutor, child, 6).await,
    );
    w.ok(
        "POST",
        &format!("/v1/commands/occurrences/{c}/cancel"),
        Some(json!({ "inputs": { "reason": "site_closed" } })),
    )
    .await;
    w.run_jobs().await;
    let before = w.sent(CANCELLED).await;
    let ghost = Uuid::new_v4();
    let items = json!({ "items": [cancel(a, "site_closed"), cancel(b, "weather"), cancel(c, "site_closed"),
                                  cancel(ghost, "site_closed")] });
    let (st, job) = w
        .call("POST", BULK, &w.admin.clone(), None, Some(items))
        .await;
    assert_eq!(st, StatusCode::ACCEPTED, "{job}");
    assert_eq!(
        (
            job["state"].clone(),
            job["total"].clone(),
            job["processed"].clone()
        ),
        (json!("pending"), json!(4), json!(0))
    );
    // Nothing ran yet: the job is planned, not run.
    assert_eq!(w.status_of(a).await, "planned");
    w.run_jobs().await;
    let status = format!("/v1/bulk/occurrences/jobs/{}", job["id"].as_str().unwrap());
    let j = w.ok("GET", &status, None).await;
    assert_eq!(
        (j["state"].clone(), j["processed"].clone()),
        (json!("done"), json!(4)),
        "{j}"
    );
    let outcome = |i: usize| {
        (
            j["results"][i]["outcome"].clone(),
            j["results"][i]["code"].clone(),
        )
    };
    assert_eq!(outcome(0), (json!("ok"), J::Null), "{j}");
    assert_eq!(
        outcome(1),
        (json!("refused"), json!("field.not_an_option")),
        "{j}"
    );
    assert_eq!(
        outcome(2),
        (json!("refused"), json!("lifecycle.transition_not_allowed")),
        "{j}"
    );
    assert_eq!(
        outcome(3),
        (json!("refused"), json!("record.not_found")),
        "{j}"
    );
    assert_eq!(j["results"][3]["id"], json!(ghost));
    assert_eq!(w.status_of(a).await, "cancelled");
    assert_eq!(
        w.status_of(b).await,
        "planned",
        "a refused item writes nothing"
    );
    let after = w.sent(CANCELLED).await;
    assert!(after > before, "the done item sent its messages");
    // Running again runs nothing again.
    w.run_jobs().await;
    assert_eq!(w.sent(CANCELLED).await, after, "each item runs once");
    assert_eq!(w.ok("GET", &status, None).await, j);
    w.done().await;
}

/// Each item is judged by the sender's own access: another tutor's session is not found for them, their own runs.
/// The status is the sender's only; the request is bounded; a replay key answers the same job.
#[tokio::test]
async fn access_status_limits_and_replay() {
    let Some(w) = world(&[("bulk.max_items", json!(2))]).await else {
        return;
    };
    let (tutor, tutor_tok) = w.scenario("provider_ready", "tutor").await;
    let (other, other_tok) = w.scenario("provider_ready", "tutor").await;
    let (child, _) = w.scenario("family_with_child", "child").await;
    let mine = w.occurrence(tutor, child, 4).await;
    let theirs = w.occurrence(other, child, 5).await;
    let body = json!({ "items": [cancel(mine, "provider_unavailable"), cancel(theirs, "provider_unavailable")] });
    let (st, job) = w
        .call("POST", BULK, &tutor_tok, Some("k1"), Some(body.clone()))
        .await;
    assert_eq!(st, StatusCode::ACCEPTED, "{job}");
    // The same key and request: the same job, nothing new planned.
    let (st, again) = w
        .call("POST", BULK, &tutor_tok, Some("k1"), Some(body.clone()))
        .await;
    assert_eq!(
        (st, &again["id"]),
        (StatusCode::ACCEPTED, &job["id"]),
        "{again}"
    );
    let other_items = json!({ "items": [cancel(mine, "provider_unavailable")] });
    let (st, j) = w
        .call(
            "POST",
            BULK,
            &tutor_tok,
            Some("k1"),
            Some(other_items.clone()),
        )
        .await;
    assert_eq!(
        (st.as_u16(), &j["code"]),
        (422, &json!("command.replay_mismatch")),
        "{j}"
    );
    // A key is per actor: the other tutor's same key is a job of their own.
    let (st, own) = w
        .call("POST", BULK, &other_tok, Some("k1"), Some(other_items))
        .await;
    assert_eq!(st, StatusCode::ACCEPTED, "{own}");
    assert_ne!(own["id"], job["id"]);
    w.run_jobs().await;
    let status = format!("/v1/bulk/occurrences/jobs/{}", job["id"].as_str().unwrap());
    let (st, j) = w.call("GET", &status, &tutor_tok, None, None).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(j["results"][0]["outcome"], "ok", "{j}");
    assert_eq!(j["results"][1]["code"], "record.not_found", "{j}");
    assert_eq!(w.status_of(theirs).await, "planned");
    // Someone else's job, and a job asked for under another entity, are not found.
    for (path, tok) in [
        (status.clone(), other_tok.clone()),
        (status.clone(), w.admin.clone()),
        (status.replace("occurrences", "reports"), tutor_tok.clone()),
    ] {
        let (st, j) = w.call("GET", &path, &tok, None, None).await;
        assert_eq!(
            st,
            StatusCode::NOT_FOUND,
            "someone else's bulk job is not found: {path}: {j}"
        );
    }
    // Bounds: no items, more than the declared maximum, an undeclared command.
    for (path, items) in [
        (BULK, json!([])),
        (
            BULK,
            json!([cancel(mine, "x"), cancel(mine, "x"), cancel(mine, "x")]),
        ),
    ] {
        let (st, j) = w
            .call(
                "POST",
                path,
                &tutor_tok,
                None,
                Some(json!({ "items": items })),
            )
            .await;
        assert_eq!(
            (st.as_u16(), &j["code"]),
            (422, &json!("bulk.item_count")),
            "{j}"
        );
    }
    let (st, j) = w
        .call(
            "POST",
            "/v1/bulk/occurrences/nope",
            &tutor_tok,
            None,
            Some(json!({ "items": [cancel(mine, "x")] })),
        )
        .await;
    assert_eq!(
        (st.as_u16(), &j["code"]),
        (422, &json!("command.unknown")),
        "{j}"
    );
    w.done().await;
}

/// A chunk that crashes before its commit keeps nothing (no write, no result, no message); the job then finishes,
/// one chunk per run, and every item runs exactly once.
#[tokio::test]
async fn a_crashed_chunk_keeps_nothing_and_items_run_once() {
    let Some(w) = world(&[("bulk.chunk_items", json!(1))]).await else {
        return;
    };
    let (tutor, _) = w.scenario("provider_ready", "tutor").await;
    let (child, _) = w.scenario("family_with_child", "child").await;
    let (a, b) = (
        w.occurrence(tutor, child, 4).await,
        w.occurrence(tutor, child, 5).await,
    );
    w.run_jobs().await;
    let before = w.sent(CANCELLED).await;
    let (_, job) = w
        .call(
            "POST",
            BULK,
            &w.admin.clone(),
            None,
            Some(json!({ "items": [cancel(a, "site_closed"), cancel(b, "site_closed")] })),
        )
        .await;
    let status = format!("/v1/bulk/occurrences/jobs/{}", job["id"].as_str().unwrap());
    let runner = Automations::new(w.s.kernel.clone());
    let claimed = runner.claim(w.tenant).await.unwrap();
    let bulk = claimed
        .iter()
        .find(|j| j.id == uuid(&job["id"]))
        .expect("the bulk job is claimed");
    runner.run_then_crash(w.tenant, bulk).await.unwrap();
    assert_eq!(
        w.status_of(a).await,
        "planned",
        "the crashed chunk wrote nothing"
    );
    assert_eq!(w.ok("GET", &status, None).await["processed"], 0);
    // One chunk per run: after the first, one result and one write.
    let r = runner.run_job(w.tenant, bulk).await;
    assert!(r.is_ok(), "{r:?}");
    let mid = w.ok("GET", &status, None).await;
    assert_eq!(mid["processed"], 1, "{mid}");
    assert_eq!(w.status_of(b).await, "planned");
    w.run_jobs().await;
    let j = w.ok("GET", &status, None).await;
    assert_eq!(
        (j["state"].clone(), j["processed"].clone()),
        (json!("done"), json!(2)),
        "{j}"
    );
    assert_eq!(
        (w.status_of(a).await, w.status_of(b).await),
        (json!("cancelled"), json!("cancelled"))
    );
    let per_cancel = w.sent(CANCELLED).await - before;
    assert_eq!(
        per_cancel % 2,
        0,
        "the same messages for each item, each once: {per_cancel}"
    );
    w.done().await;
}
