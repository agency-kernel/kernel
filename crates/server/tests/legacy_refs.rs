//! Old ids (`packs/tutoring/blueprints/legacy_ref.yaml`) over HTTP on a real database: people, pairs, schools and
//! sessions may each carry the id they had in the agency's previous software. An old id names one record of its kind
//! in an agency and says nothing of another agency; only managers, who read the whole agency, write or read one; the
//! previous software's name is the agency's own setting (`legacy.source_name`), stamped by the kernel.
#![cfg(feature = "testkit")]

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

const REFS: &str = "/v1/records/legacy_ref";

struct Agency {
    site: Uuid,
    manager: String,
    coord: String,
    tutor: String,
    tutor_id: Uuid,
    admin: RequestCtx,
}

struct W {
    _db: TestDb,
    s: Shared,
    a: Agency,
    b: Agency,
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let man = manifest::tutoring();
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let s: Shared = Arc::new(AppState {
        kernel: Arc::new(db.kernel(clock.clone())),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    let a = agency(&db, &s).await;
    let b = agency(&db, &s).await;
    Some(W { _db: db, s, a, b })
}

async fn agency(db: &TestDb, s: &Shared) -> Agency {
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org(tenant, &[(net, None), (site, Some(net))]).await;
    let (mut tokens, mut ids) = (vec![], vec![]);
    for (role, unit, scope) in [
        ("manager", net, vec![net]),
        ("coordinator", site, vec![site]),
        ("tutor", site, vec![]),
        ("coordinator", net, vec![net]),
    ] {
        let id = Uuid::new_v4();
        db.bootstrap_member(tenant, ActorId(id), unit, role, &scope)
            .await;
        tokens.push(s.auth.issue(tenant, ActorId(id), 3600).unwrap());
        ids.push(id);
    }
    // The admin role (`admin.roles`) is the manager: the network's coordinator, the admin, holds it too.
    db.bootstrap_member(tenant, ActorId(ids[3]), net, "manager", &[net])
        .await;
    Agency {
        site,
        manager: tokens[0].clone(),
        coord: tokens[1].clone(),
        tutor: tokens[2].clone(),
        tutor_id: ids[2],
        admin: RequestCtx::user(tenant, ActorId(ids[3])),
    }
}

impl W {
    async fn call(&self, method: &str, path: &str, tok: &str, body: Option<J>) -> (StatusCode, J) {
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
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    /// A POST that goes through: the new record's id.
    async fn made(&self, tok: &str, path: &str, body: J) -> String {
        let (st, j) = self.call("POST", path, tok, Some(body)).await;
        assert_eq!(st, StatusCode::CREATED, "{path}: {j}");
        j["id"].as_str().unwrap().to_string()
    }

    async fn person(&self, a: &Agency, last: &str) -> String {
        let body =
            json!({ "site_id": a.site, "first_name": "Ada", "last_name": last, "kind": "learner" });
        self.made(&a.manager, "/v1/records/individual", body).await
    }

    /// The old id `old` for the record `id`, named by `by` (`person_id`...), entered by `tok`.
    async fn give(&self, tok: &str, kind: &str, by: &str, id: &str, old: &str) -> (StatusCode, J) {
        let mut b = json!({ "kind": kind, "old_id": old });
        b[by] = json!(id);
        self.call("POST", REFS, tok, Some(b)).await
    }

    async fn old_id(&self, tok: &str, entity: &str, id: &str) -> J {
        let path = format!("/v1/records/{entity}/{id}");
        let (st, j) = self.call("GET", &path, tok, None).await;
        assert_eq!(st, StatusCode::OK, "{path}: {j}");
        j["legacy_id"].clone()
    }

    async fn name_source(&self, a: &Agency, name: &str) {
        self.s
            .kernel
            .set_tenant_setting(&a.admin, "legacy.source_name", json!(name))
            .await
            .unwrap();
    }
}

fn refused(r: &(StatusCode, J)) -> (u16, &str) {
    (r.0.as_u16(), r.1["code"].as_str().unwrap_or_default())
}

#[tokio::test]
async fn an_old_id_names_one_record_of_its_kind_in_an_agency() {
    let Some(w) = world().await else { return };
    let (a, b) = (&w.a, &w.b);
    let (ada, bea) = (w.person(a, "Durand").await, w.person(a, "Martin").await);
    let elsewhere = w.person(b, "Durand").await;
    let (st, j) = w
        .give(&a.manager, "person", "person_id", &ada, "1042")
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let (st, j) = w
        .give(&b.manager, "person", "person_id", &elsewhere, "1042")
        .await;
    assert_eq!(
        st,
        StatusCode::CREATED,
        "another agency holds the same old id: {j}"
    );
    let twice = w
        .give(&a.manager, "person", "person_id", &bea, "1042")
        .await;
    assert_eq!(
        refused(&twice),
        (409, "record.duplicate"),
        "ONE HOLDER of an old id"
    );
    let second = w.give(&a.manager, "person", "person_id", &ada, "7").await;
    assert_eq!(
        refused(&second),
        (409, "record.duplicate"),
        "ONE OLD ID per person"
    );
    // The old software numbered its lists apart: the same number names a school too.
    let site = a.site.to_string();
    let (st, j) = w
        .give(&a.manager, "school", "school_id", &site, "1042")
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    // Found again by its old id, by who reads old ids: a filter tells the others nothing.
    for (tok, want) in [(&a.manager, vec![json!(ada)]), (&a.coord, vec![])] {
        let path = "/v1/records/individual?f.legacy_id=1042";
        let (st, j) = w.call("GET", path, tok, None).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let found = j["items"].as_array().unwrap().iter();
        let found: Vec<J> = found.map(|r| r["id"].clone()).collect();
        assert_eq!(found, want, "FOUND BY its old id by managers only: {j}");
    }
    // A typo is corrected in place, and never into an old id another record holds.
    let row = w
        .give(&a.manager, "person", "person_id", &bea, "1034")
        .await
        .1;
    let path = format!("{REFS}/{}", row["id"].as_str().unwrap());
    let fix = |old: &str| json!({ "old_id": old, "version": row["version"] });
    let taken = w.call("PATCH", &path, &a.manager, Some(fix("1042"))).await;
    assert_eq!(refused(&taken), (409, "record.duplicate"));
    let (st, j) = w.call("PATCH", &path, &a.manager, Some(fix("1043"))).await;
    assert_eq!((st, &j["old_id"]), (StatusCode::OK, &json!("1043")), "{j}");
}

#[tokio::test]
async fn people_pairs_schools_and_sessions_show_their_old_id_to_managers_only() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let person = w.person(a, "Durand").await;
    let service = json!({ "name": "Homework help" });
    let service = w
        .made(&a.manager, "/v1/records/service_type", service)
        .await;
    let learner = Uuid::new_v4();
    let pair = json!({ "site_id": a.site, "title": "Maths", "service_type_id": service, "provider_id": a.tutor_id,
        "beneficiary_id": learner, "starts_on": "2026-09-01" });
    let pair = w.made(&a.manager, "/v1/records/engagement", pair).await;
    let session = json!({ "site_id": a.site, "title": "Maths", "provider_id": a.tutor_id, "beneficiary_id": learner,
        "starts_at": "2027-01-12T16:00:00Z", "ends_at": "2027-01-12T17:00:00Z" });
    let session = w.made(&a.coord, "/v1/occurrences", session).await;
    let site = a.site.to_string();
    for (kind, by, entity, id) in [
        ("person", "person_id", "individual", &person),
        ("pair", "pair_id", "engagement", &pair),
        ("school", "school_id", "org_unit", &site),
        ("session", "session_id", "occurrence", &session),
    ] {
        assert_eq!(
            w.old_id(&a.manager, entity, id).await,
            J::Null,
            "{kind}: optional"
        );
        let hidden = w.give(&a.coord, kind, by, id, "A-1").await;
        assert_eq!(
            hidden.0,
            StatusCode::FORBIDDEN,
            "MANAGERS ENTER old ids: {}",
            hidden.1
        );
        let (st, j) = w.give(&a.manager, kind, by, id, "A-1").await;
        assert_eq!(st, StatusCode::CREATED, "{kind}: {j}");
        // The same answer when the old id is taken: a refusal tells a site's staff of no record elsewhere.
        assert_eq!(w.give(&a.coord, kind, by, id, "A-1").await, hidden);
        assert_eq!(
            w.old_id(&a.manager, entity, id).await,
            json!("A-1"),
            "{kind}"
        );
        assert_eq!(
            w.old_id(&a.coord, entity, id).await,
            J::Null,
            "{kind}: MANAGERS READ old ids"
        );
        let row = format!("{REFS}/{}", j["id"].as_str().unwrap());
        for tok in [&a.coord, &a.tutor, &w.b.manager] {
            assert_eq!(
                w.call("GET", &row, tok, None).await.0,
                StatusCode::NOT_FOUND,
                "{kind}"
            );
        }
    }
    // The record named is the one the kind says, and one the manager's agency holds.
    let person = w.person(a, "Martin").await;
    let wrong = w
        .give(&a.manager, "pair", "person_id", &person, "B-1")
        .await;
    assert_eq!(
        refused(&wrong),
        (422, "legacy_ref.record_of_kind"),
        "RECORD OF ITS KIND"
    );
    let none = json!({ "kind": "person", "old_id": "B-1" });
    let none = w.call("POST", REFS, &a.manager, Some(none)).await;
    assert_eq!(refused(&none), (422, "legacy_ref.record_of_kind"));
    let foreign = w.person(&w.b, "Durand").await;
    let foreign = w
        .give(&a.manager, "person", "person_id", &foreign, "B-1")
        .await;
    let unknown = Uuid::new_v4().to_string();
    let unknown = w
        .give(&a.manager, "person", "person_id", &unknown, "B-1")
        .await;
    assert_eq!(
        refused(&foreign),
        refused(&unknown),
        "another agency's record is unknown"
    );
    assert!(foreign.0.is_client_error());
}

#[tokio::test]
async fn an_old_id_keeps_the_name_of_the_software_it_came_from() {
    let Some(w) = world().await else { return };
    let (a, b) = (&w.a, &w.b);
    w.name_source(a, "Old planner").await;
    w.name_source(b, "Spreadsheet").await;
    for (g, want) in [(a, "Old planner"), (b, "Spreadsheet")] {
        let p = w.person(g, "Durand").await;
        let (st, j) = w.give(&g.manager, "person", "person_id", &p, "1").await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        assert_eq!(j["source"], json!(want), "SOURCE of the agency: {j}");
    }
    // Entered under one name, it keeps it when the agency changes the setting; an empty setting stamps nothing.
    w.name_source(a, "").await;
    let p = w.person(a, "Martin").await;
    let (st, j) = w.give(&a.manager, "person", "person_id", &p, "2").await;
    assert_eq!((st, &j["source"]), (StatusCode::CREATED, &J::Null), "{j}");
    let (_, j) = w
        .call("GET", &format!("{REFS}?sort=old_id"), &a.manager, None)
        .await;
    let sources: Vec<&J> = j["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["source"])
        .collect();
    assert_eq!(sources, vec![&json!("Old planner"), &J::Null], "{j}");
    // Never the client's.
    let p = w.person(a, "Petit").await;
    let own = json!({ "kind": "person", "old_id": "3", "person_id": p, "source": "Mine" });
    let (st, j) = w.call("POST", REFS, &a.manager, Some(own)).await;
    assert_eq!(
        st,
        StatusCode::UNPROCESSABLE_ENTITY,
        "the client sends no source: {j}"
    );
}

/// The system timer has no job on old ids: it reads and lists none (policy `no-system-reads-legacy-refs`).
#[tokio::test]
async fn the_timer_reads_no_old_id() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let p = w.person(a, "Durand").await;
    let (st, j) = w.give(&a.manager, "person", "person_id", &p, "1").await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let timer = RequestCtx::system(a.admin.tenant, Cause::Timer);
    let id = RecordId(Uuid::parse_str(j["id"].as_str().unwrap()).unwrap());
    let k = &w.s.kernel;
    assert!(
        k.get(&timer, "legacy_refs", id).await.is_err(),
        "THE TIMER reads an old id"
    );
    let all = k.list(&timer, "legacy_refs", ListQuery::default()).await;
    assert!(
        all.unwrap_or_default().is_empty(),
        "THE TIMER lists an old id"
    );
}
