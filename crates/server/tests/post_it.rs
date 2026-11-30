//! Post-its (`packs/tutoring/blueprints/post_it.yaml`, D17) over HTTP on a real database: a member's personal notes,
//! read, listed and written by their author only. Probes: another member of the same site, the site's coordinator,
//! the manager of the agency and a manager of another agency read the note like an unknown id, do not list or count
//! it and cannot change it; nobody writes a note in someone else's name; the author cannot hand a note over. Every
//! refusal follows the positive case on the same data.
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

/// `author`, `tutor` and `coord` are at the site (`coord` manages it), `manager` runs the agency, `other` manages
/// another agency.
const PEOPLE: [&str; 5] = ["author", "tutor", "coord", "manager", "other"];

struct W {
    s: Shared,
    db: TestDb,
    tenant: TenantId,
    tok: BTreeMap<&'static str, String>,
    id: BTreeMap<&'static str, Uuid>,
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org(tenant, &[(net, None), (site, Some(net))]).await;
    let id: BTreeMap<&'static str, Uuid> = PEOPLE.iter().map(|k| (*k, Uuid::new_v4())).collect();
    let members: [(&str, Uuid, &str, Vec<Uuid>); 4] = [
        ("author", site, "tutor", vec![]),
        ("tutor", site, "tutor", vec![]),
        ("coord", site, "coordinator", vec![site]),
        ("manager", net, "manager", vec![]),
    ];
    for (who, unit, role, scope) in &members {
        db.bootstrap_member(tenant, ActorId(id[who]), *unit, role, scope)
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
    Some(W {
        s,
        db,
        tenant,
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

    async fn create(&self, who: &str, body: J) -> (StatusCode, J) {
        self.call("POST", "/v1/records/post_it", who, Some(body))
            .await
    }

    async fn get(&self, who: &str, id: &str) -> (StatusCode, J) {
        self.call("GET", &format!("/v1/records/post_it/{id}"), who, None)
            .await
    }

    async fn patch(&self, who: &str, id: &str, version: &J, mut body: J) -> (StatusCode, J) {
        body["version"] = version.clone();
        self.call(
            "PATCH",
            &format!("/v1/records/post_it/{id}"),
            who,
            Some(body),
        )
        .await
    }

    /// Ids of the notes `who` lists with `query` (`done=false`...), sorted.
    async fn listed(&self, who: &str, query: &str) -> Vec<String> {
        let (st, j) = self
            .call(
                "GET",
                &format!("/v1/records/post_it?limit=100{query}"),
                who,
                None,
            )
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

    async fn counted(&self, who: &str) -> i64 {
        let (st, j) = self
            .call("GET", "/v1/records/post_it/count", who, None)
            .await;
        assert_eq!(st, StatusCode::OK, "{who}: {j}");
        j["total"].as_i64().unwrap_or_else(|| panic!("count: {j}"))
    }

    async fn rows(&self) -> i64 {
        self.db.count(self.tenant, "post_its").await
    }
}

/// The author writes, reads, lists (open and done apart) and changes their notes; everyone else, staff of the site
/// and of the agency and another agency, reads them like an unknown id, lists and counts none, and changes none.
#[tokio::test]
async fn only_the_author_reads_and_writes_a_note() {
    let Some(w) = world().await else { return };
    let author = w.id["author"];
    let (st, open) = w
        .create(
            "author",
            json!({ "owner_id": author, "title": "Call the school", "body": "About Thursday", "due_on": "2026-12-04" }),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{open}");
    assert_eq!(
        (&open["color"], &open["done"]),
        (&json!("yellow"), &json!(false)),
        "{open}"
    );
    let (st, done) = w
        .create(
            "author",
            json!({ "owner_id": author, "title": "Book a room", "color": "blue", "done": true }),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{done}");
    let (open_id, done_id) = (
        open["id"].as_str().unwrap().to_string(),
        done["id"].as_str().unwrap().to_string(),
    );
    // The author's two tables.
    assert_eq!(
        w.listed("author", "&f.done=false").await,
        vec![open_id.clone()]
    );
    assert_eq!(
        w.listed("author", "&f.done=true").await,
        vec![done_id.clone()]
    );
    assert_eq!(w.counted("author").await, 2);
    let (st, j) = w.get("author", &open_id).await;
    assert_eq!(
        (st, &j["title"]),
        (StatusCode::OK, &json!("Call the school")),
        "{j}"
    );
    let (st, j) = w
        .patch(
            "author",
            &open_id,
            &j["version"],
            json!({ "done": true, "color": "pink" }),
        )
        .await;
    assert_eq!((st, &j["done"]), (StatusCode::OK, &json!(true)), "{j}");
    let version = j["version"].clone();

    let unknown = Uuid::new_v4().to_string();
    for who in ["tutor", "coord", "manager", "other"] {
        let (h, u) = (w.get(who, &open_id).await, w.get(who, &unknown).await);
        assert_eq!(
            h.0,
            StatusCode::NOT_FOUND,
            "{who} reads the author's note: {}",
            h.1
        );
        assert_eq!(h, u, "{who}: the author's note reads unlike an unknown id");
        assert!(
            w.listed(who, "").await.is_empty(),
            "{who} lists the author's notes"
        );
        assert_eq!(w.counted(who).await, 0, "{who} counts the author's notes");
        let (h, u) = (
            w.patch(who, &open_id, &version, json!({ "title": "Mine now" }))
                .await,
            w.patch(who, &unknown, &version, json!({ "title": "Mine now" }))
                .await,
        );
        assert_eq!(
            h.0,
            StatusCode::NOT_FOUND,
            "{who} changes the author's note: {}",
            h.1
        );
        assert_eq!(
            h, u,
            "{who}: changing the author's note answers unlike an unknown id"
        );
    }
    let (_, j) = w.get("author", &open_id).await;
    assert_eq!(
        (&j["title"], &j["version"]),
        (&json!("Call the school"), &version),
        "the note changed: {j}"
    );
}

/// Nobody writes a note in someone else's name, staff included, and the author cannot hand one over afterwards: the
/// author is fixed at create.
#[tokio::test]
async fn a_note_is_written_in_ones_own_name_only() {
    let Some(w) = world().await else { return };
    let author = w.id["author"];
    let (st, j) = w
        .create("author", json!({ "owner_id": author, "title": "Mine" }))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let id = j["id"].as_str().unwrap().to_string();
    assert_eq!(w.rows().await, 1);
    for who in ["tutor", "coord", "manager"] {
        let (st, j) = w
            .create(who, json!({ "owner_id": author, "title": "For you" }))
            .await;
        assert!(
            st == StatusCode::FORBIDDEN || st == StatusCode::NOT_FOUND,
            "{who} writes a note in the author's name: {st} {j}"
        );
    }
    // Another agency's manager naming the author: refused, and nothing is written in either agency.
    let (st, j) = w
        .create("other", json!({ "owner_id": author, "title": "For you" }))
        .await;
    assert!(
        st == StatusCode::FORBIDDEN || st == StatusCode::NOT_FOUND,
        "another agency writes a note in the author's name: {st} {j}"
    );
    assert_eq!(
        w.rows().await,
        1,
        "a note was written in someone else's name"
    );
    assert!(w.listed("author", "").await == vec![id.clone()]);
    // The author is not updatable: handing the note to the tutor is refused, and the note stays the author's.
    let (_, j) = w.get("author", &id).await;
    let (st, j) = w
        .patch(
            "author",
            &id,
            &j["version"],
            json!({ "owner_id": w.id["tutor"] }),
        )
        .await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("field.not_updatable")
        ),
        "the author hands the note over: {j}"
    );
    let (st, j) = w.get("author", &id).await;
    assert_eq!(
        (st, &j["owner_id"]),
        (StatusCode::OK, &json!(author)),
        "{j}"
    );
    assert!(w.listed("tutor", "").await.is_empty());
}
