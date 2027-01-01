//! Assessments (`packs/tutoring/blueprints/assessment.yaml`, back office D16) over HTTP on a real database: staff in
//! scope rate a pupil on seven points at one moment of the year; the pupil and their guardians read it and never
//! write it; only the current moment is editable, an ended one is read-only; one current moment per pupil and type,
//! after the ended ones. Probes: another pupil, a tutor, a coordinator of another site and another agency read it like
//! an unknown id; the system timer reads none; the pupil and the guardian cannot create, change or end one; nobody
//! changes the type, pupil, site or moment of a row. Every refusal follows the positive case on the same data.
#![cfg(feature = "testkit")]

use std::collections::BTreeMap;
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Cause, Clock, ListQuery, RecordId, Records, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

/// `tutor`, `parent` (a guardian of `child`), `child`, `child2` and `coord_a` are at site A; `coord_b` manages site B
/// and `child_b` learns there; `manager` the network; `other` manages another agency.
const PEOPLE: [&str; 9] = [
    "manager", "coord_a", "coord_b", "tutor", "parent", "child", "child2", "child_b", "other",
];

const PATH: &str = "/v1/records/assessment";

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
    world_on(manifest::tutoring()).await
}

/// The tutoring pack with the assessment's `person_label` lookup showing the pupil's `field` instead of their name.
fn person_label_showing(field: &str) -> &'static manifest::Manifest {
    let mut files: Vec<(String, String)> = manifest::tutoring_sources()
        .files
        .iter()
        .map(|(p, t)| (p.to_string(), t.to_string()))
        .collect();
    let f = files
        .iter_mut()
        .find(|(p, _)| p == "packs/tutoring/blueprints/assessment.yaml")
        .unwrap();
    let lookup = "entity: individual, by: actor_id, on: person_id,";
    assert!(f.1.contains(lookup));
    f.1 =
        f.1.replacen(lookup, &format!("{lookup} field: {field},"), 1)
            .replacen("search: [remarks, person_label,", "search: [remarks,", 1); // a date is not searched
    let m = manifest::Manifest::from_sources(&manifest::Sources {
        files: files
            .iter()
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect(),
    })
    .expect("pack with a person_label field");
    Box::leak(Box::new(m))
}

