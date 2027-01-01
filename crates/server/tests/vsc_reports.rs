//! Service-commitment reports (`packs/tutoring/blueprints/vsc_report.yaml`, back office D15) over HTTP on a real
//! database: staff open a report for a person who serves a commitment, the person fills it in and submits it, staff
//! in scope validate it or send it back, nobody validates, sends back or deletes a report about themselves, and a
//! deleted report reads like an unknown id to everyone. Probes: another tutor, a guardian of the person, a pupil, a
//! coordinator of another site and another agency read it like an unknown id and cannot write it; the system timer
//! cannot write it nor read a deleted one, nor can the person; the person cannot set the period, their own name, the site or the state.
//! Every refusal follows the positive case on the same data.
#![cfg(feature = "testkit")]

use std::collections::BTreeMap;
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{
    ActorId, Cause, Clock, ListQuery, Record, RecordId, Records, RequestCtx, TenantId, Uuid, Value,
};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

/// `tutor` (the person who serves), `tutor2`, `parent` (a guardian of `tutor`), `child` and `coord_a` are at site A;
/// `coord_self` manages site A and also serves there (a tutor membership); `coord_b` manages site B; `manager` the
/// network; `tester` runs the test timers; `other` manages another agency.
const PEOPLE: [&str; 10] = [
    "manager",
    "coord_a",
    "coord_self",
    "coord_b",
    "tutor",
    "tutor2",
    "parent",
    "child",
    "tester",
    "other",
];

const PATH: &str = "/v1/records/vsc_report";

struct W {
    s: Shared,
    db: TestDb,
    tenant: TenantId,
    site_a: Uuid,
    site_b: Uuid,
    other_site: Uuid,
    tok: BTreeMap<&'static str, String>,
    id: BTreeMap<&'static str, Uuid>,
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
    let members: [(&str, Uuid, &str, Vec<Uuid>); 11] = [
        ("manager", net, "manager", vec![]),
        ("coord_a", site_a, "coordinator", vec![site_a]),
        ("coord_self", site_a, "coordinator", vec![site_a]),
        ("coord_self", site_a, "tutor", vec![]),
        ("coord_b", site_b, "coordinator", vec![site_b]),
        ("tutor", site_a, "tutor", vec![]),
        ("tutor2", site_a, "tutor", vec![]),
        ("parent", site_a, "parent", vec![]),
        ("child", site_a, "learner", vec![]),
        ("tester", net, "test_admin", vec![]),
        ("tester", net, "coordinator", vec![net]),
    ];
    for (who, unit, role, scope) in &members {
        db.bootstrap_member(tenant, ActorId(id[who]), *unit, role, scope)
            .await;
    }
    db.exec(&format!(
        "UPDATE memberships SET children = '[\"{}\"]' WHERE tenant_id = '{}' AND actor_id = '{}'",
        id["tutor"], tenant.0, id["parent"]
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
        other_site,
        tok,
        id,
    })
}

impl W {
    async fn call(&self, method: &str, path: &str, who: &str, body: Option<J>) -> (StatusCode, J) {
        self.call_for(method, path, who, None, body).await
    }

