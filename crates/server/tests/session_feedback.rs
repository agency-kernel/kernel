//! Session feedback (`packs/tutoring/blueprints/session_feedback.yaml`, G13) over HTTP on a real database: a
//! pupil's ratings of one session, written by that pupil only, read once complete by the session's provider, by
//! staff in scope and by the pupil's guardian (D21), frozen once complete. Probes: another pupil, a guardian of
//! another pupil, another tutor, a
//! coordinator of another site and another agency read it like an unknown id and cannot write it; a pupil cannot
//! write about a session that is not theirs, nor in another pupil's name; a complete row refuses every change;
//! ratings stay within 1 to 5; one row per pupil and session. Every refusal follows the positive case on the same
//! data.
#![cfg(feature = "testkit")]

use std::collections::BTreeMap;
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use chrono::{DateTime, Utc};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, Record, Records, RequestCtx, TenantId, Uuid, Value};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

/// `tutor`, `tutor2`, `coord_a`, `parent`, `child` and `child2` are at site A, `coord_b` manages site B, the manager
/// and the planner (`admin`) the network; `other` manages another agency. `parent` has legal authority for `child`.
const PEOPLE: [&str; 10] = [
    "manager", "coord_a", "coord_b", "tutor", "tutor2", "parent", "child", "child2", "admin",
    "other",
];

struct W {
    s: Shared,
    db: TestDb,
    tenant: TenantId,
    site_a: Uuid,
    site_b: Uuid,
    tok: BTreeMap<&'static str, String>,
    id: BTreeMap<&'static str, Uuid>,
}

fn at(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site_a, site_b) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_org_named(
        tenant,
        &[
            (net, None, "Network"),
            (site_a, Some(net), "North site"),
            (site_b, Some(net), "South site"),
        ],
    )
    .await;
    let id: BTreeMap<&'static str, Uuid> = PEOPLE.iter().map(|k| (*k, Uuid::new_v4())).collect();
    let members: [(&str, Uuid, &str, Vec<Uuid>); 10] = [
        ("manager", net, "manager", vec![]),
        ("coord_a", site_a, "coordinator", vec![site_a]),
        ("coord_b", site_b, "coordinator", vec![site_b]),
        ("tutor", site_a, "tutor", vec![]),
        ("tutor2", site_a, "tutor", vec![]),
        ("parent", site_a, "parent", vec![]),
        ("child", site_a, "learner", vec![]),
        ("child2", site_a, "learner", vec![]),
        ("admin", net, "manager", vec![net]),
        ("admin", net, "coordinator", vec![net]),
    ];
    for (who, unit, role, scope) in &members {
        db.bootstrap_member(tenant, ActorId(id[who]), *unit, role, scope)
            .await;
    }
    db.exec(&format!(
        "UPDATE memberships SET children = '[\"{}\"]' WHERE tenant_id = '{}' AND actor_id = '{}'",
        id["child"], tenant.0, id["parent"]
    ))
    .await;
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
    Some(W {
        s,
        db,
        tenant,
        site_a,
        site_b,
        tok,
        id,
    })
}

impl W {
    async fn call(&self, method: &str, path: &str, who: &str, body: Option<J>) -> (StatusCode, J) {
        self.call_for(method, path, who, None, body).await
    }

    /// `who`, acting for `of` when it names someone.
    async fn call_for(
        &self,
        method: &str,
        path: &str,
        who: &str,
        of: Option<&str>,
        body: Option<J>,
    ) -> (StatusCode, J) {
        self.send(method, path, who, of, None, body).await
    }

