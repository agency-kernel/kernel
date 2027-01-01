//! Background checks (`packs/tutoring/blueprints/background_check.yaml`, k-background-check) over HTTP on a real database:
//! the tutor alone writes their entry, staff in scope decide, nobody decides on their own, and the agency's settings say
//! which documents are accepted and how old. Every refusal follows the positive case on the same data.
#![cfg(feature = "testkit")]

use std::collections::BTreeMap;
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::automations::Automations;
use kernel::testkit::TestDb;
use kernel_api::{
    ActorId, Cause, Clock, ListQuery, PortError, Record, RecordId, Records, RequestCtx, TenantId,
    Uuid, Value,
};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

/// `tutor` (whose check it is), `tutor2`, `parent` and `child` are at site A; `coord_self` coordinates site A and also
/// tutors there; `remote_a` coordinates site A remotely; `coord_b` and `remote_b` the same at
/// site B; `two_roles` tutors at site A and coordinates site B; `admin` changes settings; `other` manages another agency.
const PEOPLE: [&str; 13] = [
    "admin",
    "manager",
    "coord_a",
    "coord_self",
    "coord_b",
    "remote_b",
    "tutor",
    "tutor2",
    "parent",
    "child",
    "remote_a",
    "two_roles",
    "other",
];

const PATH: &str = "/v1/records/background_check";

struct W {
    s: Shared,
    db: TestDb,
    tenant: TenantId,
    site_a: Uuid,
    site_b: Uuid,
    tok: BTreeMap<&'static str, String>,
    id: BTreeMap<&'static str, Uuid>,
}

async fn world() -> Option<W> {
    world_with(&[]).await
}