    /// A request as `who`, acting for `acting_for` when given (the `X-Acting-For` header).
    async fn call_for(
        &self,
        method: &str,
        path: &str,
        who: &str,
        acting_for: Option<&str>,
        body: Option<J>,
    ) -> (StatusCode, J) {
        let mut b = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {}", self.tok[who]));
        if let Some(s) = acting_for {
            b = b.header("x-acting-for", self.id[s].to_string());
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

    /// The body of a report about `person` at site A over the first half of March 2026, with `extra` merged in.
    fn body(&self, person: &str, extra: J) -> J {
        let mut b = json!({
            "person_id": self.id[person],
            "site_id": self.site_a,
            "period_starts_on": "2026-03-01",
            "period_ends_on": "2026-03-15",
        });
        for (k, v) in extra.as_object().unwrap() {
            b[k] = v.clone();
        }
        b
    }

    async fn create(&self, who: &str, body: J) -> (StatusCode, J) {
        self.call("POST", PATH, who, Some(body)).await
    }

    /// A report about `person` opened by `coord_a`; its id.
    async fn opened(&self, person: &str) -> String {
        let (st, j) = self.create("coord_a", self.body(person, json!({}))).await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        assert_eq!(j["status"], "to_enter", "{j}");
        j["id"].as_str().unwrap().to_string()
    }

    /// A report about `person`, filled in and submitted by them; its id.
    async fn submitted(&self, person: &str) -> String {
        let id = self.opened(person).await;
        let (_, row) = self.get(person, &id).await;
        let (st, j) = self.patch(person, &id, &row["version"], answers()).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let (st, j) = self.cmd(person, &id, "hand_in", json!({})).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        id
    }

    async fn get(&self, who: &str, id: &str) -> (StatusCode, J) {
        self.call("GET", &format!("{PATH}/{id}"), who, None).await
    }

    async fn patch(&self, who: &str, id: &str, version: &J, mut body: J) -> (StatusCode, J) {
        body["version"] = version.clone();
        self.call("PATCH", &format!("{PATH}/{id}"), who, Some(body))
            .await
    }

    async fn cmd(&self, who: &str, id: &str, command: &str, inputs: J) -> (StatusCode, J) {
        self.call(
            "POST",
            &format!("{PATH}/{id}/{command}"),
            who,
            Some(json!({ "inputs": inputs })),
        )
        .await
    }

    /// Ids of the reports `who` lists, sorted.
    async fn listed(&self, who: &str) -> Vec<String> {
        let (st, j) = self
            .call("GET", &format!("{PATH}?limit=100"), who, None)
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

    /// The stored state of a report, read past every policy.
    async fn status(&self, id: &str) -> String {
        let n = self
            .db
            .scalar(&format!(
                "SELECT array_position(ARRAY['to_enter', 'submitted', 'validated', 'deleted'], status)::int8 \
                 FROM vsc_reports WHERE tenant_id = '{}' AND id = '{id}'",
                self.tenant.0
            ))
            .await;
        ["to_enter", "submitted", "validated", "deleted"][(n - 1) as usize].to_string()
    }

    async fn rows(&self) -> i64 {
        self.db.count(self.tenant, "vsc_reports").await
    }

    /// Asserts `who` reads `id` like an unknown id (same status and body) and does not list it.
    async fn hidden_from(&self, who: &str, id: &str) {
        let unknown = Uuid::new_v4().to_string();
        let (h, u) = (self.get(who, id).await, self.get(who, &unknown).await);
        assert_eq!(
            h.0,
            StatusCode::NOT_FOUND,
            "{who} reads the report: {}",
            h.1
        );
        assert_eq!(h, u, "{who}: the report reads unlike an unknown id");
        assert!(
            !self.listed(who).await.contains(&id.to_string()),
            "{who} lists the report"
        );
    }
}

fn answers() -> J {
    json!({ "hours": 48, "activities": "Homework help, two afternoons a week", "difficulties": null })
}

/// The person, the coordinators of the site and the manager read and list a report; another tutor, a guardian of
/// the person, a pupil, a coordinator of another site and another agency read it like an unknown id and do not list
/// it. The system timer neither reads nor writes it.
#[tokio::test]
async fn only_the_person_and_staff_in_scope_read_it() {
    let Some(w) = world().await else { return };
    let id = w.opened("tutor").await;
    for who in ["tutor", "coord_a", "coord_self", "manager"] {
        let (st, j) = w.get(who, &id).await;
        assert_eq!(
            (st, &j["person_id"]),
            (StatusCode::OK, &json!(w.id["tutor"])),
            "{who} reads the report: {j}"
        );
        assert_eq!(w.listed(who).await, vec![id.clone()], "{who} lists it");
    }
    for who in ["tutor2", "parent", "child", "coord_b", "other"] {
        w.hidden_from(who, &id).await;
    }
    // The timer principal reads every record of the agency but these, and changes none of them.
    let timer = RequestCtx::system(w.tenant, Cause::Timer);
    let rid = RecordId(Uuid::parse_str(&id).unwrap());
    assert!(
        w.s.kernel.get(&timer, "vsc_reports", rid).await.is_err(),
        "the timer reads a report"
    );
    let all =
        w.s.kernel
            .list(&timer, "vsc_reports", ListQuery::default())
            .await
            .unwrap_or_default();
    assert!(all.is_empty(), "the timer lists a report: {all:?}");
    let r =
        w.s.kernel
            .command(
                &timer,
                "vsc_reports",
                rid,
                "discard",
                Record::new(),
                Record::new(),
            )
            .await;
    assert!(r.is_err(), "the timer deleted a report: {r:?}");
    assert_eq!(w.status(&id).await, "to_enter");
}

/// Staff in scope open a report; the person, another tutor, a guardian, a pupil, a coordinator of another site and
/// another agency cannot. The person named must hold a tutor membership; the period may be one day, never
/// backwards.
#[tokio::test]
async fn staff_in_scope_open_reports_for_people_who_serve() {
    let Some(w) = world().await else { return };
    for who in ["tutor", "tutor2", "parent", "child", "coord_b", "other"] {
        let (st, j) = w.create(who, w.body("tutor", answers())).await;
        assert!(!st.is_success(), "{who} opened a report: {j}");
    }
    // Another agency cannot even name its own site for our person.
    let mut theirs = w.body("tutor", json!({}));
    theirs["site_id"] = json!(w.other_site);
    let (st, j) = w.create("other", theirs).await;
    assert!(!st.is_success(), "another agency opened a report: {j}");
    // Only someone who serves: not a pupil, a guardian or an unknown id.
    for who in ["child", "parent"] {
        let (st, j) = w.create("coord_a", w.body(who, json!({}))).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Some("vsc_report.person_not_eligible")
            ),
            "a report about {who}: {j}"
        );
    }
    // Someone who serves at site A, in a report at site B (the manager may write at both).
    let mut elsewhere = w.body("tutor", json!({}));
    elsewhere["site_id"] = json!(w.site_b);
    let (st, j) = w.create("manager", elsewhere).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("vsc_report.person_not_eligible")
        ),
        "a report about someone at another site: {j}"
    );
    let mut ghost = w.body("tutor", json!({}));
    ghost["person_id"] = json!(Uuid::new_v4());
    let (st, j) = w.create("coord_a", ghost).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("vsc_report.person_not_eligible")
        ),
        "a report about an unknown id: {j}"
    );
    // A backwards period.
    let (st, j) = w
        .create(
            "coord_a",
            w.body("tutor", json!({ "period_ends_on": "2026-02-28" })),
        )
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("vsc_report.period")),
        "{j}"
    );
    // A coordinator of site A cannot open one at site B.
    let mut at_b = w.body("tutor", json!({}));
    at_b["site_id"] = json!(w.site_b);
    let (st, j) = w.create("coord_a", at_b).await;
    assert!(!st.is_success(), "coord_a opened a report at site B: {j}");
    assert_eq!(w.rows().await, 0, "a refused write left a row");
    // The positive cases: a one-day period, by the site's coordinator and by the manager.
    let (st, j) = w
        .create(
            "coord_a",
            w.body("tutor", json!({ "period_ends_on": "2026-03-01" })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let (st, j) = w.create("manager", w.body("tutor2", json!({}))).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    assert_eq!(w.rows().await, 2);
}

/// The person writes their answers and submits; nobody else submits (subject_only). The person cannot change the
/// period, who the report is about, its site or its state; once submitted it is read-only.
#[tokio::test]
async fn only_the_person_submits_their_own() {
    let Some(w) = world().await else { return };
    let id = w.opened("tutor").await;
    let (_, row) = w.get("tutor", &id).await;
    // Submitting needs the hours and what was done.
    let (st, j) = w.cmd("tutor", &id, "hand_in", json!({})).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::CONFLICT, Some("command.field_required")),
        "an empty report was submitted: {j}"
    );
    // The person sets only their answers: not the period, their name, the site or the state (self-grant probes).
    for body in [
        json!({ "period_starts_on": "2026-01-01" }),
        json!({ "person_id": w.id["tutor2"] }),
        json!({ "site_id": w.site_b }),
        json!({ "status": "validated" }),
        json!({ "validated_at": "2026-03-16T10:00:00Z" }),
    ] {
        let (st, j) = w.patch("tutor", &id, &row["version"], body.clone()).await;
        assert!(!st.is_success(), "the person set {body}: {j}");
    }
    // Nobody else writes the person's answers but staff in scope; outsiders read it like an unknown id.
    for who in ["tutor2", "parent", "coord_b", "other"] {
        let (h, u) = (
            w.patch(who, &id, &row["version"], answers()).await,
            w.patch(who, &Uuid::new_v4().to_string(), &row["version"], answers())
                .await,
        );
        assert_eq!(h, u, "{who} wrote the person's report: {}", h.1);
    }
    let (st, row) = w.patch("tutor", &id, &row["version"], answers()).await;
    assert_eq!(st, StatusCode::OK, "{row}");
    // Submitting is the person's own act: not their coordinator, not the manager.
    for who in ["coord_a", "manager"] {
        let (st, j) = w.cmd(who, &id, "hand_in", json!({})).await;
        assert!(!st.is_success(), "{who} submitted the person's report: {j}");
    }
    let (st, j) = w.cmd("tutor", &id, "hand_in", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(j["status"], "submitted", "{j}");
    assert!(j["submitted_at"].is_string(), "{j}");
    // Submitted: read-only for everyone, the person and staff alike.
    for who in ["tutor", "coord_a"] {
        let (st, j) = w
            .patch(who, &id, &j["version"], json!({ "hours": 1 }))
            .await;
        assert_eq!(
            (st, j["code"].as_str()),
            (StatusCode::CONFLICT, Some("lifecycle.read_only")),
            "{who} changed a submitted report: {j}"
        );
    }
}