    /// [`W::call_for`] with a replay key (`Idempotency-Key`) when it names one.
    async fn send(
        &self,
        method: &str,
        path: &str,
        who: &str,
        of: Option<&str>,
        key: Option<&str>,
        body: Option<J>,
    ) -> (StatusCode, J) {
        let mut b = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {}", self.tok[who]));
        if let Some(of) = of {
            b = b.header("x-acting-for", self.id[of].to_string());
        }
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

    /// A session at site A delivered by `provider` for `beneficiary` that took place (`done`).
    async fn session(&self, provider: &str, beneficiary: &str, ends_at: &str) -> Uuid {
        let occ = self.planned(provider, beneficiary, ends_at).await;
        self.set_status(occ, "done").await;
        occ
    }

    /// Puts a session in `status` directly (what its timer or a command would do; not under test here).
    async fn set_status(&self, occ: Uuid, status: &str) {
        self.db
            .exec(&format!(
                "UPDATE occurrences SET status = '{status}' WHERE tenant_id = '{}' AND id = '{occ}'",
                self.tenant.0
            ))
            .await;
    }

    /// A session at site A delivered by `provider` for `beneficiary`, planned through the kernel by the planner.
    async fn planned(&self, provider: &str, beneficiary: &str, ends_at: &str) -> Uuid {
        let ends = at(ends_at);
        let occ = self
            .s
            .kernel
            .create(
                &RequestCtx::user(self.tenant, ActorId(self.id["admin"])),
                "occurrences",
                Record::from([
                    ("site_id".into(), Value::Uuid(self.site_a)),
                    ("provider_id".into(), Value::Uuid(self.id[provider])),
                    ("beneficiary_id".into(), Value::Uuid(self.id[beneficiary])),
                    ("title".into(), Value::Text("Maths".into())),
                    (
                        "starts_at".into(),
                        Value::Time(ends - chrono::TimeDelta::hours(1)),
                    ),
                    ("ends_at".into(), Value::Time(ends)),
                    ("time_zone".into(), Value::Text("Europe/Paris".into())),
                ]),
            )
            .await
            .expect("occurrence");
        match occ["id"] {
            Value::Uuid(u) => u,
            _ => unreachable!(),
        }
    }

    /// The body of a feedback on `occ` (site A, by `provider`, about `beneficiary`), with `answers` merged in.
    fn body(&self, occ: Uuid, provider: &str, beneficiary: &str, answers: J) -> J {
        let mut b = json!({
            "occurrence_id": occ,
            "site_id": self.site_a,
            "provider_id": self.id[provider],
            "beneficiary_id": self.id[beneficiary],
        });
        for (k, v) in answers.as_object().unwrap() {
            b[k] = v.clone();
        }
        b
    }

    async fn create(&self, who: &str, body: J) -> (StatusCode, J) {
        self.call("POST", "/v1/records/session_feedback", who, Some(body))
            .await
    }

    async fn get(&self, who: &str, id: &str) -> (StatusCode, J) {
        self.call(
            "GET",
            &format!("/v1/records/session_feedback/{id}"),
            who,
            None,
        )
        .await
    }

    async fn patch(&self, who: &str, id: &str, version: &J, mut body: J) -> (StatusCode, J) {
        body["version"] = version.clone();
        self.call(
            "PATCH",
            &format!("/v1/records/session_feedback/{id}"),
            who,
            Some(body),
        )
        .await
    }

    /// Ids of the feedback `who` lists, sorted.
    async fn listed(&self, who: &str) -> Vec<String> {
        let (st, j) = self
            .call("GET", "/v1/records/session_feedback?limit=100", who, None)
            .await;
        assert_eq!(st, StatusCode::OK, "{who}: {j}");
        let mut ids: Vec<String> = j["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].as_str().unwrap().to_string())
            .collect();
        ids.sort();
        ids
    }

    /// Runs the `complete` command on a feedback as `who`.
    async fn complete(&self, who: &str, id: &str) -> (StatusCode, J) {
        self.call(
            "POST",
            &format!("/v1/records/session_feedback/{id}/complete"),
            who,
            Some(json!({ "inputs": {} })),
        )
        .await
    }

    async fn rows(&self) -> i64 {
        self.db.count(self.tenant, "session_feedback").await
    }
}

fn complete() -> J {
    json!({
        "rating_overall": 5,
        "rating_manner": 4,
        "rating_clarity": 4,
        "rating_exercises": 3,
        "appreciation": "discussion",
        "message_to_provider": "Thank you",
    })
}

/// The pupil writes their own feedback; once complete, the session's provider, the manager, the site's coordinator
/// and the pupil's guardian read it. Another pupil, another tutor, a coordinator of another site and another agency
/// read it like an unknown id, and do not list it.
#[tokio::test]
async fn only_the_pupil_the_provider_and_staff_in_scope_read_it() {
    let Some(w) = world().await else { return };
    let occ = w.session("tutor", "child", "2026-03-02T10:00:00Z").await;
    let (st, row) = w
        .create("child", w.body(occ, "tutor", "child", complete()))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{row}");
    let id = row["id"].as_str().unwrap().to_string();
    let unknown = Uuid::new_v4().to_string();
    // A draft is the pupil's alone: the provider and staff read it like an unknown id, and do not list it.
    let (st, j) = w.get("child", &id).await;
    assert_eq!((st, &j["status"]), (StatusCode::OK, &json!("draft")), "{j}");
    for who in ["tutor", "manager", "coord_a", "parent"] {
        let (h, u) = (w.get(who, &id).await, w.get(who, &unknown).await);
        assert_eq!(h, u, "{who} reads a draft feedback");
        assert!(
            w.listed(who).await.is_empty(),
            "{who} lists a draft feedback"
        );
    }
    let (st, j) = w.complete("child", &id).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    for who in ["child", "tutor", "manager", "coord_a", "parent"] {
        let (st, j) = w.get(who, &id).await;
        assert_eq!(
            (st, j["message_to_provider"].as_str()),
            (StatusCode::OK, Some("Thank you")),
            "{who} reads the feedback: {j}"
        );
        assert_eq!(w.listed(who).await, vec![id.clone()], "{who} lists it");
    }
    for who in ["child2", "tutor2", "coord_b", "other"] {
        let (h, u) = (w.get(who, &id).await, w.get(who, &unknown).await);
        assert_eq!(
            h.0,
            StatusCode::NOT_FOUND,
            "{who} reads hidden feedback: {}",
            h.1
        );
        assert_eq!(h, u, "{who}: hidden feedback reads unlike an unknown id");
        assert!(
            w.listed(who).await.is_empty(),
            "{who} lists hidden feedback"
        );
    }
}

/// k-feedback-tutor-message-only: the session's tutor reads only the message addressed to them. The ratings and what
/// the pupil liked best read as null to the tutor, as to anyone without `view_internal`, and a filter on them finds
/// nothing for the tutor (no oracle). The pupil, the manager, the site's coordinator and the guardian read every
/// answer.
#[tokio::test]
async fn the_tutor_reads_only_the_message_to_them() {
    let Some(w) = world().await else { return };
    let occ = w.session("tutor", "child", "2026-03-02T10:00:00Z").await;
    let (st, row) = w
        .create("child", w.body(occ, "tutor", "child", complete()))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{row}");
    let id = row["id"].as_str().unwrap().to_string();
    let (st, j) = w.complete("child", &id).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    const ANSWERS: [&str; 5] = [
        "rating_overall",
        "rating_manner",
        "rating_clarity",
        "rating_exercises",
        "appreciation",
    ];
    let (st, j) = w.get("tutor", &id).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(j["message_to_provider"], json!("Thank you"), "{j}");
    for f in ANSWERS {
        assert_eq!(j[f], J::Null, "TUTOR READS THE MESSAGE ONLY: {f} in {j}");
    }
    for who in ["child", "manager", "coord_a", "parent"] {
        let (st, j) = w.get(who, &id).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        assert_eq!(
            (
                j["rating_overall"].as_i64(),
                j["rating_exercises"].as_i64(),
                j["appreciation"].as_str()
            ),
            (Some(5), Some(3), Some("discussion")),
            "STAFF, PUPIL AND GUARDIAN READ THE ANSWERS: {who}: {j}"
        );
    }
    // A filter on an answer: the manager finds the row, the tutor nothing (the answer is null to them).
    let found = |who: &'static str| {
        let w = &w;
        async move {
            let (st, j) = w
                .call(
                    "GET",
                    "/v1/records/session_feedback?f.appreciation=discussion",
                    who,
                    None,
                )
                .await;
            assert_eq!(st, StatusCode::OK, "{who}: {j}");
            j["items"].as_array().unwrap().len()
        }
    };
    assert_eq!(found("manager").await, 1);
    assert_eq!(found("tutor").await, 0, "TUTOR FILTERS ON AN ANSWER");
    // A sort on an answer: a second feedback, written later (a later id) and rated lower. The manager's order follows
    // the ratings; the tutor's does not (they sort nulls), so the order tells the tutor nothing.
    let occ2 = w.session("tutor", "child2", "2026-03-02T12:00:00Z").await;
    let mut low = complete();
    low["rating_overall"] = json!(1);
    let (st, row) = w
        .create("child2", w.body(occ2, "tutor", "child2", low))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{row}");
    let id2 = row["id"].as_str().unwrap().to_string();
    let (st, j) = w.complete("child2", &id2).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let order = |who: &'static str| {
        let w = &w;
        async move {
            let (st, j) = w
                .call(
                    "GET",
                    "/v1/records/session_feedback?sort=rating_overall",
                    who,
                    None,
                )
                .await;
            assert_eq!(st, StatusCode::OK, "{who}: {j}");
            j["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| r["id"].as_str().unwrap().to_string())
                .collect::<Vec<_>>()
        }
    };
    assert_eq!(order("manager").await, vec![id2.clone(), id.clone()]);
    assert_ne!(
        order("tutor").await,
        vec![id2, id],
        "TUTOR SORTS BY AN ANSWER"
    );
}

/// D21: a guardian reads the complete feedback of the child their parent membership gives them legal authority
/// for, and only that: not the child's draft, not another pupil's feedback (complete or not), and never a write,
/// on a draft or on the complete row they read.
#[tokio::test]
async fn a_guardian_reads_only_their_childs_complete_feedback() {
    let Some(w) = world().await else { return };
    let occ = w.session("tutor", "child", "2026-03-02T10:00:00Z").await;
    let occ2 = w.session("tutor", "child2", "2026-03-02T12:00:00Z").await;
    let mut ids = BTreeMap::new();
    for (pupil, occ) in [("child", occ), ("child2", occ2)] {
        let (st, row) = w
            .create(pupil, w.body(occ, "tutor", pupil, complete()))
            .await;
        assert_eq!(st, StatusCode::CREATED, "{row}");
        ids.insert(pupil, row["id"].as_str().unwrap().to_string());
    }
    let unknown = Uuid::new_v4().to_string();
    // Drafts, their child's included: like an unknown id, not listed.
    for pupil in ["child", "child2"] {
        let (h, u) = (
            w.get("parent", &ids[pupil]).await,
            w.get("parent", &unknown).await,
        );
        assert_eq!(
            h, u,
            "k-feedback-guardian-read: the guardian reads {pupil}'s draft"
        );
    }
    assert!(
        w.listed("parent").await.is_empty(),
        "the guardian lists a draft"
    );
    for pupil in ["child", "child2"] {
        let (st, j) = w.complete(pupil, &ids[pupil]).await;
        assert_eq!(st, StatusCode::OK, "{j}");
    }
    // Their child's complete feedback, every answer: read and listed.
    let (st, j) = w.get("parent", &ids["child"]).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "the guardian does not read their child's feedback: {j}"
    );
    assert_eq!(
        (
            j["rating_overall"].as_i64(),
            j["message_to_provider"].as_str()
        ),
        (Some(5), Some("Thank you")),
        "{j}"
    );
    assert_eq!(
        w.listed("parent").await,
        vec![ids["child"].clone()],
        "k-feedback-guardian-read: the guardian lists another pupil's feedback"
    );
    // Another pupil's complete feedback: like an unknown id.
    let (h, u) = (
        w.get("parent", &ids["child2"]).await,
        w.get("parent", &unknown).await,
    );
    assert_eq!(
        h.0,
        StatusCode::NOT_FOUND,
        "k-feedback-guardian-read: the guardian reads another pupil's feedback: {}",
        h.1
    );
    assert_eq!(h, u, "another pupil's feedback reads unlike an unknown id");
    // View only: the row they read refuses their edit, and stays as it was.
    let (st, j) = w
        .patch(
            "parent",
            &ids["child"],
            &j["version"],
            json!({ "rating_manner": 1 }),
        )
        .await;
    assert!(
        !st.is_success(),
        "the guardian edited their child's feedback: {j}"
    );
    let (_, j) = w.get("child", &ids["child"]).await;
    assert_eq!(j["rating_manner"].as_i64(), Some(4), "{j}");
}