async fn world_on(man: &'static manifest::Manifest) -> Option<W> {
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
    let members: [(&str, Uuid, &str, Vec<Uuid>); 8] = [
        ("manager", net, "manager", vec![]),
        ("coord_a", site_a, "coordinator", vec![site_a]),
        ("coord_b", site_b, "coordinator", vec![site_b]),
        ("tutor", site_a, "tutor", vec![]),
        ("parent", site_a, "parent", vec![]),
        ("child", site_a, "learner", vec![]),
        ("child2", site_a, "learner", vec![]),
        ("child_b", site_b, "learner", vec![]),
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
    let s = Arc::new(AppState {
        kernel: Arc::new(db.kernel_on(clock.clone(), man)),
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

    fn body(&self, person: &str, moment: &str, extra: J) -> J {
        let mut b = json!({
            "assessment_type": "learning",
            "person_id": self.id[person],
            "site_id": self.site_a,
            "school_year": 2026,
            "moment": moment,
        });
        for (k, v) in extra.as_object().unwrap() {
            b[k] = v.clone();
        }
        b
    }

    async fn create(&self, who: &str, body: J) -> (StatusCode, J) {
        self.call("POST", PATH, who, Some(body)).await
    }

    /// An assessment of `person` at `moment` opened by `coord_a`; its row.
    async fn opened(&self, person: &str, moment: &str) -> J {
        let (st, j) = self
            .create("coord_a", self.body(person, moment, levels()))
            .await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        assert_eq!(j["status"], "ongoing", "{j}");
        j
    }

    async fn get(&self, who: &str, id: &str) -> (StatusCode, J) {
        self.call("GET", &format!("{PATH}/{id}"), who, None).await
    }

    async fn patch(&self, who: &str, id: &str, version: &J, mut body: J) -> (StatusCode, J) {
        body["version"] = version.clone();
        self.call("PATCH", &format!("{PATH}/{id}"), who, Some(body))
            .await
    }

    async fn end(&self, who: &str, id: &str) -> (StatusCode, J) {
        self.call(
            "POST",
            &format!("{PATH}/{id}/end_moment"),
            who,
            Some(json!({ "inputs": {} })),
        )
        .await
    }

    /// Ids of the assessments `who` lists, sorted.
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

    async fn rows(&self) -> i64 {
        self.db.count(self.tenant, "assessments").await
    }

    /// Asserts `who` reads `id` like an unknown id (same status and body) and does not list it.
    async fn hidden_from(&self, who: &str, id: &str) {
        let unknown = Uuid::new_v4().to_string();
        let (h, u) = (self.get(who, id).await, self.get(who, &unknown).await);
        assert_eq!(
            h.0,
            StatusCode::NOT_FOUND,
            "{who} reads the assessment: {}",
            h.1
        );
        assert_eq!(h, u, "{who}: the assessment reads unlike an unknown id");
        assert!(
            !self.listed(who).await.contains(&id.to_string()),
            "{who} lists the assessment"
        );
    }
}

fn levels() -> J {
    json!({
        "autonomy": "low", "motivation": "medium", "organisation": "high", "understanding": "medium",
        "participation": "high", "behaviour": "medium", "confidence": "low", "remarks": "A good start",
    })
}

/// Staff in scope and the pupil and their guardian read an assessment; another pupil, a tutor, a coordinator of
/// another site and another agency read it like an unknown id and do not list it; the system timer reads none.
#[tokio::test]
async fn staff_the_pupil_and_their_guardian_read_it() {
    let Some(w) = world().await else { return };
    let row = w.opened("child", "start").await;
    let id = row["id"].as_str().unwrap().to_string();
    for who in ["child", "parent", "coord_a", "manager"] {
        let (st, j) = w.get(who, &id).await;
        assert_eq!(
            (st, &j["autonomy"]),
            (StatusCode::OK, &json!("low")),
            "{who} cannot read the assessment: {j}"
        );
        assert!(w.listed(who).await.contains(&id), "{who} lists it");
    }
    for who in ["child2", "tutor", "coord_b", "child_b", "other"] {
        w.hidden_from(who, &id).await;
    }
    // Another pupil's assessment: neither this pupil nor their guardian reads it.
    let other = w.opened("child2", "start").await;
    for who in ["child", "parent"] {
        w.hidden_from(who, other["id"].as_str().unwrap()).await;
    }
    // Blanket readers: the guardian's export holds their child's row only (review of D16).
    let req = Request::builder()
        .method("GET")
        .uri(format!("{PATH}/export.csv"))
        .header("authorization", format!("Bearer {}", w.tok["parent"]))
        .body(Body::empty())
        .unwrap();
    let resp = app(w.s.clone()).oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let csv = String::from_utf8(
        resp.into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    assert!(
        csv.contains(&id),
        "the guardian's export lacks their child's row: {csv}"
    );
    assert!(
        !csv.contains(other["id"].as_str().unwrap()),
        "the guardian exports another pupil's assessment: {csv}"
    );
    assert_eq!(
        csv.lines().filter(|l| !l.trim().is_empty()).count(),
        2,
        "the guardian's export counts other rows: {csv}"
    );
    let timer = RequestCtx::system(w.tenant, Cause::Timer);
    let rid = RecordId(Uuid::parse_str(&id).unwrap());
    assert!(
        w.s.kernel.get(&timer, "assessments", rid).await.is_err(),
        "the timer reads an assessment"
    );
    let all =
        w.s.kernel
            .list(&timer, "assessments", ListQuery::default())
            .await
            .unwrap_or_default();
    assert!(all.is_empty(), "the timer lists an assessment: {all:?}");
}

/// Only staff in scope write: the pupil and the guardian read but never create, change or end; a tutor, a
/// coordinator of another site and another agency cannot either. Nobody changes the type, pupil, site or moment.
#[tokio::test]
async fn only_staff_in_scope_write() {
    let Some(w) = world().await else { return };
    for who in ["child", "parent", "tutor", "coord_b", "other"] {
        let (st, j) = w.create(who, w.body("child", "start", levels())).await;
        assert!(!st.is_success(), "{who} opened an assessment: {j}");
    }
    assert_eq!(w.rows().await, 0, "a refused write left a row");
    let row = w.opened("child", "start").await;
    let id = row["id"].as_str().unwrap().to_string();
    // Outsiders: a write answers like one on an unknown id.
    for who in ["tutor", "coord_b", "other"] {
        let unknown = Uuid::new_v4().to_string();
        let change = json!({ "autonomy": "high" });
        let (h, u) = (
            w.patch(who, &id, &row["version"], change.clone()).await,
            w.patch(who, &unknown, &row["version"], change).await,
        );
        assert_eq!(
            h.0,
            StatusCode::NOT_FOUND,
            "{who} changed the assessment: {}",
            h.1
        );
        assert_eq!(h, u, "{who}: a write reads unlike an unknown id");
        let (h, u) = (w.end(who, &id).await, w.end(who, &unknown).await);
        assert_eq!(h, u, "{who}: ending reads unlike an unknown id");
    }
    for who in ["child", "parent", "tutor", "coord_b", "other"] {
        let (st, j) = w
            .patch(who, &id, &row["version"], json!({ "autonomy": "high" }))
            .await;
        assert!(!st.is_success(), "{who} changed the assessment: {j}");
        let (st, j) = w.end(who, &id).await;
        assert!(!st.is_success(), "{who} ended the moment: {j}");
    }
    // Fixed after create, for staff too (self-grant and closed-field probes).
    for body in [
        json!({ "assessment_type": "social" }),
        json!({ "person_id": w.id["child2"] }),
        json!({ "site_id": w.site_b }),
        json!({ "moment": "end" }),
        json!({ "status": "ended" }),
        json!({ "ended_at": "2026-03-16T10:00:00Z" }),
    ] {
        let (st, j) = w.patch("coord_a", &id, &row["version"], body.clone()).await;
        assert!(!st.is_success(), "coord_a set {body}: {j}");
    }
    let (_, j) = w.get("coord_a", &id).await;
    assert_eq!(
        (&j["autonomy"], &j["version"]),
        (&json!("low"), &row["version"]),
        "a refused write changed the row: {j}"
    );
    // The positive case: the site's coordinator and the manager rate.
    let (st, j) = w
        .patch(
            "coord_a",
            &id,
            &row["version"],
            json!({ "autonomy": "high" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = w
        .patch(
            "manager",
            &id,
            &j["version"],
            json!({ "remarks": "Much better" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
}

/// The pupil must learn at the assessment's site; the levels are low, medium or high.
#[tokio::test]
async fn a_pupil_of_the_site_on_three_levels() {
    let Some(w) = world().await else { return };
    for who in ["tutor", "parent"] {
        let (st, j) = w.create("coord_a", w.body(who, "start", json!({}))).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Some("assessment.person_not_learner")
            ),
            "an assessment of {who}: {j}"
        );
    }
    // A pupil of site B, in an assessment at site A (the manager writes at both).
    let (st, j) = w
        .create("manager", w.body("child_b", "start", json!({})))
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("assessment.person_not_learner")
        ),
        "a pupil of another site: {j}"
    );
    for (field, bad) in [
        ("autonomy", json!("very_high")),
        ("confidence", json!(3)),
        ("moment", json!("summer")),
        ("assessment_type", json!("sport")),
    ] {
        let mut b = w.body("child", "start", levels());
        b[field] = bad.clone();
        let (st, j) = w.create("coord_a", b).await;
        assert_eq!(
            st,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{field} = {bad} was not refused as invalid: {j}"
        );
    }
    assert_eq!(w.rows().await, 0);
    // The positive case: no levels yet is fine (they are filled in during the moment).
    let (st, j) = w
        .create("coord_a", w.body("child", "start", json!({})))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
}

/// Only the current moment is editable: an ended moment is read-only for good; a new moment opens only once the
/// earlier one has ended, and after it; the same moment never twice.
#[tokio::test]
async fn only_the_current_moment_is_editable() {
    let Some(w) = world().await else { return };
    let start = w.opened("child", "start").await;
    let sid = start["id"].as_str().unwrap().to_string();
    // The start is still current: no middle yet.
    let (st, j) = w
        .create("coord_a", w.body("child", "middle", levels()))
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::CONFLICT, Some("assessment.moment_open")),
        "a second current moment: {j}"
    );
    // Another type and another pupil are their own sequences.
    let mut social = w.body("child", "middle", levels());
    social["assessment_type"] = json!("social");
    let (st, j) = w.create("coord_a", social).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let (st, j) = w
        .create("coord_a", w.body("child2", "middle", levels()))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    // End the start: it is read-only, for staff too, and ends once.
    let (st, ended) = w.end("coord_a", &sid).await;
    assert_eq!(st, StatusCode::OK, "{ended}");
    assert_eq!(ended["status"], "ended", "{ended}");
    assert!(ended["ended_at"].is_string(), "{ended}");
    for who in ["coord_a", "manager"] {
        let (st, j) = w
            .patch(who, &sid, &ended["version"], json!({ "autonomy": "high" }))
            .await;
        assert_eq!(
            (st, j["code"].as_str()),
            (StatusCode::CONFLICT, Some("lifecycle.read_only")),
            "{who} changed an ended moment: {j}"
        );
    }
    let (st, j) = w.end("coord_a", &sid).await;
    assert_eq!(st, StatusCode::CONFLICT, "ended twice: {j}");
    // The same moment again: the unique index answers, and the writer sees every row of the site, so it tells
    // nothing hidden.
    let (st, j) = w
        .create("coord_a", w.body("child", "start", levels()))
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::CONFLICT, Some("record.duplicate")),
        "a second start: {j}"
    );
    // The middle opens now.
    let mid = w.opened("child", "middle").await;
    let (st, j) = w.end("coord_a", mid["id"].as_str().unwrap()).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // child2 is at middle: once it has ended, a start cannot come after it.
    let (_, rows) = w
        .call("GET", &format!("{PATH}?limit=100"), "coord_a", None)
        .await;
    let c2 = rows["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["person_id"] == json!(w.id["child2"]))
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (st, j) = w.end("coord_a", &c2).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = w
        .create("coord_a", w.body("child2", "start", levels()))
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::CONFLICT, Some("assessment.moment_order")),
        "child2 is at middle: a start before it was accepted: {j}"
    );
    let (st, j) = w.create("coord_a", w.body("child", "end", levels())).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
}

/// G53: the start, middle and end moments of one pupil, site and school year are listed together (filtered on person,
/// site and school year), and only the current one offers an edit; a new school year is its own
/// sequence, and a create without a school year is refused.
#[tokio::test]
async fn the_moments_of_one_year_are_read_together() {
    let Some(w) = world().await else { return };
    let year = |person: &str, moment: &str, y: i64| {
        let mut b = w.body(person, moment, levels());
        b["school_year"] = json!(y);
        b
    };
    let mut ids = vec![];
    for m in ["start", "middle", "end"] {
        let (st, j) = w.create("coord_a", year("child", m, 2026)).await;
        assert_eq!(st, StatusCode::CREATED, "{m}: {j}");
        let id = j["id"].as_str().unwrap().to_string();
        if m != "end" {
            let (st, j) = w.end("coord_a", &id).await;
            assert_eq!(st, StatusCode::OK, "{j}");
        }
        ids.push(id);
    }
    // Another pupil at the same site and year, and the same pupil's next year (its own sequence: it opens while the
    // 2026 end moment is still current).
    let (st, j) = w.create("coord_a", year("child2", "start", 2026)).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let (st, j) = w.create("coord_a", year("child", "start", 2027)).await;
    assert_eq!(
        st,
        StatusCode::CREATED,
        "a new school year is its own sequence: {j}"
    );

    let q = format!(
        "{PATH}?f.person_id={}&f.site_id={}&f.school_year=2026&limit=100",
        w.id["child"], w.site_a
    );
    for who in ["coord_a", "manager"] {
        let (st, j) = w.call("GET", &q, who, None).await;
        assert_eq!(st, StatusCode::OK, "{who}: {j}");
        let rank = |r: &J| {
            ["start", "middle", "end"]
                .iter()
                .position(|m| r["moment"] == *m)
        };
        let mut rows = j["items"].as_array().unwrap().clone();
        rows.sort_by_key(rank);
        let got: Vec<(String, String, J)> = rows
            .iter()
            .map(|r| {
                (
                    r["id"].as_str().unwrap().to_string(),
                    r["moment"].as_str().unwrap().to_string(),
                    r["person_id"].clone(),
                )
            })
            .collect();
        let want: Vec<(String, String, J)> = ids
            .iter()
            .zip(["start", "middle", "end"])
            .map(|(id, m)| (id.clone(), m.to_string(), json!(w.id["child"])))
            .collect();
        assert_eq!(got, want, "{who}: the year's three moments of the pupil");
        let edits: Vec<J> = rows.iter().map(|r| r["_can"]["edit"].clone()).collect();
        assert_eq!(
            edits,
            [json!(false), json!(false), json!(true)],
            "{who}: only the current moment offers an edit: {j}"
        );
    }
    // The same pupil's list for another year holds that year only.
    let (_, j) = w
        .call(
            "GET",
            &format!("{PATH}?f.person_id={}&f.school_year=2027", w.id["child"]),
            "coord_a",
            None,
        )
        .await;
    assert_eq!(j["items"].as_array().map(Vec::len), Some(1), "{j}");

    let mut none = w.body("child_b", "start", levels());
    none.as_object_mut().unwrap().remove("school_year");
    none["site_id"] = json!(w.site_b);
    let (st, j) = w.create("coord_b", none).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("assessment.school_year_required")
        ),
        "an assessment without a school year: {j}"
    );
}