/// The world on a platform that sets these values.
async fn world_with(platform: &[(&str, J)]) -> Option<W> {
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
    let members: [(&str, Uuid, &str, Vec<Uuid>); 15] = [
        ("admin", net, "manager", vec![net]),
        ("admin", net, "coordinator", vec![net]),
        ("manager", net, "manager", vec![]),
        ("coord_a", site_a, "coordinator", vec![site_a]),
        ("coord_self", site_a, "coordinator", vec![site_a]),
        ("coord_self", site_a, "tutor", vec![]),
        ("coord_b", site_b, "coordinator", vec![site_b]),
        ("remote_b", site_b, "remote_coordinator", vec![site_b]),
        ("tutor", site_a, "tutor", vec![]),
        ("tutor2", site_a, "tutor", vec![]),
        ("parent", site_a, "parent", vec![]),
        ("child", site_a, "learner", vec![]),
        ("remote_a", site_a, "remote_coordinator", vec![site_a]),
        ("two_roles", site_a, "tutor", vec![]),
        ("two_roles", site_b, "coordinator", vec![site_b]),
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
        kernel: Arc::new(
            platform
                .iter()
                .fold(db.kernel(clock.clone()), |k, (key, v)| {
                    k.with_platform_setting(key, v.clone()).unwrap()
                }),
        ),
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

    /// Days before today, as the entry's date.
    fn day(ago: i64) -> String {
        (SystemClock.now(TenantId(Uuid::nil())) - chrono::Duration::days(ago))
            .date_naive()
            .to_string()
    }

    fn entry(&self, person: &str) -> J {
        json!({
            "person_id": self.id[person],
            "site_id": self.site_a,
            "document": "criminal_record",
            "issued_on": Self::day(10),
            "sworn": true,
        })
    }

    async fn create(&self, who: &str, body: J) -> (StatusCode, J) {
        self.call("POST", PATH, who, Some(body)).await
    }

    /// The entry `person` writes; its id.
    async fn entered(&self, person: &str) -> String {
        let (st, j) = self.create(person, self.entry(person)).await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        assert_eq!(j["status"], "to_check", "{j}");
        j["id"].as_str().unwrap().to_string()
    }

    async fn get(&self, who: &str, id: &str) -> (StatusCode, J) {
        self.call("GET", &format!("{PATH}/{id}"), who, None).await
    }

    async fn cmd(&self, who: &str, id: &str, command: &str, inputs: J) -> (StatusCode, J) {
        let path = format!("{PATH}/{id}/{command}");
        self.call("POST", &path, who, Some(json!({ "inputs": inputs })))
            .await
    }

    /// `person` sends the document of the check `id`; the status and the answer.
    async fn upload(&self, who: &str, id: &str) -> (StatusCode, J) {
        self.upload_for(who, None, id).await
    }

    async fn upload_for(&self, who: &str, subject: Option<&str>, id: &str) -> (StatusCode, J) {
        let mut b = Request::builder()
            .method("PUT")
            .uri(format!(
                "{}?name=Extract%20of%20Someone.pdf",
                Self::file(id)
            ))
            .header("authorization", format!("Bearer {}", self.tok[who]));
        if let Some(s) = subject {
            b = b.header("x-acting-for", self.id[s].to_string());
        }
        let req = b.body(Body::from(&b"%PDF-1.7\nextract"[..])).unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    fn file(id: &str) -> String {
        format!("/v1/files/background_check/{id}/document_file")
    }

    /// Files stored for the agency, and checks that still say they have one.
    async fn stored(&self) -> (i64, i64) {
        let said = "SELECT count(*) FROM background_checks WHERE document_file IS NOT NULL OR document_file_at IS NOT NULL";
        (
            self.db.count(self.tenant, "files").await,
            self.db.scalar(said).await,
        )
    }

    async fn setting(&self, key: &str, v: J) {
        let ctx = RequestCtx::user(self.tenant, ActorId(self.id["admin"]));
        let k = &self.s.kernel;
        k.set_tenant_setting(&ctx, key, v).await.unwrap();
    }
}

fn again(ago: i64) -> J {
    json!({ "document": "honorability", "issued_on": W::day(ago), "sworn": true })
}

/// Only the tutor writes the entry, once, and only they correct it; a decision's fields are nobody's to send.
#[tokio::test]
async fn only_the_tutor_writes_the_entry() {
    let Some(w) = world().await else { return };
    for who in [
        "manager", "coord_a", "remote_a", "tutor2", "parent", "child",
    ] {
        let (st, j) = w.create(who, w.entry("tutor")).await;
        // Refused by the policies: a rule of the entry would refuse with 422.
        assert_eq!(st, StatusCode::FORBIDDEN, "{who} WROTE AN ENTRY: {j}");
    }
    for (field, v) in [
        ("status", json!("validated")),
        ("decided_by", json!(w.id["manager"])),
    ] {
        let mut body = w.entry("tutor");
        body[field] = v;
        let (st, j) = w.create("tutor", body).await;
        assert!(st.is_client_error(), "SENT {field}: {st} {j}");
    }
    let mut body = w.entry("tutor");
    body["site_id"] = json!(w.site_b);
    let (st, j) = w.create("tutor", body).await;
    assert!(
        st.is_client_error(),
        "A SITE THEY DO NOT TUTOR AT: {st} {j}"
    );
    let id = w.entered("tutor").await;
    let (st, j) = w.create("tutor", w.entry("tutor")).await;
    assert_eq!(st, StatusCode::CONFLICT, "A SECOND CHECK: {j}");
    for who in [
        "manager", "coord_a", "remote_a", "tutor2", "parent", "other",
    ] {
        let (st, j) = w.cmd(who, &id, "resubmit", again(5)).await;
        assert!(st.is_client_error(), "{who} CHANGED THE ENTRY: {st} {j}");
        let (_, row) = w.get("tutor", &id).await;
        let body = json!({ "document": "honorability", "version": row["version"] });
        let path = format!("{PATH}/{id}");
        let (st, j) = w.call("PATCH", &path, who, Some(body)).await;
        assert!(st.is_client_error(), "{who} EDITED THE ENTRY: {st} {j}");
    }
    for who in ["tutor2", "parent", "child", "other"] {
        let (st, j) = w.get(who, &id).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{who} READ THE ENTRY: {j}");
        let (st, j) = w.call("GET", &format!("{PATH}?limit=10"), who, None).await;
        assert!(
            st == StatusCode::FORBIDDEN || j["items"] == json!([]),
            "{who} LISTED THE ENTRY: {st} {j}"
        );
    }
    let (st, j) = w.cmd("tutor", &id, "resubmit", again(5)).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (_, j) = w.get("tutor", &id).await;
    assert_eq!(
        (&j["document"], &j["issued_on"]),
        (&json!("honorability"), &json!(W::day(5))),
        "{j}"
    );
}

/// A list of tutors says and filters by the checks that wait for a decision, for whoever reads the check itself.
#[tokio::test]
async fn a_list_of_tutors_counts_the_checks_that_wait() {
    let Some(w) = world().await else { return };
    for (who, name) in [("tutor", "Ana"), ("tutor2", "Bo")] {
        w.db.exec(&format!(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id, status) \
             VALUES ('{}', '{}', '{}', '{name}', 'Test', 'tutor', '{}', 'active')",
            w.tenant.0,
            Uuid::now_v7(),
            w.site_a,
            w.id[who]
        ))
        .await;
    }
    let list = async |who: &str, more: &str| {
        let path = format!("/v1/records/individual?sort=first_name{more}");
        let (st, j) = w.call("GET", &path, who, None).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let one = |r: &J| (r["first_name"].clone(), r["checks_waiting"].clone());
        let rows = j["items"].as_array().unwrap();
        rows.iter().map(one).collect::<Vec<_>>()
    };
    let (ana, bo) = (|n: i64| (json!("Ana"), json!(n)), (json!("Bo"), json!(0)));
    let id = w.entered("tutor").await;
    for who in ["manager", "coord_a"] {
        assert_eq!(list(who, "").await, [ana(1), bo.clone()], "{who} READS");
        let waiting = list(who, "&f.checks_waiting=1").await;
        assert_eq!(waiting, [ana(1)], "{who} FILTERS");
    }
    let (st, j) = w.cmd("coord_a", &id, "approve", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let all = list("coord_a", "").await;
    assert_eq!(all, [ana(0), bo.clone()], "A DECIDED CHECK DOES NOT WAIT");
    // A check held at another site is that site's staff's: the coordinator still sees the tutor, and counts nothing.
    let (st, j) = w.cmd("coord_a", &id, "reopen", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let moved = format!(
        "UPDATE background_checks SET site_id = '{}' WHERE id = '{id}'",
        w.site_b
    );
    w.db.exec(&moved).await;
    let all = list("coord_a", "").await;
    assert_eq!(all, [ana(0), bo.clone()], "A CHECK THEY DO NOT READ");
    assert_eq!(list("manager", "").await, [ana(1), bo], "it still waits");
}

/// Staff in scope read and decide; everyone else finds nothing; nobody decides on their own, whatever roles they hold.
#[tokio::test]
async fn staff_in_scope_decide_and_nobody_their_own() {
    let Some(w) = world().await else { return };
    let id = w.entered("tutor").await;
    let refuse = json!({ "reason": "unreadable" });
    for who in ["coord_b", "remote_b", "tutor2", "parent", "child", "other"] {
        let (st, j) = w.get(who, &id).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{who} READS IT: {j}");
        for (c, inputs) in [("approve", json!({})), ("turn_down", refuse.clone())] {
            let (st, j) = w.cmd(who, &id, c, inputs).await;
            assert_eq!(st, StatusCode::NOT_FOUND, "{who} RAN {c}: {j}");
        }
        let (st, j) = w.call("GET", PATH, who, None).await;
        let none = st == StatusCode::OK && j["items"] == json!([]);
        assert!(none || st == StatusCode::FORBIDDEN, "{who} LISTS: {j}");
    }
    for who in ["manager", "coord_a", "remote_a"] {
        let (st, j) = w.cmd(who, &id, "approve", json!({})).await;
        assert_eq!(st, StatusCode::OK, "{who}: {j}");
        assert_eq!(
            (&j["status"], &j["decided_by"]),
            (&json!("validated"), &json!(w.id[who])),
            "{j}"
        );
        assert!(!j["decided_at"].is_null(), "{j}");
        // The tutor cannot reopen it with another document, nor take the decision back.
        let (st, j) = w.cmd("tutor", &id, "resubmit", again(5)).await;
        assert_eq!(st, StatusCode::CONFLICT, "A VALIDATED ENTRY CHANGED: {j}");
        let (st, j) = w.cmd(who, &id, "reopen", json!({})).await;
        assert_eq!(st, StatusCode::OK, "{who}: {j}");
        assert_eq!(
            (&j["status"], &j["decided_by"], &j["decided_at"]),
            (&json!("to_check"), &J::Null, &J::Null),
            "{j}"
        );
        let (st, j) = w.cmd(who, &id, "turn_down", json!({})).await;
        assert!(st.is_client_error(), "REFUSED WITHOUT A REASON: {st} {j}");
        let (st, j) = w.cmd(who, &id, "turn_down", refuse.clone()).await;
        assert_eq!(st, StatusCode::OK, "{who}: {j}");
        assert_eq!(j["refused_reason"], "unreadable", "{j}");
        let (st, j) = w.cmd("tutor", &id, "resubmit", again(5)).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        assert_eq!(
            (&j["status"], &j["refused_reason"], &j["decided_by"]),
            (&json!("to_check"), &J::Null, &J::Null),
            "{j}"
        );
    }
    let own = w.entered("coord_self").await;
    let refused = |st, j: &J, c: &str| {
        assert_eq!(
            (st, &j["code"]),
            (StatusCode::CONFLICT, &json!("background_check.own_check")),
            "RAN {c} ON THEIR OWN: {j}"
        );
    };
    for (c, inputs) in [("approve", json!({})), ("turn_down", refuse.clone())] {
        let (st, j) = w.cmd("coord_self", &own, c, inputs).await;
        refused(st, &j, c);
    }
    let (st, j) = w.cmd("coord_a", &own, "approve", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = w.cmd("coord_self", &own, "reopen", json!({})).await;
    refused(st, &j, "reopen");
    // The list's pending filter.
    let path = format!("{PATH}?limit=10&f.status=to_check");
    let (st, j) = w.call("GET", &path, "coord_a", None).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let ids: Vec<&J> = j["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["id"])
        .collect();
    assert_eq!(ids, [&json!(id)], "{j}");
    // Staff find it by the tutor's name, as far as they read it.
    w.db.exec(&format!(
        "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id)
         VALUES ('{}', '{}', '{}', 'Ada', 'Lovelace', 'tutor', '{}')",
        w.tenant.0,
        Uuid::now_v7(),
        w.site_a,
        w.id["tutor"]
    ))
    .await;
    for (who, words, n) in [
        ("coord_a", "lovelace%20north", 1),
        ("manager", "lovelace", 1),
        ("manager", "hopper", 0),
        ("coord_b", "lovelace", 0),
    ] {
        let (_, j) = w.call("GET", &format!("{PATH}?q={words}"), who, None).await;
        assert_eq!(j["total"], json!(n), "{who} FINDS ONE by {words}: {j}");
    }
}

/// What an entry must say: a sworn statement, a document the agency accepts, a date not in the future nor too old. The
/// settings are read when it is written.
#[tokio::test]
async fn the_agency_says_what_it_accepts() {
    let Some(w) = world().await else { return };
    let refused = |st, j: &J, code: &str| {
        let got = (st, j["code"].as_str().unwrap_or_default());
        let want = format!("background_check.{code}");
        assert_eq!(
            got,
            (StatusCode::UNPROCESSABLE_ENTITY, want.as_str()),
            "{j}"
        );
    };
    for (field, v, code) in [
        ("sworn", json!(false), "statement_needed"),
        ("issued_on", json!(W::day(-2)), "issued_in_future"),
        ("issued_on", json!(W::day(100)), "document_too_old"),
    ] {
        let mut body = w.entry("tutor");
        body[field] = v;
        let (st, j) = w.create("tutor", body).await;
        refused(st, &j, code);
    }
    // An honorability certificate may be older; an extract is accepted again once the agency allows more months.
    let id = w.entered("tutor").await;
    let extract = json!({ "document": "criminal_record", "issued_on": W::day(100), "sworn": true });
    for (inputs, code) in [
        (extract.clone(), "document_too_old"),
        (again(200), "document_too_old"),
        (again(-2), "issued_in_future"),
    ] {
        let (st, j) = w.cmd("tutor", &id, "resubmit", inputs).await;
        refused(st, &j, code);
    }
    let (st, j) = w.cmd("tutor", &id, "resubmit", again(100)).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    w.setting("background_check.criminal_record_months", json!(4))
        .await;
    let (st, j) = w.cmd("tutor", &id, "resubmit", extract).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    w.setting("background_check.documents", json!(["criminal_record"]))
        .await;
    let (st, j) = w.cmd("tutor", &id, "resubmit", again(5)).await;
    refused(st, &j, "document_not_accepted");
    // The check already there is not touched by the change.
    let (st, j) = w.cmd("coord_a", &id, "approve", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
}

/// Only at a site where they tutor, whatever other role they hold elsewhere: that site's staff are not theirs to ask.
#[tokio::test]
async fn the_entry_goes_to_a_site_they_tutor_at() {
    let Some(w) = world().await else { return };
    let mut body = w.entry("two_roles");
    body["site_id"] = json!(w.site_b);
    let (st, j) = w.create("two_roles", body).await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("background_check.person_not_eligible")
        ),
        "SENT TO A SITE THEY DO NOT TUTOR AT: {j}"
    );
    w.entered("two_roles").await;
}

/// A tutor who moved sends their check to a site they tutor at, whose staff decide again: the first site's no longer
/// read it, and a decision made there does not follow.
#[tokio::test]
async fn a_tutor_who_moved_sends_the_check_to_their_new_site() {
    let Some(w) = world().await else { return };
    let id = w.entered("tutor").await;
    let (st, j) = w.cmd("coord_a", &id, "approve", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let here = json!({ "site_id": w.site_a });
    let (st, j) = w.cmd("tutor", &id, "change_site", here).await;
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::CONFLICT, &json!("background_check.same_site")),
        "MOVED TO WHERE IT IS: {j}"
    );
    let there = json!({ "site_id": w.site_b });
    // Staff who read it are told it is not theirs to move, before anything about the site.
    for who in ["manager", "coord_a"] {
        let (st, j) = w.cmd(who, &id, "change_site", there.clone()).await;
        assert_eq!(
            (st, &j["code"]),
            (StatusCode::FORBIDDEN, &json!("command.not_subject")),
            "MOVED THE CHECK: {who} {j}"
        );
    }
    // Not a member there, like a site nobody has.
    for site in [w.site_b, Uuid::new_v4()] {
        let to = json!({ "site_id": site });
        let (st, j) = w.cmd("tutor", &id, "change_site", to).await;
        assert_eq!(
            (st, &j["code"]),
            (StatusCode::NOT_FOUND, &json!("field.ref_not_found")),
            "SENT TO A SITE THEY ARE NOT AT: {j}"
        );
    }
    // There with another role only.
    let db = &w.db;
    db.bootstrap_member(w.tenant, ActorId(w.id["tutor"]), w.site_b, "referent", &[])
        .await;
    let (st, j) = w.cmd("tutor", &id, "change_site", there.clone()).await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("background_check.person_not_eligible")
        ),
        "SENT WHERE THEY DO NOT TUTOR: {j}"
    );
    db.bootstrap_member(w.tenant, ActorId(w.id["tutor"]), w.site_b, "tutor", &[])
        .await;
    let (st, _) = w.get("coord_b", &id).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    for who in ["manager", "coord_a", "coord_b", "tutor2", "parent"] {
        let (st, j) = w.cmd(who, &id, "change_site", there.clone()).await;
        assert!(st.is_client_error(), "{who} MOVED THE CHECK: {st} {j}");
    }
    let (st, j) = w.cmd("tutor", &id, "change_site", there).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = w.get("coord_b", &id).await;
    assert_eq!(
        (st, &j["status"], &j["decided_by"], &j["decided_at"]),
        (StatusCode::OK, &json!("to_check"), &J::Null, &J::Null),
        "THE DECISION FOLLOWED: {j}"
    );
    assert_eq!(j["in_force"], json!(false), "THE VALIDATION FOLLOWED: {j}");
    let (st, j) = w.get("coord_a", &id).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "THE FIRST SITE READS IT: {j}");
    // A document sent before a move goes with the check, and is read by the new site's staff alone.
    let (st, j) = w.upload("tutor", &id).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let back = json!({ "site_id": w.site_a });
    let (st, j) = w.cmd("tutor", &id, "change_site", back).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    for (who, want) in [
        ("coord_a", StatusCode::OK),
        ("coord_b", StatusCode::NOT_FOUND),
    ] {
        let (st, _) = w.call("GET", &W::file(&id), who, None).await;
        assert_eq!(st, want, "{who} on the document after the move");
    }
    let (st, j) = w.cmd("coord_a", &id, "approve", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
}

/// The system timer reads no entry (the generic timer grant would).
#[tokio::test]
async fn the_timer_reads_no_entry() {
    let Some(w) = world().await else { return };
    let id = RecordId(Uuid::parse_str(&w.entered("tutor").await).unwrap());
    let timer = RequestCtx::system(w.tenant, Cause::Timer);
    let k = &w.s.kernel;
    let one = k.get(&timer, "background_checks", id).await;
    assert!(one.is_err(), "THE TIMER READ A CHECK");
    let all = k.list(&timer, "background_checks", ListQuery::default());
    assert!(
        all.await.unwrap_or_default().is_empty(),
        "THE TIMER LISTED A CHECK"
    );
}

/// The document itself: the tutor alone sends it, while the check waits and where the agency asks for it; staff in
/// scope read it; the decision deletes it, and so does another entry.
#[tokio::test]
async fn the_document_is_the_tutors_and_goes_at_the_decision() {
    let Some(w) = world().await else { return };
    let id = w.entered("tutor").await;
    let (st, j) = w.upload("tutor", &id).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = w.call("DELETE", &W::file(&id), "tutor", None).await;
    assert!(st.is_success(), "{st} {j}");
    assert_eq!(w.stored().await, (0, 0));
    for who in [
        "manager", "coord_a", "remote_a", "coord_b", "tutor2", "parent", "child", "other",
    ] {
        let (st, j) = w.upload(who, &id).await;
        assert!(st.is_client_error(), "{who} SENT THE DOCUMENT: {st} {j}");
    }
    let (st, j) = w.upload_for("parent", Some("tutor"), &id).await;
    assert!(st.is_client_error(), "SENT ON THEIR BEHALF: {st} {j}");

    w.setting("background_check.ask_document_file", json!(false))
        .await;
    let (st, j) = w.upload("tutor", &id).await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("background_check.file_not_asked")
        ),
        "A FILE NOBODY ASKED FOR: {j}"
    );
    w.setting("background_check.ask_document_file", json!(true))
        .await;

    for (command, inputs) in [
        ("approve", json!({})),
        ("turn_down", json!({ "reason": "unreadable" })),
    ] {
        let (st, j) = w.upload("tutor", &id).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        for who in ["manager", "coord_a", "remote_a", "tutor"] {
            let (st, _) = w.call("GET", &W::file(&id), who, None).await;
            assert_eq!(st, StatusCode::OK, "{who}");
        }
        for who in ["coord_b", "remote_b", "tutor2", "parent", "child", "other"] {
            let (st, _) = w.call("GET", &W::file(&id), who, None).await;
            assert_eq!(st, StatusCode::NOT_FOUND, "{who} READ THE DOCUMENT");
        }
        let (st, j) = w.call("DELETE", &W::file(&id), "coord_a", None).await;
        assert!(
            st.is_client_error(),
            "STAFF TOOK THE DOCUMENT AWAY: {st} {j}"
        );
        assert_eq!(w.stored().await, (1, 1));
        let (st, j) = w.cmd("coord_a", &id, command, inputs).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let (files, said) = w.stored().await;
        assert_eq!(said, 0, "THE CHECK STILL NAMES IT AFTER {command}");
        assert_eq!(files, 0, "THE BYTES STAYED AFTER {command}");
        let (st, _) = w.call("GET", &W::file(&id), "coord_a", None).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "READ AFTER {command}");
        let (st, j) = w.upload("tutor", &id).await;
        assert_eq!(
            (st, &j["code"]),
            (
                StatusCode::CONFLICT,
                &json!("background_check.file_after_decision")
            ),
            "SENT AFTER {command}: {j}"
        );
        let (st, j) = w.cmd("coord_a", &id, "reopen", json!({})).await;
        assert_eq!(st, StatusCode::OK, "{j}");
    }
    // Another entry is another document.
    let (st, j) = w.upload("tutor", &id).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = w.cmd("tutor", &id, "resubmit", again(5)).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(w.stored().await, (0, 0), "THE FIRST DOCUMENT STAYED");
    // Nothing left behind names it: not the trail, not a planned or sent event.
    for table in ["trail", "deliveries", "jobs"] {
        let q = format!("SELECT count(*) FROM {table} x WHERE x::text LIKE '%Someone%'");
        assert_eq!(w.db.scalar(&q).await, 0, "THE FILE'S NAME IS IN {table}");
    }
}