/// Only the pupil writes: not another pupil, not their guardian, not the provider or staff; and a pupil cannot
/// write about another pupil's session, nor in another pupil's name about their own.
#[tokio::test]
async fn only_the_pupil_writes_their_own_row() {
    let Some(w) = world().await else { return };
    let occ = w.session("tutor", "child", "2026-03-02T10:00:00Z").await;
    let occ2 = w.session("tutor", "child2", "2026-03-02T12:00:00Z").await;
    // Another pupil, about this session, in either name.
    for name in ["child", "child2"] {
        let (st, j) = w
            .create("child2", w.body(occ, "tutor", name, complete()))
            .await;
        assert!(
            !st.is_success(),
            "child2 wrote about child's session as {name}: {j}"
        );
    }
    // The pupil, about their own session in another pupil's name, or about another pupil's session.
    let (st, j) = w
        .create("child", w.body(occ, "tutor", "child2", complete()))
        .await;
    assert!(!st.is_success(), "child wrote in child2's name: {j}");
    let (st, j) = w
        .create("child", w.body(occ2, "tutor", "child2", complete()))
        .await;
    assert!(!st.is_success(), "child wrote about child2's session: {j}");
    // The copies must be the session's: its provider, its site.
    let (st, j) = w
        .create("child", w.body(occ, "tutor2", "child", complete()))
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("session_feedback.occurrence_mismatch")
        ),
        "a feedback's copies differ from its session: {j}"
    );
    let mut wrong_site = w.body(occ, "tutor", "child", complete());
    wrong_site["site_id"] = json!(w.site_b);
    let (st, j) = w.create("child", wrong_site).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("session_feedback.occurrence_mismatch")
        ),
        "a wrong site copy was accepted: {j}"
    );
    // Nobody but the pupil, the guardian included.
    for who in ["parent", "tutor", "manager", "coord_a", "other"] {
        let (st, j) = w
            .create(who, w.body(occ, "tutor", "child", complete()))
            .await;
        assert!(!st.is_success(), "{who} wrote child's feedback: {j}");
    }
    assert_eq!(w.rows().await, 0, "a refused write left a row");
    // The positive case on the same data, once only.
    let (st, j) = w
        .create("child", w.body(occ, "tutor", "child", complete()))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let (st, j) = w
        .create("child", w.body(occ, "tutor", "child", complete()))
        .await;
    assert!(!st.is_success(), "a second row for the same session: {j}");
    assert_eq!(w.rows().await, 1);
}

