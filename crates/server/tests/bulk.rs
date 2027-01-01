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
use kernel_api::{ActorId, Clock, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

struct W {
    db: TestDb,
    s: Shared,
    tenant: TenantId,
    site: Uuid,
    admin: String,
    /// Who sets the agency's settings.
    settings: RequestCtx,
    /// The network's manager, who makes and changes people.
    manager: String,
}

async fn world(platform: &[(&str, J)]) -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org(tenant, &[(net, None), (site, Some(net))]).await;
    let admin = Uuid::new_v4();
    db.bootstrap_admin(tenant, ActorId(admin), net, &[net])
        .await;
    db.bootstrap_member(tenant, ActorId(admin), net, "test_admin", &[])
        .await;
    let manager = Uuid::new_v4();
    db.bootstrap_member(tenant, ActorId(manager), net, "manager", &[])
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
    let settings = RequestCtx::user(tenant, ActorId(admin));
    let admin = s.auth.issue(tenant, ActorId(admin), 3600).unwrap();
    let manager = s.auth.issue(tenant, ActorId(manager), 3600).unwrap();
    Some(W {
        db,
        s,
        tenant,
        site,
        admin,
        settings,
        manager,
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
        (status.replace("occurrences", "series"), tutor_tok.clone()),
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

/// G-PCW-40: a bulk update writes each item as the single update of its record, judged by the sender's own access:
/// a record the sender may not update is refused with exactly the single update's answer and keeps its value, the
/// others are written. An item carries an id and fields only; a module's update and a field outside the update
/// route's edge fields are refused before any job is planned.
#[tokio::test]
async fn a_bulk_update_is_each_records_single_update() {
    let Some(w) = world(&[]).await else { return };
    let boss = w.manager.clone();
    let as_boss = |method: &'static str, path: String, b: Option<J>| {
        let (w, boss) = (&w, boss.clone());
        async move {
            let (st, j) = w.call(method, &path, &boss, None, b).await;
            assert!(st.is_success(), "{method} {path}: {st} {j}");
            j
        }
    };
    let (tutor_user, child_user) = (Uuid::new_v4(), Uuid::new_v4());
    for (u, role) in [(tutor_user, "tutor"), (child_user, "learner")] {
        w.db.bootstrap_member(w.tenant, ActorId(u), w.site, role, &[])
            .await;
    }
    let tutor_tok = w.s.auth.issue(w.tenant, ActorId(tutor_user), 3600).unwrap();
    let person = |first: &str, kind: &str, actor: Option<Uuid>| {
        Some(
            json!({ "site_id": w.site, "first_name": first, "last_name": "Doe", "kind": kind, "actor_id": actor }),
        )
    };
    let new = "/v1/records/individual".to_string();
    let tutor = uuid(
        &as_boss(
            "POST",
            new.clone(),
            person("Sam", "tutor", Some(tutor_user)),
        )
        .await["id"],
    );
    let child = uuid(&as_boss("POST", new, person("Kim", "learner", None)).await["id"]);
    let one = |id: Uuid| format!("/v1/records/individual/{id}");
    let before = as_boss("GET", one(child), None).await;
    let tv = as_boss("GET", one(tutor), None).await["version"].clone();
    // What the single update answers the tutor on the pupil's record.
    let (single, refused) = w
        .call(
            "PATCH",
            &one(child),
            &tutor_tok,
            None,
            Some(json!({ "first_name": "X", "version": before["version"] })),
        )
        .await;
    assert!(!single.is_success(), "{refused}");
    let path = "/v1/bulk/individual/update";
    let items = json!({ "items": [
        { "id": tutor, "fields": { "first_name": "Tom", "version": tv } },
        { "id": child, "fields": { "first_name": "X", "version": before["version"] } },
    ] });
    let (st, job) = w.call("POST", path, &tutor_tok, None, Some(items)).await;
    assert_eq!(st, StatusCode::ACCEPTED, "{job}");
    w.run_jobs().await;
    let status = |job: &J| format!("/v1/bulk/individual/jobs/{}", job["id"].as_str().unwrap());
    let (_, j) = w.call("GET", &status(&job), &tutor_tok, None, None).await;
    assert_eq!(j["state"], json!("done"), "{j}");
    assert_eq!(j["results"][0]["outcome"], json!("ok"), "{j}");
    assert_eq!(
        (&j["results"][1]["outcome"], &j["results"][1]["code"]),
        (&json!("refused"), &refused["code"]),
        "BULK UPDATE ACCESS: an item the sender may not update is not refused as the single update: {j}"
    );
    assert_eq!(
        as_boss("GET", one(tutor), None).await["first_name"],
        json!("Tom")
    );
    assert_eq!(
        as_boss("GET", one(child), None).await["first_name"],
        before["first_name"]
    );
    // The manager updates both.
    let tv = as_boss("GET", one(tutor), None).await["version"].clone();
    let both = json!({ "items": [
        { "id": tutor, "fields": { "last_name": "Moved", "version": tv } },
        { "id": child, "fields": { "last_name": "Moved", "version": before["version"] } },
    ] });
    let job = as_boss("POST", path.to_string(), Some(both)).await;
    w.run_jobs().await;
    let j = as_boss("GET", status(&job), None).await;
    assert_eq!(j["results"][1]["outcome"], json!("ok"), "{j}");
    assert_eq!(
        as_boss("GET", one(child), None).await["last_name"],
        json!("Moved")
    );
    // Refused before any job: inputs on an update item, a module's update, a field outside the edge fields.
    let session = w.occurrence(tutor_user, child_user, 4).await;
    // The edge refuses the field before any record is read: no participation needs to exist.
    let part = Uuid::new_v4();
    for (wall, path, item, code) in [
        (
            "BULK UPDATE INPUTS",
            path,
            json!({ "id": child, "inputs": { "reason": "x" }, "fields": {} }),
            "field.wrong_type",
        ),
        (
            "BULK UPDATE MODULE",
            "/v1/bulk/occurrence/update",
            json!({ "id": session, "fields": { "title": "X" } }),
            "record.module_only",
        ),
        (
            "BULK UPDATE EDGE FIELDS",
            "/v1/bulk/participation/update",
            json!({ "id": part, "fields": { "party_id": child_user } }),
            "field.not_updatable",
        ),
    ] {
        let (st, j) = w
            .call(
                "POST",
                path,
                &w.admin.clone(),
                None,
                Some(json!({ "items": [item] })),
            )
            .await;
        assert_eq!(
            (st, j["code"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some(code)),
            "{wall}: refused otherwise: {path}: {j}"
        );
    }
    w.done().await;
}

/// A bulk update keeps what the single update keeps: an emptied optional text is no value, and while the agency keeps
/// surnames short a bulk update carries no surname (its item names no kind or mode, and the job row is kept), for a
/// pupil and a tutor alike; the rest of such an update is sent as before.
#[tokio::test]
async fn a_bulk_update_stores_what_the_single_update_stores() {
    let Some(w) = world(&[]).await else { return };
    let boss = |method: &'static str, path: String, body: Option<J>| {
        let w = &w;
        async move {
            let (st, j) = w.call(method, &path, &w.manager, None, body).await;
            assert!(st.is_success(), "{method} {path}: {st} {j}");
            j
        }
    };
    let person = |first: &str, kind: &str| {
        Some(
            json!({ "site_id": w.site, "first_name": first, "last_name": "Doe", "kind": kind,
            "modes": ["in_person"], "city": "Paris" }),
        )
    };
    let new = "/v1/records/individual".to_string();
    let pupil = uuid(&boss("POST", new.clone(), person("Kim", "learner")).await["id"]);
    let tutor = uuid(&boss("POST", new, person("Sam", "tutor")).await["id"]);
    let one = |id: Uuid| format!("/v1/records/individual/{id}");
    let version = |id: Uuid| {
        let boss = &boss;
        async move { boss("GET", one(id), None).await["version"].clone() }
    };
    let path = "/v1/bulk/individual/update";
    let items = json!({ "items": [{ "id": pupil, "fields": { "city": "", "version": version(pupil).await } }] });
    boss("POST", path.to_string(), Some(items)).await;
    w.run_jobs().await;
    assert_eq!(
        boss("GET", one(pupil), None).await["city"],
        J::Null,
        "BULK UPDATE EMPTY TEXT: an emptied optional text is stored as text"
    );
    w.s.kernel
        .set_tenant_setting(
            &w.settings,
            "person.surname_short_modes",
            json!(["in_person"]),
        )
        .await
        .unwrap();
    for id in [pupil, tutor] {
        let items = json!({ "items": [{ "id": id, "fields": { "last_name": "Longname", "version": version(id).await } }] });
        let (st, j) = w.call("POST", path, &w.manager, None, Some(items)).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Some("bulk.shortened_field")
            ),
            "BULK UPDATE SHORTENED: a bulk update carries a kept-short surname: {j}"
        );
    }
    let items = json!({ "items": [
        { "id": pupil, "fields": { "first_name": "Kai", "version": version(pupil).await } },
        { "id": tutor, "fields": { "first_name": "Tom", "version": version(tutor).await } },
    ] });
    boss("POST", path.to_string(), Some(items)).await;
    w.run_jobs().await;
    assert_eq!(
        boss("GET", one(pupil), None).await["first_name"],
        json!("Kai")
    );
    assert_eq!(
        boss("GET", one(tutor), None).await["last_name"],
        json!("Doe")
    );
    w.done().await;
}