/// Without a decision the document goes 7 days after it was sent, and the check still waits. A later one counts from
/// its own time.
#[tokio::test]
async fn a_document_nobody_decided_on_goes_after_a_week() {
    let Some(w) = world().await else { return };
    let id = w.entered("tutor").await;
    let jobs = Automations::new(w.s.kernel.clone());
    let days = |n| chrono::TimeDelta::days(n);
    let (st, j) = w.upload("tutor", &id).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    w.s.test_clock.advance(w.tenant, days(4));
    let (st, j) = w.upload("tutor", &id).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    w.s.test_clock.advance(w.tenant, days(4));
    jobs.drain(w.tenant).await.unwrap();
    assert_eq!(w.stored().await, (1, 1), "THE SECOND DOCUMENT WENT EARLY");
    let planned = "SELECT count(*) FROM jobs WHERE flow = 'background_check_file_expires' AND state = 'pending'";
    assert_eq!(w.db.scalar(planned).await, 1, "NO DELETION IS PLANNED");
    w.s.test_clock.advance(w.tenant, days(3));
    jobs.drain(w.tenant).await.unwrap();
    assert_eq!(w.stored().await, (0, 0), "KEPT MORE THAN A WEEK");
    let (st, j) = w.get("coord_a", &id).await;
    assert_eq!(
        (st, &j["status"]),
        (StatusCode::OK, &json!("to_check")),
        "{j}"
    );
    // Nobody runs the clean-up themselves.
    for who in ["tutor", "coord_a", "manager"] {
        let (st, j) = w.cmd(who, &id, "drop_document_file", json!({})).await;
        assert!(st.is_client_error(), "{who} RAN THE CLEAN-UP: {st} {j}");
    }
}