/// A draft is the pupil's to finish and complete: completing needs every answer but the message (one
/// `command.field_required` per empty one), only the pupil completes, and once complete nobody changes it.
#[tokio::test]
async fn complete_feedback_is_frozen() {
    let Some(w) = world().await else { return };
    let occ = w.session("tutor", "child", "2026-03-02T10:00:00Z").await;
    let (st, row) = w
        .create(
            "child",
            w.body(occ, "tutor", "child", json!({ "rating_overall": 4 })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{row}");
    assert_eq!(row["status"], "draft", "{row}");
    let id = row["id"].as_str().unwrap().to_string();
    // Not complete yet: the four answers still empty are each named.
    let (st, j) = w.complete("child", &id).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::CONFLICT, Some("command.field_required")),
        "an incomplete feedback was completed: {j}"
    );
    let mut missing: Vec<&str> = j["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["params"]["field"].as_str().unwrap())
        .collect();
    missing.sort();
    assert_eq!(
        missing,
        [
            "appreciation",
            "rating_clarity",
            "rating_exercises",
            "rating_manner"
        ],
        "one refusal per empty required answer, the message never: {j}"
    );
    // Nobody else edits or completes a draft.
    for who in ["parent", "tutor", "manager", "coord_a"] {
        let (st, j) = w
            .patch(who, &id, &row["version"], json!({ "rating_manner": 1 }))
            .await;
        assert!(!st.is_success(), "{who} edited child's draft: {j}");
        let (st, j) = w.complete(who, &id).await;
        assert!(!st.is_success(), "{who} completed child's feedback: {j}");
    }
    let (st, row) = w
        .patch(
            "child",
            &id,
            &row["version"],
            json!({
                "rating_manner": 4, "rating_clarity": 4,
                "rating_exercises": 3, "appreciation": "exercises",
            }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "the pupil finishes their draft: {row}");
    let (st, row) = w.complete("child", &id).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "the pupil completes their feedback: {row}"
    );
    let (_, row) = w.get("child", &id).await;
    assert_eq!(row["status"], "complete", "{row}");
    for body in [
        json!({ "rating_overall": 1 }),
        json!({ "message_to_provider": "One more thing" }),
    ] {
        let (st, j) = w.patch("child", &id, &row["version"], body).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (StatusCode::CONFLICT, Some("field.locked")),
            "complete feedback changed: {j}"
        );
    }
    let (st, j) = w.complete("child", &id).await;
    assert!(
        !st.is_success(),
        "a complete feedback was completed again: {j}"
    );
    let (_, j) = w.get("child", &id).await;
    assert_eq!(
        (
            j["rating_overall"].as_i64(),
            j["message_to_provider"].as_str(),
            j["version"].clone()
        ),
        (Some(4), None, row["version"].clone()),
        "{j}"
    );
}

/// Ratings are 1 to 5 and the appreciation one of its options, on create and on update.
#[tokio::test]
async fn ratings_stay_within_one_to_five() {
    let Some(w) = world().await else { return };
    let occ = w.session("tutor", "child", "2026-03-02T10:00:00Z").await;
    for (field, bad) in [
        ("rating_overall", json!(0)),
        ("rating_manner", json!(6)),
        ("rating_clarity", json!(-1)),
        ("rating_exercises", json!(9)),
        ("appreciation", json!("homework")),
    ] {
        let mut answers = complete();
        answers[field] = bad.clone();
        let (st, j) = w
            .create("child", w.body(occ, "tutor", "child", answers))
            .await;
        assert_eq!(
            st,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{field} = {bad} was not refused as invalid: {j}"
        );
    }
    assert_eq!(w.rows().await, 0);
    let (st, row) = w
        .create(
            "child",
            w.body(occ, "tutor", "child", json!({ "rating_overall": 1 })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{row}");
    let (st, j) = w
        .patch(
            "child",
            row["id"].as_str().unwrap(),
            &row["version"],
            json!({ "rating_manner": 6 }),
        )
        .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{j}");
}

/// Only a session that took place is rated: a planned, cancelled, missed or absent one refuses feedback, and a draft
/// cannot be completed once its session is no longer `done`.
#[tokio::test]
async fn feedback_only_on_a_session_that_took_place() {
    let Some(w) = world().await else { return };
    let planned = w.planned("tutor", "child", "2026-03-02T10:00:00Z").await;
    let cancelled = w.planned("tutor", "child", "2026-03-03T10:00:00Z").await;
    w.set_status(cancelled, "cancelled").await;
    let missed = w.planned("tutor", "child", "2026-03-04T10:00:00Z").await;
    w.set_status(missed, "beneficiary_absent").await;
    for (what, occ) in [
        ("planned", planned),
        ("cancelled", cancelled),
        ("absent", missed),
    ] {
        let (st, j) = w
            .create("child", w.body(occ, "tutor", "child", complete()))
            .await;
        assert_eq!(
            (st, j["code"].as_str()),
            (
                StatusCode::CONFLICT,
                Some("session_feedback.session_not_done")
            ),
            "a feedback on a {what} session was accepted: {j}"
        );
    }
    assert_eq!(w.rows().await, 0);
    // The positive case: the session took place.
    w.set_status(planned, "done").await;
    let (st, row) = w
        .create("child", w.body(planned, "tutor", "child", complete()))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{row}");
    // The session leaves `done` (archived) before the pupil completes: completing is refused, nothing changes.
    w.set_status(planned, "archived").await;
    let id = row["id"].as_str().unwrap();
    let (st, j) = w.complete("child", id).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (
            StatusCode::CONFLICT,
            Some("session_feedback.session_not_done")
        ),
        "a feedback was completed on a session no longer done: {j}"
    );
    let (_, j) = w.get("child", id).await;
    assert_eq!(j["status"], "draft", "{j}");
}

/// G30: a feedback started from its session sends the session only; the kernel copies the session's site, provider
/// and beneficiary. The copies make the pupil's own row (another pupil sending only that session is refused by the
/// create rule on the copied beneficiary); a creator who cannot see the session gets no copy, only the ref refusal;
/// a copy the writer sends that differs is still `session_feedback.occurrence_mismatch` (above).
#[tokio::test]
async fn a_feedback_from_its_session_copies_the_session() {
    let Some(w) = world().await else { return };
    let occ = w.session("tutor", "child", "2026-03-02T10:00:00Z").await;
    let only_the_session = || {
        let mut b = json!({ "occurrence_id": occ });
        for (k, v) in complete().as_object().unwrap() {
            b[k] = v.clone();
        }
        b
    };
    // Another pupil and another agency: refused, nothing written.
    // Another pupil does not see child's session: the ref check answers before any copy is read.
    let (st, j) = w.create("child2", only_the_session()).await;
    assert_eq!(
        (st, j["code"].as_str(), j["params"]["field"].as_str()),
        (
            StatusCode::NOT_FOUND,
            Some("field.ref_not_found"),
            Some("occurrence_id")
        ),
        "another pupil's feedback copied from child's session: {j}"
    );
    // Another agency writes no feedback in this tenant at all.
    let (st, j) = w.create("other", only_the_session()).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("access.forbidden")),
        "another agency gets the session's refusal, not a copy or a missing field: {j}"
    );
    assert_eq!(w.rows().await, 0, "a refused copy left a row");
    // The pupil: the session's own site, provider and beneficiary.
    let (st, j) = w.create("child", only_the_session()).await;
    assert_eq!(
        st,
        StatusCode::CREATED,
        "the pupil's feedback from the session only: {j}"
    );
    assert_eq!(
        (&j["site_id"], &j["provider_id"], &j["beneficiary_id"]),
        (
            &json!(w.site_a),
            &json!(w.id["tutor"]),
            &json!(w.id["child"])
        ),
        "a feedback from its session copies the session's site, provider and beneficiary"
    );
    // A copy the pupil sends is kept, not replaced by the session's: one that differs is refused.
    // On another of the pupil's sessions (one row per pupil and session).
    let occ2 = w.session("tutor", "child", "2026-03-03T10:00:00Z").await;
    let mut wrong = only_the_session();
    wrong["occurrence_id"] = json!(occ2);
    wrong["provider_id"] = json!(w.id["tutor2"]);
    let (st, j) = w.create("child", wrong).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("session_feedback.occurrence_mismatch")
        ),
        "a sent copy that differs from the session is held to it, not replaced: {j}"
    );
    assert_eq!(w.rows().await, 1, "a refused copy left a row");
}