/// ADR 048 decision 3: what was typed for a bulk command or a bulk update goes once the job has ended, whichever way it
/// ended, a bounded number of jobs per round; and the key still tells the same request from another.
#[tokio::test]
async fn an_ended_bulk_change_keeps_nothing_typed() {
    let Some(w) = world(&[("automations.batch", json!(1))]).await else {
        return;
    };
    let update = "/v1/bulk/individual/update";
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let told = |id: Uuid, detail: &str| json!({ "items": [{ "id": id, "inputs": { "reason": "provider_unavailable", "detail": detail } }] });
    let moved = |id: Uuid, name: &str| json!({ "items": [{ "id": id, "fields": { "last_name": name, "version": 1 } }] });
    let send = async |path: &str, key: &str, body: J| {
        w.call("POST", path, &w.manager, Some(key), Some(body))
            .await
    };
    let ended = [
        (BULK, "done", told(a, "Quilldone")),
        (BULK, "dead", told(a, "Quilldead")),
        (update, "skipped", moved(a, "Quillskipped")),
    ];
    let mut ids = vec![];
    for (path, state, body) in &ended {
        let (st, job) = send(path, state, body.clone()).await;
        assert_eq!(st, StatusCode::ACCEPTED, "{job}");
        let id = uuid(&job["id"]);
        w.db.hold(&format!(
            "UPDATE jobs SET state = '{state}' WHERE id = '{id}'"
        ))
        .await
        .release()
        .await;
        ids.push(id);
    }
    let mut rounds = vec![];
    for _ in 0..4 {
        rounds.push(w.s.kernel.purge_copies(w.tenant).await.unwrap());
    }
    for (_, state, _) in &ended {
        assert_eq!(
            w.db.holding(w.tenant, "jobs", &format!("Quill{state}"))
                .await,
            0,
            "A JOB THAT ENDED {state} KEEPS WHAT WAS TYPED"
        );
    }
    assert_eq!(rounds, [1, 1, 1, 0], "A ROUND EMPTIES MORE THAN ITS SHARE");
    for ((path, key, body), id) in ended.iter().zip(&ids) {
        let (st, again) = send(path, key, body.clone()).await;
        assert_eq!(
            (st, &again["id"]),
            (StatusCode::ACCEPTED, &json!(id)),
            "{again}"
        );
    }
    for (path, key, body, what) in [
        (BULK, "done", told(b, "Quilldone"), "RECORD"),
        (BULK, "done", told(a, "Quillother"), "INPUT"),
        (update, "skipped", moved(b, "Quillskipped"), "RECORD"),
        (update, "skipped", moved(a, "Quillother"), "FIELD"),
    ] {
        let (_, j) = send(path, key, body).await;
        assert_eq!(
            j["code"], "command.replay_mismatch",
            "ANOTHER {what} GOT THE ANSWER OF THE FIRST: {j}"
        );
    }
    w.done().await;
}