/// f-files: the agency may shorten the week (`background_check.document_keep_days`, in days), never lengthen it. A
/// document already waiting follows the new period.
#[tokio::test]
async fn an_agency_keeps_a_waiting_document_shorter_never_longer() {
    let Some(w) = world().await else { return };
    let id = w.entered("tutor").await;
    let jobs = Automations::new(w.s.kernel.clone());
    let days = |n| chrono::TimeDelta::days(n);
    let admin = RequestCtx::user(w.tenant, ActorId(w.id["admin"]));
    let key = "background_check.document_keep_days";
    for v in [8, 0] {
        let e = (w.s.kernel.set_tenant_setting(&admin, key, json!(v)).await)
            .expect_err("A DOCUMENT IS KEPT OUTSIDE ITS WEEK");
        assert_eq!(e.reason().code, "config.bad_value", "{v}");
    }
    let (st, j) = w.upload("tutor", &id).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    w.s.kernel
        .set_tenant_setting(&admin, key, json!(2))
        .await
        .unwrap();
    w.s.test_clock.advance(w.tenant, days(1));
    jobs.drain(w.tenant).await.unwrap();
    assert_eq!(
        w.stored().await,
        (1, 1),
        "THE DOCUMENT WENT BEFORE ITS DAYS"
    );
    w.s.test_clock
        .advance(w.tenant, days(1) + chrono::TimeDelta::minutes(1));
    jobs.drain(w.tenant).await.unwrap();
    assert_eq!(
        w.stored().await,
        (0, 0),
        "THE AGENCY'S SHORTER PERIOD IS NOT FOLLOWED"
    );
}

/// The period is a ceiling (pre-review F1): an agency's value above the platform's, or a value stored earlier above
/// the pack's week, is read as the platform's.
#[tokio::test]
async fn no_agency_keeps_a_document_past_the_platform_s_period() {
    let key = "background_check.document_keep_days";
    let days = |n| chrono::TimeDelta::days(n);
    let minute = chrono::TimeDelta::minutes(1);
    // An agency above the platform's 3 days.
    let Some(w) = world_with(&[(key, json!(3))]).await else {
        return;
    };
    let jobs = Automations::new(w.s.kernel.clone());
    let admin = RequestCtx::user(w.tenant, ActorId(w.id["admin"]));
    let _ = w.s.kernel.set_tenant_setting(&admin, key, json!(7)).await;
    let id = w.entered("tutor").await;
    let (st, j) = w.upload("tutor", &id).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    w.s.test_clock.advance(w.tenant, days(3) + minute);
    jobs.drain(w.tenant).await.unwrap();
    assert_eq!(
        w.stored().await,
        (0, 0),
        "AN AGENCY KEEPS A DOCUMENT PAST THE PLATFORM'S PERIOD"
    );
    // A value stored earlier above the pack's week.
    let Some(w) = world().await else { return };
    let jobs = Automations::new(w.s.kernel.clone());
    w.db.exec(&format!(
        "INSERT INTO config_values (tenant_id, id, key, value) VALUES ('{}', '{}', '{key}', '30')",
        w.tenant.0,
        Uuid::now_v7()
    ))
    .await;
    let id = w.entered("tutor").await;
    let (st, j) = w.upload("tutor", &id).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    w.s.test_clock.advance(w.tenant, days(7) + minute);
    jobs.drain(w.tenant).await.unwrap();
    assert_eq!(
        w.stored().await,
        (0, 0),
        "A VALUE STORED ABOVE THE WEEK IS READ"
    );
}

/// No setting keeps the document past its week: naming the clean-up is refused, and a value stored earlier is not read.
#[tokio::test]
async fn no_setting_stops_the_clean_up() {
    let Some(w) = world().await else { return };
    let jobs = Automations::new(w.s.kernel.clone());
    let flow = json!(["background_check_file_expires"]);
    let admin = RequestCtx::user(w.tenant, ActorId(w.id["admin"]));
    let id = w.entered("tutor").await;
    for key in ["automations.paused", "automations.shadow"] {
        let set = w.s.kernel.set_tenant_setting(&admin, key, flow.clone());
        let e = set.await.expect_err("THE CLEAN-UP CAN BE STOPPED");
        assert_eq!(e.reason().code, "config.flow_always_runs", "{key}");
        w.db.exec(&format!(
            "INSERT INTO config_values (tenant_id, id, key, value) VALUES ('{}', '{}', '{key}', '{flow}')",
            w.tenant.0,
            Uuid::now_v7()
        ))
        .await;
        let (st, j) = w.upload("tutor", &id).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        w.s.test_clock.advance(w.tenant, chrono::TimeDelta::days(8));
        // A few rounds, never a drain: a held job that is due again at once would keep it from ending.
        for _ in 0..3 {
            jobs.run_once(w.tenant).await.unwrap();
        }
        assert_eq!(w.stored().await, (0, 0), "KEPT BY {key}");
    }
}

/// A validation holds for the agency's period: a reminder before its end, the next document while it still holds, and
/// nothing after it until staff validate again.
#[tokio::test]
async fn a_validation_holds_for_a_year_and_is_renewed() {
    let Some(w) = world().await else { return };
    let jobs = Automations::new(w.s.kernel.clone());
    let pass = async |days: i64| {
        w.s.test_clock
            .advance(w.tenant, chrono::TimeDelta::days(days));
        jobs.drain(w.tenant).await.unwrap();
    };
    let state = async |id: &str| {
        let (_, j) = w.get("coord_a", id).await;
        (
            j["status"].as_str().unwrap().to_string(),
            j["in_force"].as_bool().unwrap(),
        )
    };
    let is = |s: &str, held: bool| (s.to_string(), held);
    let reminders = async || {
        let q =
            "SELECT count(*) FROM deliveries x WHERE x::text LIKE '%background_check_renew_soon%'";
        w.db.scalar(q).await
    };
    let id = w.entered("tutor").await;
    assert_eq!(state(&id).await, is("to_check", false));
    let (st, j) = w.cmd("coord_a", &id, "approve", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(state(&id).await, is("validated", true));

    pass(334).await;
    assert_eq!(reminders().await, 0, "REMINDED TOO EARLY");
    let (st, j) = w.cmd("tutor", &id, "send_next", again(5)).await;
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::CONFLICT, &json!("background_check.still_valid")),
        "RENEWED TOO EARLY: {j}"
    );
    pass(2).await;
    assert_eq!(reminders().await, 1, "NOT REMINDED A MONTH BEFORE");
    // The entry's date is judged by the agency's clock.
    let next = json!({ "document": "honorability", "issued_on": W::day(-330), "sworn": true });
    for who in ["coord_a", "manager", "tutor2", "parent"] {
        let (st, j) = w.cmd(who, &id, "send_next", next.clone()).await;
        assert!(st.is_client_error(), "{who} RENEWED IT: {st} {j}");
    }
    let (st, j) = w.cmd("tutor", &id, "send_next", next).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        state(&id).await,
        is("to_check", true),
        "THE LAST DECISION WAS LOST BY RENEWING"
    );
    pass(30).await;
    assert_eq!(
        state(&id).await,
        is("to_check", false),
        "A WAITING RENEWAL KEPT IT PAST ITS END"
    );

    let (st, j) = w.cmd("coord_a", &id, "approve", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    pass(364).await;
    assert_eq!(state(&id).await, is("validated", true), "ENDED TOO EARLY");
    pass(2).await;
    assert_eq!(
        state(&id).await,
        is("run_out", false),
        "HELD FOR MORE THAN A YEAR"
    );
    for command in ["lapse", "lapse_waiting"] {
        let (st, j) = w.cmd("coord_a", &id, command, json!({})).await;
        assert!(st.is_client_error(), "STAFF RAN {command}: {st} {j}");
    }
    let last = json!({ "document": "honorability", "issued_on": W::day(-700), "sworn": true });
    let (st, j) = w.cmd("tutor", &id, "resubmit", last).await;
    assert_eq!(st, StatusCode::OK, "{j}");
}