/// G49: a feedback names its session, the session's title and start copied as labels, so the pupil's list shows which
/// session each one is about (as report sections and event summaries do), and sorts by the session's start.
#[tokio::test]
async fn a_feedback_names_its_session() {
    let Some(w) = world().await else { return };
    let occ = w.session("tutor", "child", "2026-03-02T10:00:00Z").await;
    let (st, j) = w
        .create("child", w.body(occ, "tutor", "child", complete()))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    // Complete, so its provider reads it too.
    let (st, j) = w.complete("child", j["id"].as_str().unwrap()).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let named = |who: &'static str| {
        let w = &w;
        async move {
            let (st, j) = w
                .call(
                    "GET",
                    "/v1/records/session_feedback?limit=100&sort=occurrence_starts_at",
                    who,
                    None,
                )
                .await;
            assert_eq!(st, StatusCode::OK, "{who}: {j}");
            let r = &j["items"][0];
            (
                r["occurrence_title"].clone(),
                r["occurrence_starts_at"].as_str().map(at),
            )
        }
    };
    for who in ["child", "tutor", "coord_a"] {
        assert_eq!(
            named(who).await,
            (json!("Maths"), Some(at("2026-03-02T09:00:00Z"))),
            "{who}: the feedback names its session's title and start"
        );
    }
    // A second, earlier session: sorted by start, each feedback names its own session.
    let occ2 = w.session("tutor", "child", "2026-02-02T10:00:00Z").await;
    let (st, j) = w
        .create("child", w.body(occ2, "tutor", "child", complete()))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let (_, j) = w
        .call(
            "GET",
            "/v1/records/session_feedback?limit=100&sort=occurrence_starts_at",
            "child",
            None,
        )
        .await;
    let order: Vec<_> = j["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["occurrence_id"].clone(),
                r["occurrence_starts_at"].as_str().map(at),
            )
        })
        .collect();
    assert_eq!(
        order,
        [
            (json!(occ2), Some(at("2026-02-02T09:00:00Z"))),
            (json!(occ), Some(at("2026-03-02T09:00:00Z"))),
        ],
        "the pupil's feedback sorts by its session's start, each naming its own session"
    );
}