/// Several people archived at once: each is asked as one is. Who has an open pair stays, the others leave with the
/// reason typed for them.
#[tokio::test]
async fn archiving_several_people_asks_each_for_an_open_pair() {
    let Some(w) = world(&[]).await else { return };
    let kid = async |first: &str| {
        let body = json!({ "site_id": w.site, "first_name": first, "last_name": "Doe", "kind": "learner" });
        let (st, j) = w
            .call(
                "POST",
                "/v1/records/individual",
                &w.manager,
                None,
                Some(body),
            )
            .await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        uuid(&j["id"])
    };
    let (paired, free) = (kid("Kim").await, kid("Ana").await);
    // A pair names the pupil's account.
    let account = Uuid::new_v4();
    w.db.exec(&format!(
        "UPDATE individuals SET actor_id = '{account}' WHERE id = '{paired}'; \
         INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, provider_id, beneficiary_id, starts_on, status) \
         VALUES ('{}', '{}', '{}', 'Pair', '{}', '{}', '{account}', '2026-09-01', 'active');",
        w.tenant.0,
        Uuid::new_v4(),
        w.site,
        Uuid::new_v4(),
        Uuid::new_v4(),
    ))
    .await;
    let mut items = vec![];
    for id in [paired, free] {
        let path = format!("/v1/records/individual/{id}");
        let (_, j) = w.call("GET", &path, &w.manager, None, None).await;
        let fields =
            json!({ "status": "archived", "exit_reason": "Moved away", "version": j["version"] });
        items.push(json!({ "id": id, "fields": fields }));
    }
    let (path, body) = ("/v1/bulk/individual/update", json!({ "items": items }));
    let (st, job) = w.call("POST", path, &w.manager, None, Some(body)).await;
    assert_eq!(st, StatusCode::ACCEPTED, "{job}");
    w.run_jobs().await;
    let path = format!("/v1/bulk/individual/jobs/{}", job["id"].as_str().unwrap());
    let (_, j) = w.call("GET", &path, &w.manager, None, None).await;
    let r = &j["results"];
    assert_eq!(
        (&r[0]["code"], &r[1]["outcome"]),
        (&json!("individual.archive_open_pair"), &json!("ok")),
        "ARCHIVED IN BULK WITH AN OPEN PAIR: {j}"
    );
    for (id, status, why) in [
        (paired, "active", J::Null),
        (free, "archived", json!("Moved away")),
    ] {
        let path = format!("/v1/records/individual/{id}");
        let (_, j) = w.call("GET", &path, &w.manager, None, None).await;
        let got = (&j["status"], &j["exit_reason"]);
        assert_eq!(got, (&json!(status), &why), "{j}");
    }
    w.done().await;
}