/// G65: assessment list rows show the pupil's name (`person_label`, the individual linked to their user id) and the
/// site's name (`site_label`); each reader reads them exactly where they read that individual and that site.
#[tokio::test]
async fn assessment_lists_name_the_pupil_and_site_under_the_readers_view() {
    let Some(w) = world().await else { return };
    // The pupil's individual, written past the kernel: staff cannot link a learner themselves (the link rule reads
    // only the memberships they see, and a family's is not one of them).
    let ind_id = Uuid::new_v4();
    w.db.exec(&format!(
        "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id) \
         VALUES ('{}', '{ind_id}', '{}', 'Grace', 'Hopper', 'learner', '{}')",
        w.tenant.0, w.site_a, w.id["child"]
    ))
    .await;
    let row = w.opened("child", "start").await;
    let id = row["id"].clone();
    let mut named = vec![];
    for who in ["coord_a", "manager", "child", "parent"] {
        let (st, l) = w.call("GET", PATH, who, None).await;
        assert_eq!(st, StatusCode::OK, "{who}: {l}");
        let r = l["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == id)
            .cloned()
            .unwrap_or_else(|| panic!("{who} lists the assessment: {l}"));
        let (sees_person, _) = w
            .call(
                "GET",
                &format!("/v1/records/individual/{ind_id}"),
                who,
                None,
            )
            .await;
        let (sees_site, _) = w
            .call(
                "GET",
                &format!("/v1/records/org_unit/{}", w.site_a),
                who,
                None,
            )
            .await;
        if sees_person == StatusCode::OK {
            named.push(who);
        }
        let expect = (
            if sees_person == StatusCode::OK {
                json!("Grace Hopper")
            } else {
                J::Null
            },
            if sees_site == StatusCode::OK {
                json!("North site")
            } else {
                J::Null
            },
        );
        assert_eq!(
            (r["person_label"].clone(), r["site_label"].clone()),
            expect,
            "{who} reads the pupil's name and the site's only where they read them: {r}"
        );
        for (words, reads) in [("hopper", sees_person), ("north", sees_site)] {
            let (_, l) = w.call("GET", &format!("{PATH}?q={words}"), who, None).await;
            let found = l["items"].as_array().unwrap().iter().any(|r| r["id"] == id);
            assert_eq!(
                found,
                reads == StatusCode::OK,
                "{who} FINDS ONE by {words}: {l}"
            );
        }
    }
    // Staff in scope read the name; the pupil reads their own where the self profile (G6) lets them read it.
    assert!(
        named.contains(&"coord_a") && named.contains(&"manager"),
        "staff in scope read the pupil's name: {named:?}"
    );
}

/// G41 with G130: a lookup that shows a field of a pupil a guardian reads as a summary shows it only if the summary
/// holds it; staff who read the whole pupil read it either way.
#[tokio::test]
async fn a_lookup_field_outside_the_summary_reads_null_for_a_guardian() {
    for (field, shown) in [
        ("first_name", json!("Grace")),
        ("entered_on", json!("2026-09-01")),
    ] {
        let Some(w) = world_on(person_label_showing(field)).await else {
            return;
        };
        let ind_id = Uuid::new_v4();
        w.db.exec(&format!(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id, entered_on) \
             VALUES ('{}', '{ind_id}', '{}', 'Grace', 'Hopper', 'learner', '{}', '2026-09-01')",
            w.tenant.0, w.site_a, w.id["child"]
        ))
        .await;
        let row = w.opened("child", "start").await;
        let (st, _) = w
            .call(
                "GET",
                &format!("/v1/records/individual/{ind_id}"),
                "parent",
                None,
            )
            .await;
        assert_eq!(
            st,
            StatusCode::OK,
            "the guardian reads the pupil (as a summary)"
        );
        for who in ["coord_a", "parent"] {
            let (st, l) = w.call("GET", PATH, who, None).await;
            assert_eq!(st, StatusCode::OK, "{who}: {l}");
            let r = l["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["id"] == row["id"])
                .cloned()
                .unwrap_or_else(|| panic!("{who} lists the assessment: {l}"));
            let expect = if who == "parent" && field == "entered_on" {
                J::Null
            } else {
                shown.clone()
            };
            assert_eq!(
                r["person_label"], expect,
                "a lookup shows a field outside the summary only to readers of the whole pupil ({who}, {field}): {r}"
            );
        }
    }
}