/// G-PCC-OPTION-FIELDS: the pupil answers from the agency's own lists. What helped most takes three values at most and
/// stands for the closed answer at completion; each field takes its own list, and the tutor reads none of it.
#[tokio::test]
async fn a_pupil_answers_from_the_agencys_lists() {
    let Some(w) = world().await else { return };
    let mut value = BTreeMap::new();
    for (list, codes) in [
        ("feedback_feeling", vec!["proud", "old_feeling"]),
        ("feedback_impact", vec!["confident", "old_impact"]),
        (
            "feedback_most_useful",
            vec!["maps", "games", "notes", "quiz", "old_help"],
        ),
    ] {
        let make = |entity: &str, body: J| {
            let (w, path) = (&w, format!("/v1/records/{entity}"));
            async move { w.call("POST", &path, "manager", Some(body)).await.1["id"].clone() }
        };
        let on = make("option_list", json!({ "code": list, "label": list })).await;
        for code in codes {
            let body = json!({ "list_id": on, "code": code, "label": code });
            value.insert(code, make("option_value", body).await);
        }
    }
    for old in ["old_feeling", "old_impact", "old_help"] {
        let path = format!(
            "/v1/commands/option_values/{}/archive",
            value[old].as_str().unwrap()
        );
        let (st, j) = w
            .call("POST", &path, "manager", Some(json!({ "inputs": {} })))
            .await;
        assert_eq!(st, StatusCode::OK, "{old}: {j}");
    }
    let of = |codes: &[&str]| J::from(codes.iter().map(|c| value[c].clone()).collect::<Vec<_>>());
    let occ = w.session("tutor", "child", "2026-03-02T10:00:00Z").await;
    let rated = json!({ "rating_overall": 5, "rating_manner": 4, "rating_clarity": 4, "rating_exercises": 3 });
    let (st, row) = w
        .create("child", w.body(occ, "tutor", "child", rated))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{row}");
    let full = row["id"].as_str().unwrap().to_string();
    let (_, j) = w.complete("child", &full).await;
    assert_eq!(
        j["code"], "command.field_required",
        "nothing helped most: {j}"
    );
    // The full form takes none of the short one's answers.
    let answers = json!({ "feeling_id": value["proud"], "impact_id": value["confident"],
        "most_useful_ids": of(&["maps", "games", "notes"]), "most_useful_other": "The drawings" });
    for (f, v) in answers.as_object().unwrap() {
        let (_, j) = w
            .patch("child", &full, &row["version"], json!({ f: v }))
            .await;
        assert_eq!(
            j["code"], "session_feedback.not_on_form",
            "THE FULL FORM TOOK {f}: {j}"
        );
    }

    // The agency moves to the short form (`feedback.form`): it takes them all, and asks for none.
    let admin = RequestCtx::user(w.tenant, ActorId(w.id["admin"]));
    let k = &w.s.kernel;
    k.set_tenant_setting(&admin, "feedback.form", json!("short"))
        .await
        .unwrap();
    let occ = w.session("tutor", "child", "2026-03-03T10:00:00Z").await;
    let remote = format!("UPDATE occurrences SET delivery_mode = 'remote' WHERE id = '{occ}'");
    w.db.exec(&remote).await;
    let words = json!({ "most_useful_other": "The drawings" });
    let (st, row) = w
        .create("child", w.body(occ, "tutor", "child", words))
        .await;
    assert_eq!(st, StatusCode::CREATED, "THE SHORT FORM TAKES THEM: {row}");
    assert_eq!(row["form"], json!("short"), "{row}");
    let id = row["id"].as_str().unwrap().to_string();
    for (what, body, code) in [
        (
            "a retired feeling",
            json!({ "feeling_id": value["old_feeling"] }),
            "field.ref_not_found",
        ),
        (
            "a retired impact",
            json!({ "impact_id": value["old_impact"] }),
            "field.ref_not_found",
        ),
        (
            "a retired help",
            json!({ "most_useful_ids": of(&["old_help"]) }),
            "field.ref_not_found",
        ),
        (
            "a feeling of another list",
            json!({ "feeling_id": value["confident"] }),
            "field.ref_not_found",
        ),
        (
            "an impact of another list",
            json!({ "impact_id": value["proud"] }),
            "field.ref_not_found",
        ),
        (
            "a help of another list",
            json!({ "most_useful_ids": of(&["proud"]) }),
            "field.ref_not_found",
        ),
        (
            "four helps",
            json!({ "most_useful_ids": of(&["maps", "games", "notes", "quiz"]) }),
            "session_feedback.too_many_useful",
        ),
    ] {
        let (_, j) = w.patch("child", &id, &row["version"], body).await;
        assert_eq!(j["code"], code, "{what}: {j}");
    }
    let (st, row) = w
        .patch("child", &id, &row["version"], answers.clone())
        .await;
    assert_eq!(st, StatusCode::OK, "THE SHORT FORM TAKES THEM: {row}");
    let (st, j) = w.complete("child", &id).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (_, seen) = w.get("manager", &id).await;
    let (_, tutor) = w.get("tutor", &id).await;
    for f in ["feeling_id", "impact_id", "most_useful_ids"] {
        assert_eq!(seen[f], answers[f], "{f}: {seen}");
        assert_eq!(tutor[f], J::Null, "the tutor reads {f}: {tutor}");
    }
    assert_eq!(
        tutor["most_useful_other"],
        J::Null,
        "the tutor reads most_useful_other: {tutor}"
    );
    // Staff read them in the agency's own words, on the record and in the list; the session's tutor reads none.
    let words = json!([{ "id": value["maps"], "label": "maps" }, { "id": value["games"], "label": "games" },
        { "id": value["notes"], "label": "notes" }]);
    for (who, feeling, impact, helped) in [
        ("manager", json!("proud"), json!("confident"), words),
        ("tutor", J::Null, J::Null, J::Null),
    ] {
        let (_, one) = w.get(who, &id).await;
        let (_, list) = w
            .call("GET", "/v1/records/session_feedback", who, None)
            .await;
        let items = list["items"].as_array().unwrap();
        let listed = items.iter().find(|r| r["id"] == json!(id)).unwrap();
        for r in [&one, listed] {
            assert_eq!(
                (
                    &r["feeling_label"],
                    &r["impact_label"],
                    &r["most_useful_labels"]
                ),
                (&feeling, &impact, &helped),
                "THE WORDS as {who} reads them: {r}"
            );
        }
    }
    // Staff correct these answers too.
    let correct = async |id: &str, version: &J, mut body: J| {
        body["version"] = version.clone();
        body["inputs"] = json!({ "reason": "unsuitable" });
        let path = format!("/v1/records/session_feedback/{id}/correct");
        w.call("POST", &path, "manager", Some(body)).await
    };
    let better = json!({ "feeling_id": null, "impact_id": null, "most_useful_ids": of(&["maps"]),
        "most_useful_other": null });
    let (st, j) = correct(&id, &seen["version"], better.clone()).await;
    assert_eq!(st, StatusCode::OK, "THE LIST'S ANSWERS ARE CORRECTED: {j}");
    for f in ["feeling_id", "impact_id", "most_useful_ids"] {
        assert_eq!(j[f], better[f], "{f}: {j}");
    }

    // A full feedback that already held some keeps them: it completes on them, and only `correct` takes one out.
    let held = format!(
        "UPDATE session_feedback SET most_useful_ids = '{}', most_useful_other = 'The drawings', feeling_id = '{}'
         WHERE id = '{full}'",
        of(&["maps"]),
        value["proud"].as_str().unwrap()
    );
    w.db.exec(&held).await;
    // The last choice taken out of a list leaves it empty: that is taking the answer out, and none is left.
    let (_, seen) = w.get("child", &full).await;
    let none = json!({ "most_useful_ids": [] });
    let (st, j) = w.patch("child", &full, &seen["version"], none).await;
    assert_eq!(st, StatusCode::OK, "AN EMPTY LIST TAKES IT OUT: {j}");
    let (_, j) = w.complete("child", &full).await;
    assert_eq!(j["code"], "command.field_required", "NONE IS LEFT: {j}");
    w.db.exec(&held).await;
    let (st, j) = w.complete("child", &full).await;
    assert_eq!(st, StatusCode::OK, "WHAT IT HELD COMPLETES IT: {j}");
    let (_, seen) = w.get("manager", &full).await;
    assert_eq!(
        json!([seen["form"], seen["most_useful_ids"], seen["feeling_id"]]),
        json!(["full", of(&["maps"]), value["proud"]]),
        "WHAT IT HELD IS KEPT"
    );
    for none in [J::Null, json!([])] {
        let body = json!({ "most_useful_ids": none });
        let (st, j) = correct(&full, &seen["version"], body).await;
        assert!(!st.is_success(), "WHAT HELPED MOST STAYS ANSWERED: {j}");
    }
    let less = json!({ "rating_overall": 4, "most_useful_other": null });
    let (st, j) = correct(&full, &seen["version"], less).await;
    assert_eq!(st, StatusCode::OK, "ONE ANSWER IS TAKEN OUT: {j}");
    assert_eq!(j["feeling_id"], value["proud"], "THE OTHERS STAY: {j}");
}