/// The end of a validation is not an agency's to put off, whether the tutor renewed or not; and a renewal sent after it
/// brings nothing back.
#[tokio::test]
async fn no_setting_keeps_a_validation_past_its_end() {
    let Some(w) = world().await else { return };
    let jobs = Automations::new(w.s.kernel.clone());
    let days = |n| w.s.test_clock.advance(w.tenant, chrono::TimeDelta::days(n));
    let entry =
        |at: i64| json!({ "document": "honorability", "issued_on": W::day(5 - at), "sworn": true });
    let ok = async |who: &str, id: &str, name: &str, body: J| {
        let (st, j) = w.cmd(who, id, name, body).await;
        assert_eq!(st, StatusCode::OK, "{name}: {j}");
    };
    let held = async |id: &str| {
        let (_, j) = w.get("coord_a", id).await;
        j["in_force"] == json!(true)
    };
    let flows = json!(["background_check_lapses", "background_check_lapses_waiting"]);
    let id = w.entered("tutor").await;
    let mut at = 0;
    for key in ["automations.paused", "automations.shadow"] {
        w.db.exec(&format!(
            "INSERT INTO config_values (tenant_id, id, key, value) VALUES ('{}', '{}', '{key}', '{flows}')",
            w.tenant.0,
            Uuid::now_v7()
        ))
        .await;
        ok("coord_a", &id, "approve", json!({})).await;
        days(336);
        at += 336;
        ok("tutor", &id, "send_next", entry(at)).await;
        assert!(held(&id).await, "THE LAST DECISION WAS LOST BY RENEWING");
        days(30);
        at += 30;
        jobs.drain(w.tenant).await.unwrap();
        assert!(!held(&id).await, "A RENEWAL HELD PAST ITS END BY {key}");
        ok("coord_a", &id, "approve", json!({})).await;
        days(366);
        at += 366;
        jobs.drain(w.tenant).await.unwrap();
        assert!(!held(&id).await, "HELD PAST ITS END BY {key}");
        ok("tutor", &id, "resubmit", entry(at)).await;
    }
    ok("coord_a", &id, "approve", json!({})).await;
    days(366);
    ok("tutor", &id, "send_next", entry(at + 366)).await;
    assert!(!held(&id).await, "A LATE RENEWAL BROUGHT IT BACK");
}