/// Staff in scope validate a submitted report or send it back with a reason; the person, and a coordinator who is
/// the person, cannot (`vsc_report.own_report`); outsiders read it like an unknown id. A sent-back report is open
/// to the person again; a validated one is final.
#[tokio::test]
async fn staff_validate_and_nobody_their_own() {
    let Some(w) = world().await else { return };
    let id = w.submitted("tutor").await;
    let own = w.submitted("coord_self").await;
    // Nobody validates, sends back or deletes a report about themselves.
    for (who, rid) in [("tutor", &id), ("coord_self", &own)] {
        for (c, inputs) in [
            ("approve", json!({})),
            ("send_back", json!({ "reason": "incomplete" })),
            ("discard", json!({})),
        ] {
            let (st, j) = w.cmd(who, rid, c, inputs).await;
            assert_eq!(
                (st, j["code"].as_str()),
                (StatusCode::CONFLICT, Some("vsc_report.own_report")),
                "{who} ran {c} on their own report: {j}"
            );
        }
        assert_eq!(w.status(rid).await, "submitted");
    }
    // Outsiders: like an unknown id.
    for who in ["tutor2", "parent", "child", "coord_b", "other"] {
        let (h, u) = (
            w.cmd(who, &id, "approve", json!({})).await,
            w.cmd(who, &Uuid::new_v4().to_string(), "approve", json!({}))
                .await,
        );
        assert_eq!(h.0, StatusCode::NOT_FOUND, "{who} validated: {}", h.1);
        assert_eq!(h, u, "{who}: validate reads unlike an unknown id");
    }
    assert_eq!(w.status(&id).await, "submitted");
    // Send back needs a reason; "other" needs a detail.
    let (st, j) = w.cmd("coord_a", &id, "send_back", json!({})).await;
    assert!(!st.is_success(), "sent back with no reason: {j}");
    let (st, j) = w
        .cmd("coord_a", &id, "send_back", json!({ "reason": "other" }))
        .await;
    assert!(!st.is_success(), "sent back for other with no detail: {j}");
    let (st, j) = w
        .cmd(
            "coord_a",
            &id,
            "send_back",
            json!({ "reason": "inaccurate" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        (&j["status"], &j["returned_reason"], &j["submitted_at"]),
        (&json!("to_enter"), &json!("inaccurate"), &J::Null),
        "{j}"
    );
    // Open again: the person corrects and submits; another coordinator of the site validates; the manager validates
    // the coordinator's own report.
    let (st, j) = w
        .patch("tutor", &id, &j["version"], json!({ "hours": 40 }))
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = w.cmd("tutor", &id, "hand_in", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = w.cmd("coord_self", &id, "approve", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(j["status"], "validated", "{j}");
    assert!(j["validated_at"].is_string(), "{j}");
    let (st, j) = w.cmd("manager", &own, "approve", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // Validated is final: no send back, no delete, no change.
    for (c, inputs) in [
        ("send_back", json!({ "reason": "incomplete" })),
        ("discard", json!({})),
        ("approve", json!({})),
    ] {
        let (st, j) = w.cmd("coord_a", &id, c, inputs).await;
        assert_eq!(st, StatusCode::CONFLICT, "{c} on a validated report: {j}");
    }
    assert_eq!(w.status(&id).await, "validated");
}

/// Staff delete a report that is not validated; it then reads like an unknown id to the person and the timer, and
/// staff see it as deleted, frozen. The bulk route runs `validate` and `delete` item by item with the same checks: the
/// caller's own report, another site's report and an unknown id are each refused with their own reason.
#[tokio::test]
async fn delete_hides_the_report_and_bulk_runs_the_same_checks() {
    let Some(w) = world().await else { return };
    let gone = w.opened("tutor").await;
    let (st, j) = w.cmd("coord_a", &gone, "discard", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(w.status(&gone).await, "deleted");
    // The person no longer sees it; staff who may see it still do, as deleted (they deleted it from their view).
    w.hidden_from("tutor", &gone).await;
    for who in ["coord_a", "manager"] {
        let (st, j) = w.get(who, &gone).await;
        assert_eq!(
            (st, &j["status"]),
            (StatusCode::OK, &json!("deleted")),
            "{who}: {j}"
        );
        // Nothing more happens to it: no update, no command.
        let (st, j) = w
            .patch(who, &gone, &j["version"], json!({ "hours": 1 }))
            .await;
        assert_eq!(
            st,
            StatusCode::CONFLICT,
            "{who} changed a deleted report: {j}"
        );
        let (st, j) = w.cmd(who, &gone, "discard", json!({})).await;
        assert_eq!(st, StatusCode::CONFLICT, "{who} deleted it again: {j}");
    }
    let timer = RequestCtx::system(w.tenant, Cause::Timer);
    let rid = RecordId(Uuid::parse_str(&gone).unwrap());
    assert!(
        w.s.kernel.get(&timer, "vsc_reports", rid).await.is_err(),
        "the timer reads a deleted report"
    );
    let all =
        w.s.kernel
            .list(&timer, "vsc_reports", ListQuery::default())
            .await
            .unwrap();
    assert!(all.is_empty(), "the timer lists a deleted report: {all:?}");
    // Bulk validate as coord_self: two of the site's reports, their own, and an unknown id.
    let (a, b) = (w.submitted("tutor").await, w.submitted("tutor2").await);
    let own = w.submitted("coord_self").await;
    let ghost = Uuid::new_v4().to_string();
    let items = json!({ "items": [{ "id": a }, { "id": own }, { "id": ghost }, { "id": b }] });
    let (st, job) = w
        .call(
            "POST",
            "/v1/bulk/vsc_report/approve",
            "coord_self",
            Some(items),
        )
        .await;
    assert_eq!(st, StatusCode::ACCEPTED, "{job}");
    let (st, ran) = w.call("POST", "/test/timers/run", "tester", None).await;
    assert_eq!(st, StatusCode::OK, "{ran}");
    let status = format!("/v1/bulk/vsc_report/jobs/{}", job["id"].as_str().unwrap());
    let (st, j) = w.call("GET", &status, "coord_self", None).await;
    assert_eq!((st, &j["state"]), (StatusCode::OK, &json!("done")), "{j}");
    let outcome = |i: usize| {
        (
            j["results"][i]["outcome"].clone(),
            j["results"][i]["code"].clone(),
        )
    };
    assert_eq!(outcome(0), (json!("ok"), J::Null), "{j}");
    assert_eq!(
        outcome(1),
        (json!("refused"), json!("vsc_report.own_report")),
        "{j}"
    );
    assert_eq!(
        outcome(2),
        (json!("refused"), json!("record.not_found")),
        "{j}"
    );
    assert_eq!(outcome(3), (json!("ok"), J::Null), "{j}");
    assert_eq!(
        (w.status(&a).await, w.status(&b).await, w.status(&own).await),
        ("validated".into(), "validated".into(), "submitted".into())
    );
    // Bulk delete as coord_b: site A's report is unknown to them, item by item.
    let c = w.opened("tutor").await;
    let (st, job) = w
        .call(
            "POST",
            "/v1/bulk/vsc_report/discard",
            "coord_b",
            Some(json!({ "items": [{ "id": c }] })),
        )
        .await;
    assert_eq!(st, StatusCode::ACCEPTED, "{job}");
    w.call("POST", "/test/timers/run", "tester", None).await;
    let status = format!("/v1/bulk/vsc_report/jobs/{}", job["id"].as_str().unwrap());
    let (_, j) = w.call("GET", &status, "coord_b", None).await;
    assert_eq!(
        (&j["results"][0]["outcome"], &j["results"][0]["code"]),
        (&json!("refused"), &json!("record.not_found")),
        "{j}"
    );
    assert_eq!(w.status(&c).await, "to_enter");
    // The positive case: the site's coordinator deletes it in bulk.
    let (st, job) = w
        .call(
            "POST",
            "/v1/bulk/vsc_report/discard",
            "coord_a",
            Some(json!({ "items": [{ "id": c }] })),
        )
        .await;
    assert_eq!(st, StatusCode::ACCEPTED, "{job}");
    w.call("POST", "/test/timers/run", "tester", None).await;
    assert_eq!(w.status(&c).await, "deleted");
}

/// Reach side effect (wall checklist): a report names its person (`User`) at a site under a closure, so it counts in
/// the kernel's reach of that person like their memberships do. With a report about the person at site A, the
/// site's coordinator still writes the person's memberships at site A; it fails closed only for a writer whose scope
/// does not cover the report's site, as the person's site A membership already does.
#[tokio::test]
async fn a_report_keeps_the_person_in_reach_of_their_site() {
    let Some(w) = world().await else { return };
    w.submitted("tutor").await;
    let (st, j) = w
        .call(
            "POST",
            "/v1/records/membership",
            "coord_a",
            Some(json!({ "actor_id": w.id["tutor"], "org_unit_id": w.site_a, "role": "referent", "scope": [] })),
        )
        .await;
    assert_eq!(
        st,
        StatusCode::CREATED,
        "coord_a lost reach of the person: {j}"
    );
}

/// Review of D15 (SHOULD 1): the four-eyes guard reads the actor, not the subject. `coord_self`, acting for `coord_a`
/// through a delegation, may see and edit `coord_a`'s reports at site A, so only the guard stops them approving,
/// sending back or discarding the report about themselves (409); acting for `coord_a`, they approve another
/// person's report.
#[tokio::test]
async fn acting_for_someone_never_approves_ones_own_report() {
    let Some(w) = world().await else { return };
    let own = w.submitted("coord_self").await;
    let theirs = w.submitted("tutor").await;
    w.s.kernel
        .create(
            &RequestCtx::user(w.tenant, ActorId(w.id["tester"])),
            "delegations",
            Record::from([
                ("actor_id".to_string(), Value::Uuid(w.id["coord_self"])),
                ("subject_id".to_string(), Value::Uuid(w.id["coord_a"])),
                ("org_unit_id".to_string(), Value::Uuid(w.site_a)),
                ("until".to_string(), Value::Null),
            ]),
        )
        .await
        .expect("delegation");
    for (c, inputs) in [
        ("approve", json!({})),
        ("send_back", json!({ "reason": "incomplete" })),
        ("discard", json!({})),
    ] {
        let (st, j) = w
            .call_for(
                "POST",
                &format!("{PATH}/{own}/{c}"),
                "coord_self",
                Some("coord_a"),
                Some(json!({ "inputs": inputs })),
            )
            .await;
        assert_eq!(
            (st, j["code"].as_str()),
            (StatusCode::CONFLICT, Some("vsc_report.own_report")),
            "{c} of one's own report while acting for coord_a: {j}"
        );
    }
    assert_eq!(w.status(&own).await, "submitted");
    // The positive case on the same delegation: another person's report.
    let (st, j) = w
        .call_for(
            "POST",
            &format!("{PATH}/{theirs}/approve"),
            "coord_self",
            Some("coord_a"),
            Some(json!({ "inputs": {} })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(w.status(&theirs).await, "validated");
}

/// Review of D15 (SHOULD 3): `difficulties` is the person's own free text, read only by the person and managers
/// (`view_internal`). Coordinators read the report with it masked, and cannot write it (`field.hidden`); the
/// send-back reason stays on the row for the person to see.
#[tokio::test]
async fn difficulties_are_read_by_the_person_and_managers_only() {
    let Some(w) = world().await else { return };
    let id = w.opened("tutor").await;
    let (_, row) = w.get("tutor", &id).await;
    let (st, row) = w
        .patch(
            "tutor",
            &id,
            &row["version"],
            json!({ "hours": 30, "activities": "Reading club", "difficulties": "Hard to travel on Tuesdays" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{row}");
    for who in ["tutor", "manager"] {
        let (st, j) = w.get(who, &id).await;
        assert_eq!(
            (st, j["difficulties"].as_str()),
            (StatusCode::OK, Some("Hard to travel on Tuesdays")),
            "{who} reads the difficulties: {j}"
        );
    }
    for who in ["coord_a", "coord_self"] {
        let (st, j) = w.get(who, &id).await;
        assert_eq!(st, StatusCode::OK, "{who}: {j}");
        assert!(
            j["difficulties"].is_null(),
            "{who} reads the difficulties: {j}"
        );
        assert_eq!(j["hours"], 30, "{who} reads the rest: {j}");
        let (st, j) = w
            .patch(who, &id, &row["version"], json!({ "difficulties": "None" }))
            .await;
        assert_eq!(
            (st, j["code"].as_str(), j["params"]["field"].as_str()),
            (
                StatusCode::FORBIDDEN,
                Some("field.hidden"),
                Some("difficulties")
            ),
            "{who} wrote the difficulties: {j}"
        );
    }
    // The send-back reason is not masked: the person sees why it came back.
    let (st, j) = w.cmd("tutor", &id, "hand_in", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = w
        .cmd(
            "coord_a",
            &id,
            "send_back",
            json!({ "reason": "incomplete" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (_, j) = w.get("tutor", &id).await;
    assert_eq!(j["returned_reason"], "incomplete", "{j}");
    // Known misses (wall checklist): the mask holds in the export, and the field is not filterable. A coordinator's
    // export carries the report without the text; the manager's carries it.
    for (who, shown) in [("coord_a", false), ("manager", true)] {
        let req = Request::builder()
            .method("GET")
            .uri(format!("{PATH}/export.csv"))
            .header("authorization", format!("Bearer {}", w.tok[who]))
            .body(Body::empty())
            .unwrap();
        let resp = app(w.s.clone()).oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "{who} export");
        let csv = String::from_utf8(
            resp.into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .to_vec(),
        )
        .unwrap();
        assert!(csv.contains(&id), "{who}'s export lacks the report: {csv}");
        assert_eq!(
            csv.contains("Hard to travel"),
            shown,
            "{who} exports the difficulties: {csv}"
        );
    }
    // Not filtered by it: a filter on it is refused for everyone (not a declared filter).
    let (st, j) = w
        .call("GET", &format!("{PATH}?f.difficulties=x"), "coord_a", None)
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("list.not_filterable")
        ),
        "coord_a filters on the difficulties: {j}"
    );
}

/// G65: report list rows show the person's name (`person_label`, the individual linked to their user id) and the
/// site's name (`site_label`), read under each reader's own view: a reader who does not see that individual or that
/// site reads null there. The name follows the individual at once (nothing is stored), and the list sorts by it.
#[tokio::test]
async fn report_lists_name_the_person_and_site_under_the_readers_view() {
    let Some(w) = world().await else { return };
    let ind = "/v1/records/individual";
    let id = w.opened("tutor").await;
    let row = |j: &J| -> J {
        j["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == json!(id))
            .cloned()
            .unwrap_or(J::Null)
    };
    let labels = |r: &J| (r["person_label"].clone(), r["site_label"].clone());
    let (_, l) = w.call("GET", PATH, "coord_a", None).await;
    assert_eq!(
        labels(&row(&l)),
        (J::Null, json!("North site")),
        "no individual linked yet: no name: {l}"
    );
    let (st, a) = w
        .call(
            "POST",
            ind,
            "manager",
            Some(json!({ "site_id": w.site_a, "first_name": "Ada", "last_name": "Lovelace", "kind": "tutor",
                         "actor_id": w.id["tutor"] })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{a}");
    let a_id = a["id"].as_str().unwrap().to_string();
    // Each reader of the report reads the name exactly when they read the individual, the site's name exactly when
    // they read the site.
    let mut named = vec![];
    for who in ["coord_a", "coord_self", "manager", "tutor"] {
        let (st, l) = w.call("GET", PATH, who, None).await;
        assert_eq!(st, StatusCode::OK, "{who}: {l}");
        let (sees_person, _) = w.call("GET", &format!("{ind}/{a_id}"), who, None).await;
        let (sees_site, _) = w
            .call(
                "GET",
                &format!("/v1/records/org_unit/{}", w.site_a),
                who,
                None,
            )
            .await;
        let expect = (
            if sees_person == StatusCode::OK {
                json!("Ada Lovelace")
            } else {
                J::Null
            },
            if sees_site == StatusCode::OK {
                json!("North site")
            } else {
                J::Null
            },
        );
        if sees_person == StatusCode::OK {
            named.push(who);
        }
        assert_eq!(
            labels(&row(&l)),
            expect,
            "{who} reads the person's name and the site's only where they read them: {l}"
        );
        for (words, reads) in [("lovelace%20ada", sees_person), ("north", sees_site)] {
            let (_, l) = w.call("GET", &format!("{PATH}?q={words}"), who, None).await;
            let found = row(&l) != J::Null;
            assert_eq!(
                found,
                reads == StatusCode::OK,
                "{who} FINDS ONE by {words}: {l}"
            );
        }
    }
    assert!(
        ["coord_a", "coord_self", "manager"]
            .iter()
            .all(|w| named.contains(w)),
        "staff in scope read the name: {named:?}"
    );
    // Sorted by the name.
    let (st, l) = w
        .call("GET", &format!("{PATH}?sort=person_label"), "coord_a", None)
        .await;
    assert_eq!(st, StatusCode::OK, "{l}");
    assert_eq!(l["items"][0]["person_label"], "Ada Lovelace", "{l}");
    // Renamed: the list follows at once.
    let (st, a2) = w
        .call(
            "PATCH",
            &format!("{ind}/{a_id}"),
            "manager",
            Some(json!({ "first_name": "Augusta", "version": a["version"] })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{a2}");
    let (_, l) = w.call("GET", PATH, "coord_a", None).await;
    assert_eq!(
        row(&l)["person_label"],
        "Augusta Lovelace",
        "the new name: {l}"
    );
    // The individual moved (past the kernel) to site B: coord_a still lists the report but no longer reads the
    // name; the manager does.
    w.db.exec(&format!(
        "UPDATE individuals SET site_id = '{}' WHERE id = '{a_id}'",
        w.site_b
    ))
    .await;
    let (_, l) = w.call("GET", PATH, "coord_a", None).await;
    assert_eq!(
        labels(&row(&l)),
        (J::Null, json!("North site")),
        "a reader who does not see the individual reads no name: {l}"
    );
    for (who, n) in [("coord_a", 0), ("manager", 1)] {
        let (_, l) = w
            .call("GET", &format!("{PATH}?q=lovelace"), who, None)
            .await;
        assert_eq!(
            l["total"],
            json!(n),
            "A NAME {who} DOES NOT READ IS FOUND: {l}"
        );
    }
    let (_, l) = w.call("GET", PATH, "manager", None).await;
    assert_eq!(row(&l)["person_label"], "Augusta Lovelace", "{l}");
    // Who does not see the report lists nothing of it.
    for who in ["tutor2", "coord_b", "other"] {
        w.hidden_from(who, &id).await;
    }
}