/// The agency's form (`feedback.form`, G-PCW-15) is the one of the feedback started after it is set: one already
/// started keeps its own. The short form is offered on a lesson by video, asks nothing, holds no answer of the full
/// one and takes a shorter message; the pupil cannot choose their form.
#[tokio::test]
async fn new_feedback_takes_the_agencys_form_and_keeps_it() {
    let Some(w) = world().await else { return };
    let mode = async |occ: Uuid, m: &str| {
        w.db.exec(&format!(
            "UPDATE occurrences SET delivery_mode = '{m}' WHERE id = '{occ}'"
        ))
        .await;
    };
    let mut occ = vec![];
    for (day, m) in [(2, "remote"), (3, "remote"), (4, "in_person")] {
        let o = w
            .session("tutor", "child", &format!("2026-03-0{day}T10:00:00Z"))
            .await;
        mode(o, m).await;
        occ.push(o);
    }
    let start = async |o: Uuid, answers: J| {
        w.create("child", w.body(o, "tutor", "child", answers))
            .await
    };
    let refused = |(st, j): (StatusCode, J), code: &str, what: &str| {
        assert!(!st.is_success(), "{what}: {j}");
        assert_eq!(j["code"].as_str(), Some(code), "{what}: {j}");
    };

    let (st, before) = start(occ[0], json!({ "rating_overall": 4 })).await;
    assert_eq!(st, StatusCode::CREATED, "{before}");
    let admin = RequestCtx::user(w.tenant, ActorId(w.id["admin"]));
    let k = &w.s.kernel;
    k.set_tenant_setting(&admin, "feedback.form", json!("short"))
        .await
        .unwrap();
    let id = before["id"].as_str().unwrap();
    assert_eq!(
        w.get("child", id).await.1["form"],
        json!("full"),
        "A STARTED FEEDBACK KEEPS ITS FORM"
    );
    refused(
        w.complete("child", id).await,
        "command.field_required",
        "THE FULL FORM ASKS",
    );

    refused(
        start(occ[2], json!({})).await,
        "session_feedback.not_offered",
        "NOT BY VIDEO",
    );
    refused(
        start(occ[1], json!({ "rating_overall": 4 })).await,
        "session_feedback.not_on_form",
        "OFF THE FORM",
    );
    let long = json!({ "message_to_provider": "a".repeat(501) });
    refused(
        start(occ[1], long).await,
        "session_feedback.message_too_long",
        "TOO LONG",
    );
    let (st, j) = start(occ[1], json!({ "form": "full" })).await;
    assert!(!st.is_success(), "THE PUPIL CHOSE THE FORM: {j}");
    let (st, row) = start(occ[1], json!({})).await;
    assert_eq!(st, StatusCode::CREATED, "{row}");
    assert_eq!(row["form"], json!("short"), "THE AGENCY'S FORM");
    let id = row["id"].as_str().unwrap();
    let at_most = json!({ "message_to_provider": "a".repeat(500) });
    let (st, row) = w.patch("child", id, &row["version"], at_most).await;
    assert_eq!(st, StatusCode::OK, "{row}");
    let empty = json!({ "message_to_provider": null });
    let (st, row) = w.patch("child", id, &row["version"], empty).await;
    assert_eq!(st, StatusCode::OK, "{row}");
    refused(
        w.patch("child", id, &row["version"], json!({ "rating_clarity": 2 }))
            .await,
        "session_feedback.not_on_form",
        "OFF THE FORM, LATER",
    );
    let (st, j) = w.complete("child", id).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "AN EMPTY SHORT FEEDBACK IS COMPLETE: {j}"
    );
}

/// Staff in scope correct a complete feedback with their own command: it stays complete, keeps what its form asks, and
/// its history shows the correction. The pupil, their guardian, another site's staff and the tutor it is about, staff
/// of the site or not, cannot, and a plain update stays refused for everyone.
#[tokio::test]
async fn staff_correct_a_complete_feedback_and_nobody_else() {
    let Some(w) = world().await else { return };
    let occ = w.session("tutor", "child", "2026-03-02T10:00:00Z").await;
    let (st, row) = w
        .create("child", w.body(occ, "tutor", "child", complete()))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{row}");
    let id = row["id"].as_str().unwrap().to_string();
    let path = format!("/v1/records/session_feedback/{id}/correct");
    let correct = async |who: &str, version: &J, mut body: J| {
        body["version"] = version.clone();
        body["inputs"] = json!({ "reason": "mistake" });
        w.call("POST", &path, who, Some(body)).await
    };
    let better = json!({ "rating_overall": 2, "message_to_provider": "Thank you both" });
    let (st, j) = correct("coord_a", &row["version"], better.clone()).await;
    assert!(!st.is_success(), "A DRAFT IS THE PUPIL'S: {j}");
    let (st, j) = w.complete("child", &id).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (_, row) = w.get("coord_a", &id).await;
    let version = &row["version"];

    for who in ["child", "parent", "tutor", "coord_b", "child2", "other"] {
        let (st, j) = correct(who, version, better.clone()).await;
        assert!(!st.is_success(), "ONLY STAFF IN SCOPE CORRECT ({who}): {j}");
    }
    for who in ["child", "coord_a", "manager"] {
        let (st, j) = w.patch(who, &id, version, better.clone()).await;
        assert_eq!(
            st,
            StatusCode::CONFLICT,
            "A PLAIN UPDATE STAYS CLOSED ({who}): {j}"
        );
        assert_eq!(j["code"].as_str(), Some("field.locked"), "{who}: {j}");
    }
    let coordinates = async |who: &str, site: Uuid| {
        let who = ActorId(w.id[who]);
        w.db.bootstrap_member(w.tenant, who, site, "coordinator", &[site])
            .await
    };
    let (_, before) = w.get("coord_a", &id).await;
    let message = json!({ "message_to_provider": null });
    // The tutor it is about, and the pupil's guardian, coordinate this very site: what the pupil said stays.
    coordinates("tutor", w.site_a).await;
    coordinates("parent", w.site_a).await;
    let (st, j) = correct("tutor", version, message.clone()).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::CONFLICT, Some("session_feedback.own_session")),
        "ITS OWN TUTOR CORRECTED IT: {j}"
    );
    let (st, j) = correct("parent", version, message.clone()).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "THE PUPIL'S GUARDIAN: {j}");
    for who in ["tutor", "parent"] {
        let (_, j) = w.get(who, &id).await;
        assert_eq!(j["_can"]["correct"], json!(false), "{who}'s flag");
    }
    // The pupil who may act for a coordinator is still the pupil; staff acting for the pupil do not speak for them.
    for (who, of) in [("child", "coord_a"), ("coord_a", "child")] {
        w.db.exec(&format!(
            "INSERT INTO delegations (tenant_id, id, actor_id, subject_id, org_unit_id)
             VALUES ('{}', '{}', '{}', '{}', '{}')",
            w.tenant.0,
            Uuid::new_v4(),
            w.id[who],
            w.id[of],
            w.site_a
        ))
        .await;
    }
    for (who, of, what) in [
        ("child", "coord_a", "THE PUPIL ACTING FOR A COORDINATOR"),
        ("coord_a", "child", "STAFF ACTING FOR THE PUPIL"),
    ] {
        let mut body = message.clone();
        body["version"] = version.clone();
        body["inputs"] = json!({ "reason": "mistake" });
        let (st, j) = w.call_for("POST", &path, who, Some(of), Some(body)).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (
                StatusCode::CONFLICT,
                Some("session_feedback.staff_corrects")
            ),
            "{what}: {j}"
        );
    }
    let (_, now) = w.get("coord_a", &id).await;
    assert_eq!(now, before, "nothing changed");

    // It says why.
    for inputs in [json!({}), json!({ "reason": "other" })] {
        let mut body = message.clone();
        body["version"] = version.clone();
        body["inputs"] = inputs.clone();
        let (st, j) = w.call("POST", &path, "coord_a", Some(body)).await;
        assert!(!st.is_success(), "WITHOUT A REASON ({inputs}): {j}");
    }
    let (st, j) = correct("coord_a", version, json!({ "rating_clarity": null })).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("session_feedback.answer_needed")
        ),
        "THE FORM STILL ASKS: {j}"
    );
    let (st, j) = correct("coord_a", version, json!({ "status": "draft" })).await;
    assert!(!st.is_success(), "ONLY ITS ANSWERS: {j}");

    let (st, j) = correct("coord_a", version, better).await;
    assert_eq!(st, StatusCode::OK, "A COORDINATOR CORRECTS: {j}");
    let again = json!({ "rating_overall": 3 });
    let (st, j) = correct("manager", &j["version"], again).await;
    assert_eq!(st, StatusCode::OK, "A MANAGER CORRECTS: {j}");
    let (_, j) = w.get("child", &id).await;
    let seen = [
        &j["status"],
        &j["rating_overall"],
        &j["message_to_provider"],
        &j["rating_manner"],
    ];
    assert_eq!(
        json!(seen),
        json!(["complete", 3, "Thank you both", 4]),
        "{j}"
    );
    let path = format!("/v1/history/session_feedback/{id}");
    let (st, h) = w.call("GET", &path, "coord_a", None).await;
    assert_eq!(st, StatusCode::OK, "{h}");
    let kept = h["items"].as_array().unwrap().iter();
    let kept: Vec<_> = kept.filter(|e| e["action"] == "correct").collect();
    let mine = kept.iter().filter(|e| e["by_me"] == json!(true)).count();
    assert_eq!(
        (kept.len(), mine),
        (2, 1),
        "THE CORRECTION IS RECORDED: {h}"
    );
    for e in kept {
        assert_eq!(e["inputs"]["reason"], json!("mistake"), "AND WHY: {e}");
    }
}