/// The agency's own period, read when staff validate; taking a decision back ends it at once.
#[tokio::test]
async fn the_agency_sets_how_long_a_validation_holds() {
    let Some(w) = world().await else { return };
    let id = w.entered("tutor").await;
    w.setting("background_check.valid_months", json!(3)).await;
    w.setting("background_check.remind_days", json!(10)).await;
    let (st, j) = w.cmd("coord_a", &id, "approve", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let at = |f: &str| chrono::DateTime::parse_from_rfc3339(j[f].as_str().unwrap()).unwrap();
    let hours = |f: &str| (at(f) - at("decided_at")).num_hours();
    assert_eq!(
        (hours("next_check_at"), hours("remind_at")),
        (2190, 1950),
        "THE AGENCY'S PERIOD IS NOT READ"
    );
    let turn_down = json!({ "reason": "other" });
    for (command, inputs, who) in [
        ("reopen", json!({}), "coord_a"),
        ("turn_down", turn_down, "coord_a"),
    ] {
        let (st, j) = w.cmd(who, &id, command, inputs).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        assert_eq!(
            (&j["in_force"], &j["next_check_at"], &j["remind_at"]),
            (&json!(false), &J::Null, &J::Null),
            "STILL IN FORCE AFTER {command}: {j}"
        );
    }
}

/// Where the agency asks for it, a tutorial is planned or moved only for a tutor whose check holds, on its day too if
/// it says so. Staff of another site plan by the same rule and still cannot read the check.
#[tokio::test]
async fn sessions_need_a_check_that_holds() {
    let Some(w) = world().await else { return };
    w.db.bootstrap_member(w.tenant, ActorId(w.id["tutor"]), w.site_b, "tutor", &[])
        .await;
    w.db.bootstrap_member(w.tenant, ActorId(w.id["tutor2"]), w.site_b, "tutor", &[])
        .await;
    w.db.bootstrap_member(w.tenant, ActorId(w.id["child"]), w.site_b, "learner", &[])
        .await;
    let at = |days: i64| {
        let t = chrono::Utc::now() + chrono::Duration::days(days);
        let end = t + chrono::Duration::hours(1);
        json!({ "starts_at": t.to_rfc3339(), "ends_at": end.to_rfc3339() })
    };
    let plan = async |who: &str, days: i64, more: J| {
        let mut b = json!({ "site_id": w.site_b, "provider_id": w.id["tutor"], "beneficiary_id": w.id["child"], "title": "Maths" });
        for (k, v) in at(days)
            .as_object()
            .unwrap()
            .iter()
            .chain(more.as_object().unwrap())
        {
            b[k] = v.clone();
        }
        w.call("POST", "/v1/occurrences", who, Some(b)).await
    };
    let key = "background_check.sessions";
    // Off: nobody asks.
    let (st, early) = plan("coord_b", 3, json!({})).await;
    assert_eq!(st, StatusCode::CREATED, "{early}");
    w.setting(key, json!("when_planned")).await;
    let refused = |(st, j): (StatusCode, J), code: &str, why: &str| {
        assert_eq!(
            (st, &j["code"]),
            (StatusCode::CONFLICT, &json!(code)),
            "{why}: {j}"
        );
    };
    let no = "occurrence.provider_not_checked";
    refused(
        plan("coord_b", 4, json!({})).await,
        no,
        "PLANNED WITHOUT A CHECK",
    );
    let check = w.entered("tutor").await;
    refused(
        plan("coord_b", 4, json!({})).await,
        no,
        "PLANNED ON A CHECK NOBODY DECIDED",
    );
    // The session already there stays, but does not move.
    let moved = async |id: &J, days: i64| {
        let mut i = at(days);
        i["reason"] = json!("schedule_change");
        let path = format!("/v1/commands/occurrences/{}/move", id.as_str().unwrap());
        w.call("POST", &path, "coord_b", Some(json!({ "inputs": i })))
            .await
    };
    refused(moved(&early["id"], 5).await, no, "MOVED WITHOUT A CHECK");
    // A meeting is no tutorial.
    let (st, j) = plan("coord_b", 6, json!({ "kind": "meeting" })).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let (st, j) = w.cmd("coord_a", &check, "approve", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // Staff of the other site plan on it without reading it.
    assert_eq!(w.get("coord_b", &check).await.0, StatusCode::NOT_FOUND);
    let (st, j) = plan("coord_b", 7, json!({})).await;
    assert_eq!(
        st,
        StatusCode::CREATED,
        "HELD UP BY A CHECK THEY CANNOT SEE: {j}"
    );
    let (st, j) = moved(&early["id"], 8).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // No route names a substitute yet: the rule holds for whatever writes one.
    let ctx = RequestCtx::user(w.tenant, ActorId(w.id["coord_b"]));
    let soon = chrono::Utc::now() + chrono::Duration::days(9);
    let sub = Record::from([
        ("site_id".to_string(), Value::Uuid(w.site_b)),
        ("provider_id".to_string(), Value::Uuid(w.id["tutor"])),
        ("beneficiary_id".to_string(), Value::Uuid(w.id["child"])),
        ("substitute_id".to_string(), Value::Uuid(w.id["tutor2"])),
        ("title".to_string(), Value::Text("Maths".into())),
        ("starts_at".to_string(), Value::Time(soon)),
        (
            "ends_at".to_string(),
            Value::Time(soon + chrono::Duration::hours(1)),
        ),
    ]);
    match w.s.kernel.create(&ctx, "occurrences", sub).await {
        Err(PortError::Refused(r)) => assert_eq!(r.code, "occurrence.substitute_not_checked"),
        other => panic!("A SUBSTITUTE WITHOUT A CHECK: {other:?}"),
    }
    // Put on somebody else's session to deliver it: the same check. Another role needs none.
    let path = format!(
        "/v1/occurrences/{}/participants",
        early["id"].as_str().unwrap()
    );
    let put_on = async |who: &str, role: &str| {
        let b = json!({ "party_id": w.id[who], "role": role });
        w.call("POST", &path, "coord_b", Some(b)).await
    };
    refused(
        put_on("tutor2", "provider").await,
        no,
        "DELIVERED WITHOUT A CHECK",
    );
    let (st, j) = put_on("tutor2", "organiser").await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    // Past its end it holds no more, whether or not the period's own job has run.
    let ends = async |at: &str| {
        w.db.exec(&format!(
            "UPDATE background_checks SET next_check_at = {at} WHERE id = '{check}'"
        ))
        .await;
    };
    ends("now() - interval '1 minute'").await;
    refused(
        plan("coord_b", 10, json!({})).await,
        no,
        "PLANNED AFTER THE END OF THE CHECK",
    );
    ends("now() + interval '365 days'").await;
    // To the day: the check must still hold then.
    let (st, j) = plan("coord_b", 400, json!({})).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    w.setting(key, json!("to_the_day")).await;
    refused(
        plan("coord_b", 401, json!({})).await,
        no,
        "PLANNED PAST THE END OF THE CHECK",
    );
    let (st, j) = plan("coord_b", 300, json!({})).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    // Taken back: nothing new.
    let (st, j) = w.cmd("coord_a", &check, "reopen", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    refused(
        plan("coord_b", 301, json!({})).await,
        no,
        "PLANNED ON A DECISION TAKEN BACK",
    );
}

/// Whoever delivers a session beside its own provider is asked for again when it moves, and to the day, as its provider
/// and its substitute are; a joint session asks as a tutorial does.
#[tokio::test]
async fn whoever_delivers_a_session_is_asked_again_when_it_moves() {
    let Some(w) = world().await else { return };
    let now = chrono::Utc::now();
    let hour = chrono::Duration::hours(1);
    let on = |days: i64| now + chrono::Duration::days(days);
    let plan = async |days: i64, kind: &str| {
        let b = json!({ "site_id": w.site_a, "provider_id": w.id["tutor"], "beneficiary_id": w.id["child"],
            "title": "Maths", "kind": kind, "starts_at": on(days).to_rfc3339(), "ends_at": (on(days) + hour).to_rfc3339() });
        w.call("POST", "/v1/occurrences", "coord_a", Some(b)).await
    };
    let planned = async |days: i64| {
        let (st, j) = plan(days, "tutorial").await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        j["id"].as_str().unwrap().to_string()
    };
    let put_on = async |id: &str, who: &str| {
        let b = json!({ "party_id": w.id[who], "role": "provider" });
        w.call(
            "POST",
            &format!("/v1/occurrences/{id}/participants"),
            "coord_a",
            Some(b),
        )
        .await
    };
    let moved = async |id: &str, days: i64| {
        let i = json!({ "reason": "schedule_change", "starts_at": on(days).to_rfc3339(), "ends_at": (on(days) + hour).to_rfc3339() });
        w.call(
            "POST",
            &format!("/v1/commands/occurrences/{id}/move"),
            "coord_a",
            Some(json!({ "inputs": i })),
        )
        .await
    };
    let no = "occurrence.provider_not_checked";
    let refused = |(st, j): (StatusCode, J), why: &str| {
        assert_eq!(
            (st, &j["code"]),
            (StatusCode::CONFLICT, &json!(no)),
            "{why}: {j}"
        );
    };
    let fine = |(st, j): (StatusCode, J), why: &str| assert!(st.is_success(), "{why}: {st} {j}");
    let ends = async |check: &str, at: &str| {
        w.db.exec(&format!(
            "UPDATE background_checks SET next_check_at = {at} WHERE id = '{check}'"
        ))
        .await;
    };
    let key = "background_check.sessions";

    // Off: nobody asks, neither then nor when it moves.
    let early = planned(3).await;
    fine(
        put_on(&early, "tutor2").await,
        "ASKED WHILE THE AGENCY DOES NOT",
    );
    fine(
        moved(&early, 4).await,
        "ASKED ON A MOVE WHILE THE AGENCY DOES NOT",
    );
    w.setting(key, json!("when_planned")).await;
    refused(plan(5, "joint").await, "A JOINT SESSION WITHOUT A CHECK");
    let first = w.entered("tutor").await;
    fine(
        w.cmd("manager", &first, "approve", json!({})).await,
        "approve",
    );
    refused(
        moved(&early, 5).await,
        "MOVED WITH SOMEONE WHO HAS NO CHECK",
    );
    let second = w.entered("tutor2").await;
    fine(
        w.cmd("manager", &second, "approve", json!({})).await,
        "approve",
    );
    fine(moved(&early, 5).await, "MOVED WITH TWO CHECKS THAT HOLD");
    ends(&second, "now() - interval '1 minute'").await;
    refused(moved(&early, 6).await, "MOVED WITH A CHECK THAT ENDED");
    // Only a move asks: the rest of the session still changes.
    let ctx = RequestCtx::user(w.tenant, ActorId(w.id["coord_a"]));
    let path = format!("/v1/occurrences/{early}");
    let (_, at) = w.call("GET", &path, "coord_a", None).await;
    let mut titled = Record::from([("title".to_string(), Value::Text("Algebra".into()))]);
    titled.insert(
        "version".into(),
        Value::Int(at["version"].as_i64().unwrap()),
    );
    let id = RecordId(early.parse().unwrap());
    let done = w.s.kernel.update(&ctx, "occurrences", id, titled).await;
    assert!(done.is_ok(), "ASKED ON A NEW TITLE: {done:?}");
    // Someone taken off it no longer counts, nor do the many who only attend (more than a rule may read).
    w.db.exec(&format!(
        "UPDATE participations SET status = 'removed' WHERE occurrence_id = '{early}' AND party_id = '{}'",
        w.id["tutor2"]
    ))
    .await;
    fine(moved(&early, 6).await, "HELD UP BY SOMEONE TAKEN OFF");
    w.db.exec(&format!(
        "INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role)
         SELECT '{}', gen_random_uuid(), '{early}', '{}', gen_random_uuid(), 'observer' FROM generate_series(1, 60)",
        w.tenant.0, w.site_a
    ))
    .await;
    fine(moved(&early, 7).await, "HELD UP BY THE MANY WHO ATTEND");

    // To the day: the added person's check, the substitute's, and again on a move past its end.
    ends(&second, "now() + interval '20 days'").await;
    w.setting(key, json!("to_the_day")).await;
    let late = planned(30).await;
    refused(
        put_on(&late, "tutor2").await,
        "PUT ON A SESSION PAST THE END OF THEIR CHECK",
    );
    let soon = planned(10).await;
    fine(put_on(&soon, "tutor2").await, "put on");
    refused(
        moved(&soon, 31).await,
        "MOVED PAST THE END OF AN ADDED PERSON'S CHECK",
    );
    fine(moved(&soon, 15).await, "moved within it");
    let replaced = |days: i64| {
        let mut r: Record = [
            ("site_id", w.site_a),
            ("provider_id", w.id["tutor"]),
            ("beneficiary_id", w.id["child"]),
            ("substitute_id", w.id["tutor2"]),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), Value::Uuid(v)))
        .collect();
        r.insert("title".into(), Value::Text("Maths".into()));
        r.insert("starts_at".into(), Value::Time(on(days)));
        r.insert("ends_at".into(), Value::Time(on(days) + hour));
        w.s.kernel.create(&ctx, "occurrences", r)
    };
    match replaced(32).await {
        Err(PortError::Refused(r)) => assert_eq!(r.code, "occurrence.substitute_not_checked"),
        other => panic!("A SUBSTITUTE PAST THE END OF THEIR CHECK: {other:?}"),
    }
    let covered = replaced(12)
        .await
        .expect("a substitute whose check holds that day");
    let Value::Uuid(covered) = covered["id"] else {
        panic!("{covered:?}")
    };

    // The session's own provider joins it whatever became of their check since: the session stays as planned.
    ends(&first, "now() - interval '1 minute'").await;
    fine(
        put_on(&late, "tutor").await,
        "ITS OWN PROVIDER ASKED FOR AGAIN",
    );
    // So does its substitute.
    ends(&second, "now() - interval '1 minute'").await;
    fine(
        put_on(&covered.to_string(), "tutor2").await,
        "ITS SUBSTITUTE ASKED FOR AGAIN",
    );
}

/// Staff validate a tutor's dossier once the background check holds, wherever that check was decided.
#[tokio::test]
async fn a_dossier_is_validated_after_the_check() {
    let Some(w) = world().await else { return };
    let dossier = async |who: &str, kind: &str| {
        let id = Uuid::new_v4();
        w.db.exec(&format!(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id, info_meeting_on, \
             rules_accepted_on) VALUES ('{}', '{id}', '{}', 'Ana', 'Martin', '{kind}', '{}', '2026-10-01', '2026-10-02')",
            w.tenant.0, w.site_b, w.id[who]
        ))
        .await;
        format!("/v1/onboarding/{id}/steps/validation")
    };
    let validate = async |step: &str| {
        let (st, j) = w.call("POST", step, "coord_b", Some(json!({}))).await;
        (st, j["code"].clone(), j)
    };
    let refused = |(st, code, j): (StatusCode, J, J), why: &str| {
        let no = json!("individual.check_not_validated");
        assert_eq!((st, code), (StatusCode::CONFLICT, no), "{why}: {j}");
    };
    let step = dossier("tutor", "tutor").await;
    refused(validate(&step).await, "VALIDATED WITHOUT A CHECK");
    // Their check is another site's: the staff here cannot read it, and are told only that it does not hold.
    let id = w.entered("tutor").await;
    assert_eq!(w.get("coord_b", &id).await.0, StatusCode::NOT_FOUND);
    refused(validate(&step).await, "VALIDATED ON A CHECK THAT WAITS");
    let (st, j) = w.cmd("coord_a", &id, "approve", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let ends = async |at: &str| {
        w.db.exec(&format!(
            "UPDATE background_checks SET next_check_at = {at} WHERE id = '{id}'"
        ))
        .await;
    };
    ends("now() - interval '1 minute'").await;
    refused(
        validate(&step).await,
        "VALIDATED AFTER THE END OF THE CHECK",
    );
    ends("now() + interval '365 days'").await;
    let (st, _, j) = validate(&step).await;
    assert_eq!(st, StatusCode::OK, "REFUSED ON A CHECK THAT HOLDS: {j}");
    // The validated record goes to nobody else without a check; taken from its person and given back, it stays theirs.
    for who in ["tutor", "tutor2"] {
        let unit = w.site_b;
        w.db.bootstrap_member(w.tenant, ActorId(w.id[who]), unit, "tutor", &[])
            .await;
    }
    let edit = async |step: &str, mut b: J| {
        let record = step.split('/').nth(3).unwrap();
        let path = format!("/v1/records/individual/{record}");
        b["version"] = w.call("GET", &path, "manager", None).await.1["version"].clone();
        let (st, j) = w.call("PATCH", &path, "manager", Some(b)).await;
        (st, j["code"].clone(), j)
    };
    let link = async |to: J| edit(&step, json!({ "actor_id": to })).await;
    refused(
        link(json!(w.id["tutor2"])).await,
        "GIVEN TO SOMEBODY WITHOUT A CHECK",
    );
    let (st, _, j) = link(J::Null).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    refused(
        link(json!(w.id["tutor2"])).await,
        "GIVEN TO SOMEBODY WITHOUT A CHECK, FROM NOBODY",
    );
    let (st, _, j) = link(json!(w.id["tutor"])).await;
    assert_eq!(st, StatusCode::OK, "GIVEN BACK: {j}");
    // A parent needs none, and an agency can keep the two apart.
    let parents = dossier("parent", "guardian").await;
    let (st, _, j) = validate(&parents).await;
    assert_eq!(st, StatusCode::OK, "A PARENT NEEDS A CHECK: {j}");
    // Theirs, once validated, becomes no unchecked tutor's either.
    for b in [json!({ "actor_id": null }), json!({ "kind": "tutor" })] {
        let (st, _, j) = edit(&parents, b).await;
        assert_eq!(st, StatusCode::OK, "{j}");
    }
    let given = edit(&parents, json!({ "actor_id": w.id["tutor2"] })).await;
    refused(given, "A PARENT'S RECORD GIVEN TO A TUTOR WITHOUT A CHECK");
    let step = dossier("tutor2", "tutor").await;
    refused(validate(&step).await, "VALIDATED WITHOUT A CHECK");
    w.setting("background_check.dossier", json!(false)).await;
    let (st, _, j) = validate(&step).await;
    assert_eq!(st, StatusCode::OK, "ASKED WHILE IT IS OFF: {j}");
}

impl W {
    /// Who was told that a check waits since the last time, sorted by name, each with the tutor's name they read.
    async fn told(&self, seen: &mut usize) -> Vec<(&'static str, String)> {
        self.s.drain_jobs(self.tenant).await.unwrap();
        self.s.dispatch_tenant(self.tenant).await.unwrap();
        let all = self.s.channels.captured(self.tenant);
        let mut out = vec![];
        for m in &all[*seen..] {
            if m.template != "message.background_check.pending" {
                continue;
            }
            let who = self.id.iter().find(|(_, id)| **id == m.to).unwrap().0;
            out.push((*who, m.params["tutor_name"].as_str().unwrap().to_string()));
        }
        *seen = all.len();
        out.sort();
        out
    }
}

/// The staff of the site who may decide are told of a check that waits, once each: when it is sent, sent again after a
/// refusal, or moved to them; not for a correction, not the author, and nobody of another site.
#[tokio::test]
async fn staff_who_may_decide_are_told_that_a_check_waits() {
    let Some(w) = world().await else { return };
    for (who, name) in [("tutor", "Tom"), ("coord_self", "Sam")] {
        w.db.exec(&format!(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, status, actor_id) \
             VALUES ('{}', '{}', '{}', '{name}', 'Test', 'tutor', 'active', '{}')",
            w.tenant.0,
            Uuid::now_v7(),
            w.site_a,
            w.id[who]
        ))
        .await;
    }
    let at_a = ["admin", "coord_a", "coord_self", "remote_a"];
    let names = |v: &[(&'static str, String)]| v.iter().map(|x| x.0).collect::<Vec<_>>();
    let mut seen = 0;
    let id = w.entered("tutor").await;
    let first = w.told(&mut seen).await;
    assert_eq!(names(&first), at_a, "a new check waits");
    for (who, name) in &first {
        assert!(name.contains("Tom"), "{who} is not told whose: {name}");
    }
    let (st, j) = w.cmd("tutor", &id, "resubmit", again(5)).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(w.told(&mut seen).await, [], "a CORRECTION is no news");
    let (st, j) = w
        .cmd(
            "coord_a",
            &id,
            "turn_down",
            json!({ "reason": "unreadable" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(w.told(&mut seen).await, [], "a decision");
    let (st, j) = w.cmd("tutor", &id, "resubmit", again(4)).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let told = w.told(&mut seen).await;
    assert_eq!(names(&told), at_a, "NOBODY KNOWS it was sent again");
    // Their own check: the coordinator who tutors is not asked to decide it.
    w.entered("coord_self").await;
    let told = w.told(&mut seen).await;
    let others = ["admin", "coord_a", "remote_a"];
    assert_eq!(names(&told), others, "TOLD OF THEIR OWN check");
    // To the other site: its staff, who had not heard of it.
    w.db.bootstrap_member(w.tenant, ActorId(w.id["tutor"]), w.site_b, "tutor", &[])
        .await;
    let there = json!({ "site_id": w.site_b });
    let (st, j) = w.cmd("tutor", &id, "change_site", there).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let told = w.told(&mut seen).await;
    let at_b = ["admin", "coord_b", "remote_b", "two_roles"];
    assert_eq!(names(&told), at_b, "the NEW SITE does not know");
    // Away and back: those told once of the move are not told at every turn.
    for site in [w.site_a, w.site_b] {
        let to = json!({ "site_id": site });
        let (st, j) = w.cmd("tutor", &id, "change_site", to).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let told = names(&w.told(&mut seen).await);
        let again: Vec<_> = told.iter().filter(|x| at_b.contains(x)).collect();
        assert!(again.is_empty(), "TOLD AT EVERY MOVE: {again:?}");
    }
    // Decided before the message left: nobody is asked any more.
    let id = w.entered("tutor2").await;
    let (st, j) = w.cmd("coord_a", &id, "approve", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        w.told(&mut seen).await,
        [],
        "asked to decide a check ALREADY DECIDED"
    );
}

/// A message held by the hourly limit and overtaken by the decision is not sent any more.
#[tokio::test]
async fn a_held_message_asks_nobody_to_decide_a_decided_check() {
    let Some(w) = world().await else { return };
    w.setting("messaging.rate_limit_per_hour", json!(1)).await;
    let mut seen = 0;
    w.entered("tutor").await;
    assert_eq!(w.told(&mut seen).await.len(), 4, "the first check");
    let id = w.entered("tutor2").await;
    assert_eq!(w.told(&mut seen).await, [], "the second waits its turn");
    let held = "SELECT count(*) FROM deliveries WHERE state = 'pending'";
    assert_eq!(w.db.scalar(held).await, 4, "held for each of the four");
    let (st, j) = w.cmd("coord_a", &id, "approve", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let later = SystemClock.now(w.tenant) + chrono::Duration::hours(3);
    w.s.test_clock.set(w.tenant, later);
    assert_eq!(
        w.told(&mut seen).await,
        [],
        "HELD, then asked of a decided check"
    );
}

/// A check that waits anew is told anew: the next document sent before the period ends, and one sent after it ran out.
#[tokio::test]
async fn staff_are_told_of_a_renewal_and_of_a_check_sent_after_it_ran_out() {
    let Some(w) = world().await else { return };
    let who = |v: &[(&'static str, String)]| v.iter().map(|x| x.0).collect::<Vec<_>>();
    let at_a = ["admin", "coord_a", "coord_self", "remote_a"];
    let entry =
        |at: i64| json!({ "document": "honorability", "issued_on": W::day(5 - at), "sworn": true });
    let mut seen = 0;
    let id = w.entered("tutor").await;
    w.told(&mut seen).await;
    let mut at = 0;
    for (days, command, what) in [
        (336, "send_next", "A RENEWAL waits unseen"),
        (366, "resubmit", "SENT AFTER IT RAN OUT, and nobody knows"),
    ] {
        let (st, j) = w.cmd("coord_a", &id, "approve", json!({})).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        w.s.test_clock
            .advance(w.tenant, chrono::TimeDelta::days(days));
        at += days;
        assert_eq!(w.told(&mut seen).await, [], "before the tutor sends it");
        let (st, j) = w.cmd("tutor", &id, command, entry(at)).await;
        assert_eq!(st, StatusCode::OK, "{command}: {j}");
        assert_eq!(who(&w.told(&mut seen).await), at_a, "{what}");
    }
}

/// A PDF of one page with this text.
fn pdf(text: &str) -> Vec<u8> {
    let page = format!("BT /F1 12 Tf 50 700 Td ({text}) Tj ET");
    let objects = [
        "<</Type/Catalog/Pages 2 0 R>>".to_string(),
        "<</Type/Pages/Kids[3 0 R]/Count 1>>".into(),
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 595 842]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>".into(),
        format!("<</Length {}>>stream\n{page}\nendstream", page.len()),
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>".into(),
    ];
    let (mut out, mut table) = (String::from("%PDF-1.4\n"), String::new());
    for (i, o) in objects.iter().enumerate() {
        table += &format!("{:010} 00000 n \n", out.len());
        out += &format!("{} 0 obj{o}endobj\n", i + 1);
    }
    let at = out.len();
    out += &format!(
        "xref\n0 6\n0000000000 65535 f \n{table}trailer<</Size 6/Root 1 0 R>>\nstartxref\n{at}\n%%EOF"
    );
    out.into_bytes()
}

/// Where the agency turned it on, the form of a check fills in the date its PDF gives, for someone who may enter one.
/// A file that gives no date, a hostile one included, changes nothing, and no file is kept.
#[tokio::test]
async fn the_form_fills_in_the_date_of_the_document() {
    let Some(w) = world().await else { return };
    let _ = server::file_dates::PROGRAM.set(env!("CARGO_BIN_EXE_server").into());
    let read = async |who: &str, field: &str, bytes: Vec<u8>| {
        let req = Request::builder()
            .method("POST")
            .uri(format!("/v1/file-dates/background_check/{field}"))
            .header("authorization", format!("Bearer {}", w.tok[who]))
            .body(Body::from(bytes))
            .unwrap();
        let resp = app(w.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status().as_u16();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    };
    let good = || pdf("Issued in Metz, on 12/11/2026, to someone born on 01/02/1990");
    let (st, j) = read("tutor", "document_file", good()).await;
    assert_eq!(
        (st, &j["code"]),
        (409, &json!("file.not_read")),
        "READ BEFORE THE AGENCY TURNED IT ON: {j}"
    );
    w.setting("files.read_documents", json!(true)).await;
    let date = json!({ "values": { "issued_on": "2026-11-12" } });
    let got = read("tutor", "document_file", good()).await;
    assert_eq!(got, (200, date), "NOT FILLED IN");
    for who in ["parent", "child"] {
        let (st, j) = read(who, "document_file", good()).await;
        assert_eq!(st, 403, "{who} HAD A FILE READ: {j}");
    }
    let (st, _) = read("other", "document_file", good()).await;
    assert_ne!(st, 200, "ANOTHER AGENCY'S SETTING");
    let (st, j) = read("tutor", "issued_on", good()).await;
    assert_eq!((st, &j["code"]), (422, &json!("field.unknown")), "{j}");
    let bomb = include_bytes!("fixtures/unpacks-to-a-gigabyte.pdf").to_vec();
    let mut cut = good();
    cut.truncate(300);
    for (what, bytes) in [
        ("no date of issue", pdf("Born on 01/02/1990")),
        ("a birth", pdf("Issued to Ana Field, born on 01/02/1990")),
        (
            "a table",
            pdf("Date of birth  Issued on  01/02/1990  12/11/2026"),
        ),
        ("two dates", pdf("Issued 12/11/2026, issued 13/11/2026")),
        ("a photo", b"\x89PNG\r\n\x1a\n issued 12/11/2026".to_vec()),
        ("a text", b"issued 12/11/2026".to_vec()),
        ("half a file", cut),
        ("nothing", vec![]),
        ("a bomb", bomb),
    ] {
        let got = read("tutor", "document_file", bytes).await;
        assert_eq!(got, (200, json!({ "values": {} })), "READ IN {what}");
    }
    let (st, _) = read("tutor", "document_file", vec![b'%'; 11 << 20]).await;
    assert_eq!(st, 413, "LARGER THAN A FILE MAY BE");
    let kept = w.db.scalar("SELECT count(*) FROM files").await;
    assert_eq!(kept, 0, "A FILE WAS KEPT");
}

/// The process that reads a document has little memory and time and writes no file, whatever the file asks for.
#[cfg(target_os = "linux")]
#[test]
fn a_reader_is_held_to_its_limits() {
    let mut reader = std::process::Command::new(env!("CARGO_BIN_EXE_server"))
        .arg("read-document")
        .env_clear()
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    // It waits for its file: the limits are there first.
    let path = format!("/proc/{}/limits", reader.id());
    let mut said = String::new();
    for _ in 0..100 {
        std::thread::sleep(std::time::Duration::from_millis(50));
        said = std::fs::read_to_string(&path).unwrap();
        if said
            .lines()
            .any(|l| l.starts_with("Max core file size") && l.contains(" 0  "))
        {
            break;
        }
    }
    reader.kill().unwrap();
    reader.wait().unwrap();
    for (what, most) in [
        ("Max address space", "268435456"),
        ("Max cpu time", "4"),
        ("Max file size", "0"),
    ] {
        let line = said.lines().find(|l| l.starts_with(what)).unwrap();
        let set: Vec<&str> = line[what.len()..].split_whitespace().collect();
        assert_eq!(set[..2], [most, most], "A READER WITHOUT ITS LIMIT: {line}");
    }
}