/// Reading a feedback and coordinating another site give no right to correct it: an agency whose policies let every
/// tutor read them keeps the coordinators' own reach.
#[tokio::test]
async fn a_reader_who_coordinates_another_site_corrects_nothing() {
    let Some(w) = world().await else { return };
    let occ = w.session("tutor", "child", "2026-03-02T10:00:00Z").await;
    let (_, row) = w
        .create("child", w.body(occ, "tutor", "child", complete()))
        .await;
    let id = row["id"].as_str().unwrap().to_string();
    assert_eq!(w.complete("child", &id).await.0, StatusCode::OK);
    let own_set = format!(
        "{}\n{}",
        w.s.manifest.policies,
        r#"
permit (principal in Role::"tutor", action == Action::"view", resource is SessionFeedback)
when { resource.tenant == principal.tenant && resource.status == "complete" };
"#
    );
    let admin = RequestCtx::user(w.tenant, ActorId(w.id["admin"]));
    w.s.kernel.publish_policies(&admin, &own_set).await.unwrap();
    let who = ActorId(w.id["tutor2"]);
    w.db.bootstrap_member(w.tenant, who, w.site_b, "coordinator", &[w.site_b])
        .await;
    let (st, row) = w.get("tutor2", &id).await;
    assert_eq!(st, StatusCode::OK, "{row}");
    let body = json!({
        "version": row["version"], "message_to_provider": null, "inputs": { "reason": "mistake" }
    });
    let path = format!("/v1/records/session_feedback/{id}/correct");
    let (st, j) = w.call("POST", &path, "tutor2", Some(body)).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "ANOTHER SITE'S COORDINATOR: {j}");
}

/// k-offline-queue: a pupil's feedback sent again with its replay key, after an answer the phone never got, makes one
/// record: the first answer again (200, not 201). The same key with another body is refused, and another tenant's
/// pupil with the same key name makes their own record, apart.
#[tokio::test]
async fn a_feedback_sent_again_with_its_key_is_created_once() {
    let Some(w) = world().await else { return };
    let occ = w.session("tutor", "child", "2026-03-02T10:00:00Z").await;
    let path = "/v1/records/session_feedback";
    let body = w.body(occ, "tutor", "child", complete());
    let (st, first) = w
        .send(
            "POST",
            path,
            "child",
            None,
            Some("fb-1"),
            Some(body.clone()),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{first}");
    let (st, again) = w
        .send(
            "POST",
            path,
            "child",
            None,
            Some("fb-1"),
            Some(body.clone()),
        )
        .await;
    assert_eq!(
        (st, &again),
        (StatusCode::OK, &first),
        "OFFLINE: A RESENT CREATE IS CREATED AGAIN"
    );
    assert_eq!(
        w.listed("child").await,
        vec![first["id"].as_str().unwrap().to_string()],
        "OFFLINE: A REPLAY MAKES A SECOND RECORD"
    );
    // One write's result is kept bare, as an image from before this change keeps and reads it (a rolling deploy, a
    // rollback): never a list of one.
    assert_eq!(
        w.db.scalar(&format!(
            "SELECT count(*) FROM command_replays WHERE tenant_id = '{}' AND replay_key = 'fb-1' \
             AND jsonb_typeof(result) = 'object'",
            w.tenant.0
        ))
        .await,
        1,
        "OFFLINE: ONE WRITE'S RESULT IS KEPT AS A LIST"
    );
    let mut other = body.clone();
    other["message_to_provider"] = json!("Another text");
    let (st, j) = w
        .send("POST", path, "child", None, Some("fb-1"), Some(other))
        .await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("command.replay_mismatch")
        ),
        "OFFLINE: ONE KEY FOR TWO CREATES: {j}"
    );
    // A replay is answered only to a caller who still sees the record: the feedback moves to another pupil (seeded as
    // the database owner: no route moves it), and the pupil's replay is the answer for a record they never saw.
    w.db.exec(&format!(
        "UPDATE session_feedback SET beneficiary_id = '{}' WHERE tenant_id = '{}' AND id = '{}'",
        w.id["child2"],
        w.tenant.0,
        first["id"].as_str().unwrap()
    ))
    .await;
    let (st, j) = w
        .send("POST", path, "child", None, Some("fb-1"), Some(body))
        .await;
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::NOT_FOUND, &json!("record.not_found")),
        "OFFLINE: A REPLAYED CREATE IS ANSWERED OUT OF VIEW: {j}"
    );
}
