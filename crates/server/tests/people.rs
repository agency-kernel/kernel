//! People directory (`packs/tutoring/blueprints/individual.yaml`) over HTTP on a real database: the list the session
//! pickers and the staff directory page read, served by the generic records edge. Probes for a coordinator scoped to
//! one site against a manager of the agency: the list, its total, grouped counts and the CSV export are filtered by
//! the caller's Cedar residual; no answer changes when people the caller cannot see are added (same names
//! included); a hidden person and an unknown id are refused with the same answer, on read and on write; a write
//! cannot move a person out of the writer's view; another agency sees nobody.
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

struct W {
    s: Shared,
    /// The network: the parent of both sites.
    net: Uuid,
    site_a: Uuid,
    site_b: Uuid,
    manager: String,
    /// A coordinator who manages site A only.
    coord_a: String,
    /// A remote coordinator: plans remote sessions across sites, reads the whole directory.
    remote: String,
    /// The remote coordinator's user id.
    remote_actor: Uuid,
    /// A manager of another agency, and a site of that agency.
    other_manager: String,
    other_site: Uuid,
    tenant: TenantId,
    /// A coordinator of the whole network: tenant settings (modules on or off) are theirs to set.
    admin: kernel_api::RequestCtx,
    /// The test database (kept for the world's lifetime; owner access for set-up).
    db: TestDb,
}

async fn world() -> Option<W> {
    world_on(manifest::tutoring()).await
}

/// The tutoring pack with one more line in its config (`command.related_max: 1`), for a test of its own.
fn pack_with_config(config: &str) -> &'static manifest::Manifest {
    let anchor = "occurrence.late_alert_minutes: 5";
    let owned: Vec<(String, String)> = manifest::tutoring_sources()
        .files
        .iter()
        .map(|(p, t)| {
            let t = if *p == "packs/tutoring/config.yaml" {
                assert!(t.contains(anchor), "config lost {anchor}");
                t.replacen(anchor, &format!("{anchor}\n  {config}"), 1)
            } else {
                t.to_string()
            };
            (p.to_string(), t)
        })
        .collect();
    let m = manifest::Manifest::from_sources(&manifest::Sources {
        files: owned
            .iter()
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect(),
    })
    .unwrap_or_else(|e| panic!("{e}"));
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
    let (m, c) = (Uuid::new_v4(), Uuid::new_v4());
    db.bootstrap_member(tenant, ActorId(m), net, "manager", &[])
        .await;
    db.bootstrap_member(tenant, ActorId(c), site_a, "coordinator", &[site_a])
        .await;
    let admin = Uuid::new_v4();
    db.bootstrap_admin(tenant, ActorId(admin), net, &[net])
        .await;
    let rc = Uuid::new_v4();
    db.bootstrap_member(tenant, ActorId(rc), net, "remote_coordinator", &[net])
        .await;
    let other = TenantId(Uuid::new_v4());
    db.add_tenant(other, true).await;
    let (other_site, om) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org(other, &[(other_site, None)]).await;
    db.bootstrap_member(other, ActorId(om), other_site, "manager", &[])
        .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    // These tests are about the directory, not the edge: its rate keys at their declared maximum.
    let kernel = Arc::new(
        server::edge::widest_rates(man)
            .into_iter()
            .fold(db.kernel_on(clock.clone(), man), |k, (key, v)| {
                k.with_platform_setting(key, v).unwrap()
            }),
    );
    // The pack's own policies (the people directory block at the end of `policies.cedar`): nothing published.
    let s = Arc::new(AppState {
        kernel,
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    let manager = s.auth.issue(tenant, ActorId(m), 3600).unwrap();
    let coord_a = s.auth.issue(tenant, ActorId(c), 3600).unwrap();
    let remote = s.auth.issue(tenant, ActorId(rc), 3600).unwrap();
    let other_manager = s.auth.issue(other, ActorId(om), 3600).unwrap();
    Some(W {
        s,
        net,
        site_a,
        site_b,
        manager,
        coord_a,
        remote,
        remote_actor: rc,
        other_manager,
        other_site,
        tenant,
        admin: kernel_api::RequestCtx::user(tenant, ActorId(admin)),
        db,
    })
}

impl W {
    async fn call(&self, method: &str, path: &str, tok: &str, body: Option<J>) -> (StatusCode, J) {
        let (st, _, text) = self.raw(method, path, tok, body).await;
        (st, serde_json::from_str(&text).unwrap_or(J::Null))
    }
    async fn raw(
        &self,
        method: &str,
        path: &str,
        tok: &str,
        body: Option<J>,
    ) -> (StatusCode, axum::http::HeaderMap, String) {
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
        let (st, h) = (resp.status(), resp.headers().clone());
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, h, String::from_utf8_lossy(&bytes).to_string())
    }
    /// `raw` with `X-Acting-For: subject`.
    async fn raw_for(
        &self,
        method: &str,
        path: &str,
        tok: &str,
        subject: Uuid,
        body: Option<J>,
    ) -> (StatusCode, axum::http::HeaderMap, String) {
        let b = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {tok}"))
            .header("x-acting-for", subject.to_string());
        let req = match body {
            Some(j) => b
                .header("content-type", "application/json")
                .body(Body::from(j.to_string()))
                .unwrap(),
            None => b.body(Body::empty()).unwrap(),
        };
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let (st, h) = (resp.status(), resp.headers().clone());
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, h, String::from_utf8_lossy(&bytes).to_string())
    }
    async fn get(&self, tok: &str, id: &str) -> (StatusCode, J) {
        self.call("GET", &format!("/v1/records/individual/{id}"), tok, None)
            .await
    }
    async fn rename(&self, tok: &str, id: &str) -> (StatusCode, J) {
        let body = json!({ "first_name": "Probe", "version": 1 });
        self.call(
            "PATCH",
            &format!("/v1/records/individual/{id}"),
            tok,
            Some(body),
        )
        .await
    }
    /// A person added by the manager; returns its id.
    async fn person(&self, site: Uuid, first: &str, last: &str, kind: &str) -> String {
        let (st, j) = self
            .call(
                "POST",
                "/v1/records/individual",
                &self.manager,
                Some(json!({ "site_id": site, "first_name": first, "last_name": last, "kind": kind })),
            )
            .await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        j["id"].as_str().unwrap().to_string()
    }
    /// Display names of a list answer, in order, and its total.
    async fn names(&self, tok: &str, query: &str) -> (Vec<String>, i64) {
        let (st, j) = self
            .call("GET", &format!("/v1/records/individual{query}"), tok, None)
            .await;
        assert_eq!(st, StatusCode::OK, "{query}: {j}");
        let names = j["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["display_name"].as_str().unwrap().to_string())
            .collect();
        (names, j["total"].as_i64().unwrap())
    }
    /// Everything a coordinator can learn about the directory from its read routes, as text.
    async fn coordinator_view(&self) -> Vec<String> {
        let mut out = vec![];
        for q in [
            "/v1/records/individual",
            "/v1/records/individual?sort=-site_label",
            "/v1/records/individual?sort=display_name&f.kind=tutor&f.status=active",
            "/v1/records/individual?q=Ada",
            "/v1/records/individual?q=Sol",
            "/v1/records/individual?limit=1&offset=1",
            "/v1/records/individual/count?by=kind,status",
            "/v1/records/individual/count?q=Sol",
            "/v1/records/individual/export.csv",
        ] {
            let (st, h, text) = self.raw("GET", q, &self.coord_a, None).await;
            // A refused probe would compare two equal refusals and prove nothing.
            assert_eq!(st, StatusCode::OK, "{q}: {text}");
            // Row versions and timestamps are the coordinator's own records; nothing else may move.
            out.push(format!(
                "{q} -> {st} truncated={:?} {text}",
                h.get("x-export-truncated")
            ));
        }
        out
    }
}

/// The picker and directory lists: a manager reads every person of the agency, a coordinator only the people of
/// the site they manage, with totals and grouped counts to match; `kind` and `status` only narrow the list.
#[tokio::test]
async fn coordinator_lists_their_site_manager_the_agency() {
    let Some(w) = world().await else { return };
    w.person(w.site_a, "Ada", "North", "tutor").await;
    w.person(w.site_a, "Leo", "North", "learner").await;
    w.person(w.site_b, "Sol", "South", "tutor").await;
    w.person(w.site_b, "Mia", "South", "guardian").await;
    let gone = w.person(w.site_a, "Ivo", "North", "tutor").await;
    let (st, j) = w
        .call(
            "PATCH",
            &format!("/v1/records/individual/{gone}"),
            &w.manager,
            Some(json!({ "status": "archived", "version": 1 })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");

    let (names, total) = w.names(&w.manager, "?sort=display_name").await;
    assert_eq!(
        (names, total),
        (
            vec![
                "Ada North".into(),
                "Ivo North".into(),
                "Leo North".into(),
                "Mia South".into(),
                "Sol South".into()
            ],
            5
        )
    );
    let (names, total) = w.names(&w.coord_a, "?sort=display_name").await;
    assert_eq!(
        (names, total),
        (
            vec!["Ada North".into(), "Ivo North".into(), "Leo North".into()],
            3
        ),
        "a coordinator of one site lists only that site's people"
    );
    // The provider picker: active tutors.
    let picker = "?sort=display_name&f.kind=tutor&f.status=active";
    assert_eq!(
        w.names(&w.manager, picker).await,
        (vec!["Ada North".into(), "Sol South".into()], 2)
    );
    assert_eq!(
        w.names(&w.coord_a, picker).await,
        (vec!["Ada North".into()], 1)
    );
    // The beneficiary picker: learners.
    assert_eq!(
        w.names(&w.coord_a, "?f.kind=learner").await,
        (vec!["Leo North".into()], 1)
    );
    // Asking for the other site's people by filter narrows inside the residual: nothing, not a refusal.
    let other_site = format!("?f.site_id={}", w.site_b);
    assert_eq!(w.names(&w.coord_a, &other_site).await, (vec![], 0));
    assert_eq!(w.names(&w.manager, &other_site).await.1, 2);
    // Grouped counts follow the same view.
    let (st, j) = w
        .call(
            "GET",
            "/v1/records/individual/count?by=kind",
            &w.coord_a,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        (j["total"].clone(), j["by"]["kind"].clone()),
        (json!(3), json!({ "tutor": 2, "learner": 1 })),
        "{j}"
    );
    // The site label is the coordinator's own site; a coordinator changes these people and adds others.
    let (_, j) = w
        .call("GET", "/v1/records/individual", &w.coord_a, None)
        .await;
    assert!(
        j["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["site_label"] == "North site" && r["_can"]["edit"] == true),
        "{j}"
    );
    assert_eq!(j["can"]["create"], true, "{j}");
    let (_, j) = w
        .call("GET", "/v1/records/individual", &w.manager, None)
        .await;
    assert_eq!(j["can"]["create"], true, "{j}");
    // A remote coordinator reads the whole agency, edits no row there and adds people who take part at a distance.
    assert_eq!(w.names(&w.remote, "").await.1, 5);
    let (_, j) = w
        .call("GET", "/v1/records/individual", &w.remote, None)
        .await;
    assert!(
        j["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["_can"]["edit"] == false),
        "a remote coordinator may change an individual: {j}"
    );
    assert_eq!(j["can"]["create"], true, "{j}");
    let first = j["items"][0]["id"].as_str().unwrap().to_string();
    let (st, j) = w
        .call(
            "PATCH",
            &format!("/v1/records/individual/{first}"),
            &w.remote,
            Some(json!({ "first_name": "Probe", "version": 1 })),
        )
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{j}");
    // Another agency sees nobody of this one.
    assert_eq!(w.names(&w.other_manager, "").await, (vec![], 0));
}

/// Status tabs on the people pages (G22): every declared status (`pre_registered`, `active`, `suspended`, `archived`)
/// is set on create and by a plain edit, filters the list through the edge (`f.status` and a typed `in`), and counts
/// by status, each under the reader's own view: a coordinator of one site counts only that site's people. A value
/// that is not a declared status is refused, not answered with every row.
#[tokio::test]
async fn status_tabs_filter_and_count_every_person_status() {
    let Some(w) = world().await else { return };
    const STATUSES: [&str; 4] = ["pre_registered", "active", "suspended", "archived"];
    for (site, last) in [(w.site_a, "North"), (w.site_b, "South")] {
        for (i, status) in STATUSES.iter().enumerate() {
            let first = ["Ada", "Bea", "Cy", "Dan"][i];
            let (st, j) = w
                .call(
                    "POST",
                    "/v1/records/individual",
                    &w.manager,
                    Some(json!({ "site_id": site, "first_name": first, "last_name": last, "kind": "tutor", "status": status })),
                )
                .await;
            assert_eq!(st, StatusCode::CREATED, "{status}: {j}");
            assert_eq!(j["status"], json!(status), "{j}");
        }
    }
    // A status change is a plain edit (no guard): an active site-B person is suspended, then reactivated.
    let eve = w.person(w.site_b, "Eve", "South", "learner").await;
    for (status, version) in [("suspended", 1), ("active", 2)] {
        let (st, j) = w
            .call(
                "PATCH",
                &format!("/v1/records/individual/{eve}"),
                &w.manager,
                Some(json!({ "status": status, "version": version })),
            )
            .await;
        assert_eq!((st, &j["status"]), (StatusCode::OK, &json!(status)), "{j}");
    }

    // Each tab: the manager lists both sites, the site-A coordinator site A only, totals to match.
    for (status, manager, coordinator) in [
        (
            "pre_registered",
            vec!["Ada North", "Ada South"],
            vec!["Ada North"],
        ),
        (
            "active",
            vec!["Bea North", "Bea South", "Eve South"],
            vec!["Bea North"],
        ),
        ("suspended", vec!["Cy North", "Cy South"], vec!["Cy North"]),
        (
            "archived",
            vec!["Dan North", "Dan South"],
            vec!["Dan North"],
        ),
    ] {
        let q = format!("?sort=display_name&f.status={status}");
        let want = |v: Vec<&str>| {
            let n = v.len() as i64;
            (v.into_iter().map(String::from).collect::<Vec<_>>(), n)
        };
        assert_eq!(
            w.names(&w.manager, &q).await,
            want(manager.clone()),
            "manager, {status}"
        );
        assert_eq!(
            w.names(&w.coord_a, &q).await,
            want(coordinator.clone()),
            "site coordinator, {status}"
        );
        // The typed filter the tabs send for several states at once agrees with the plain one for one state.
        let typed = format!(
            "?sort=display_name&filter={}",
            urlencode(&json!({ "field": "status", "op": "in", "values": [status] }).to_string())
        );
        assert_eq!(
            w.names(&w.manager, &typed).await,
            want(manager),
            "typed, {status}"
        );
        // The count of one tab equals its list's total.
        let (st, j) = w
            .call(
                "GET",
                &format!("/v1/records/individual/count?f.status={status}"),
                &w.coord_a,
                None,
            )
            .await;
        assert_eq!(st, StatusCode::OK, "{j}");
        assert_eq!(j["total"], json!(coordinator.len()), "{status}: {j}");
    }
    // Several states in one tab ("not archived").
    let open = format!(
        "?filter={}",
        urlencode(
            &json!({ "field": "status", "op": "not_in", "values": ["archived"] }).to_string()
        )
    );
    assert_eq!(w.names(&w.manager, &open).await.1, 7);
    assert_eq!(w.names(&w.coord_a, &open).await.1, 3);

    // The tab badges: one grouped count by status, under each reader's own view.
    let by_status = |tok: String| {
        let w = &w;
        async move {
            let (st, j) = w
                .call("GET", "/v1/records/individual/count?by=status", &tok, None)
                .await;
            assert_eq!(st, StatusCode::OK, "{j}");
            (j["total"].clone(), j["by"]["status"].clone())
        }
    };
    assert_eq!(
        by_status(w.manager.clone()).await,
        (
            json!(9),
            json!({ "pre_registered": 2, "active": 3, "suspended": 2, "archived": 2 })
        ),
        "the manager's status counts"
    );
    assert_eq!(
        by_status(w.coord_a.clone()).await,
        (
            json!(4),
            json!({ "pre_registered": 1, "active": 1, "suspended": 1, "archived": 1 })
        ),
        "the site coordinator's status counts (site B's people not counted)"
    );
    // Another agency counts nobody of this one.
    assert_eq!(by_status(w.other_manager.clone()).await.0, json!(0));

    // A value that is not a declared status is refused, plain or typed, on the list and the count: a mistyped tab
    // never answers with every row.
    for q in [
        "/v1/records/individual?f.status=gone".to_string(),
        "/v1/records/individual/count?f.status=gone".to_string(),
        format!(
            "/v1/records/individual?filter={}",
            urlencode(&json!({ "field": "status", "op": "in", "values": ["gone"] }).to_string())
        ),
    ] {
        let (st, j) = w.call("GET", &q, &w.manager, None).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{q}: {j}");
    }
    // ... and so is a status nobody declared, on create and on edit.
    let (st, j) = w
        .call(
            "PATCH",
            &format!("/v1/records/individual/{eve}"),
            &w.manager,
            Some(json!({ "status": "gone", "version": 3 })),
        )
        .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{j}");
}

/// No read answer of a coordinator changes when people they cannot see are added, even people whose names match
/// the coordinator's search, sort or counts: lists, totals, paging, grouped counts and the export.
#[tokio::test]
async fn answers_never_vary_with_hidden_people() {
    let Some(w) = world().await else { return };
    w.person(w.site_a, "Ada", "North", "tutor").await;
    w.person(w.site_a, "Leo", "North", "learner").await;
    w.person(w.site_a, "Una", "North", "staff").await;
    let before = w.coordinator_view().await;
    assert!(
        before[0].contains("Ada North") && before[0].contains("\"total\":3"),
        "{}",
        before[0]
    );
    // The other site gets people with the same and with searched-for names, every kind, and an archived one.
    w.person(w.site_b, "Ada", "North", "tutor").await;
    w.person(w.site_b, "Sol", "South", "tutor").await;
    w.person(w.site_b, "Sol", "Aaron", "staff").await;
    w.person(w.site_b, "Zed", "South", "guardian").await;
    let hidden = w.person(w.site_b, "Ada", "Zulu", "learner").await;
    let (st, j) = w
        .call(
            "PATCH",
            &format!("/v1/records/individual/{hidden}"),
            &w.manager,
            Some(json!({ "status": "archived", "version": 1 })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let after = w.coordinator_view().await;
    for (b, a) in before.iter().zip(&after) {
        assert_eq!(
            b, a,
            "a coordinator's answer changed with people they cannot see"
        );
    }
    // The manager does see them (the probe above is not empty by construction).
    assert_eq!(w.names(&w.manager, "?q=Sol").await.1, 2);
}

/// A person the caller may not see and an id that names nobody get the same answer, on every route that takes an
/// id: read, change and a change that would move a visible person to a site outside the writer's view.
#[tokio::test]
async fn hidden_and_unknown_people_are_refused_alike() {
    let Some(w) = world().await else { return };
    let mine = w.person(w.site_a, "Ada", "North", "tutor").await;
    let hidden = w.person(w.site_b, "Sol", "South", "tutor").await;
    let unknown = Uuid::new_v4().to_string();
    for tok in [&w.coord_a, &w.other_manager] {
        let (h, u) = (w.get(tok, &hidden).await, w.get(tok, &unknown).await);
        assert_eq!(
            h.0,
            StatusCode::NOT_FOUND,
            "a hidden person reads unlike an unknown id: {}",
            h.1
        );
        assert_eq!(h, u, "a hidden person reads unlike an unknown id");
        let (h, u) = (w.rename(tok, &hidden).await, w.rename(tok, &unknown).await);
        assert_eq!(h.0, StatusCode::NOT_FOUND, "{}", h.1);
        assert_eq!(
            h, u,
            "a hidden person's change is refused unlike an unknown id's"
        );
    }
    // The hidden person is untouched.
    let (_, j) = w
        .call(
            "GET",
            &format!("/v1/records/individual/{hidden}"),
            &w.manager,
            None,
        )
        .await;
    assert_eq!(
        (j["first_name"].as_str(), j["version"].as_i64()),
        (Some("Sol"), Some(1)),
        "{j}"
    );
    // The coordinator changes their own site's person, but cannot move them to a site outside their view: the same
    // answer as a site that does not exist.
    let (st, j) = w
        .call(
            "PATCH",
            &format!("/v1/records/individual/{mine}"),
            &w.coord_a,
            Some(json!({ "first_name": "Adah", "version": 1 })),
        )
        .await;
    assert_eq!(
        (st, j["display_name"].as_str()),
        (StatusCode::OK, Some("Adah North")),
        "{j}"
    );
    let mut moves = vec![];
    for site in [w.site_b, Uuid::new_v4()] {
        let (st, j) = w
            .call(
                "PATCH",
                &format!("/v1/records/individual/{mine}"),
                &w.coord_a,
                Some(json!({ "site_id": site, "version": 2 })),
            )
            .await;
        moves.push((st, j["code"].clone()));
    }
    assert_eq!(
        moves[0].0,
        StatusCode::NOT_FOUND,
        "a coordinator moved a person to a site outside their view: {moves:?}"
    );
    assert_eq!(
        moves[0], moves[1],
        "a hidden site is refused unlike an unknown one"
    );
    // A coordinator adds nobody at a site they do not see, whether it exists or not.
    let mut adds = vec![];
    for site in [w.site_b, Uuid::now_v7()] {
        let (st, j) = w
            .call(
                "POST",
                "/v1/records/individual",
                &w.coord_a,
                Some(json!({ "site_id": site, "first_name": "New", "last_name": "Person", "kind": "tutor" })),
            )
            .await;
        adds.push((st, j["code"].clone()));
    }
    assert_eq!(adds[0].0, StatusCode::NOT_FOUND, "A HIDDEN SITE: {adds:?}");
    assert_eq!(
        adds[0], adds[1],
        "a hidden site is told from an unknown one"
    );
    assert_eq!(w.names(&w.manager, "?q=Person").await.1, 0);
}

/// Search matches only what the reader is shown: the declared search columns (first and last name, shown to anyone
/// who sees the row). A term found only in a column the search does not read (the site label, which is masked for
/// a reader who cannot see the site), or only in people the reader cannot see, finds nobody, and the answer is the
/// same as for a term that matches nothing.
#[tokio::test]
async fn search_finds_nothing_through_hidden_data() {
    let Some(w) = world().await else { return };
    w.person(w.site_a, "Ada", "North", "tutor").await;
    w.person(w.site_b, "Sol", "Quill", "tutor").await;
    let none = |tok: String, q: &'static str| {
        let w = &w;
        async move {
            let (st, list) = w
                .call("GET", &format!("/v1/records/individual?q={q}"), &tok, None)
                .await;
            let (_, count) = w
                .call(
                    "GET",
                    &format!("/v1/records/individual/count?q={q}&by=kind"),
                    &tok,
                    None,
                )
                .await;
            (st, list, count)
        }
    };
    for tok in [&w.coord_a, &w.manager] {
        let nothing = none(tok.clone(), "Zzzqx").await;
        assert_eq!(
            (nothing.0, nothing.1["total"].as_i64()),
            (StatusCode::OK, Some(0)),
            "{nothing:?}"
        );
        // "site" is only in the site labels ("North site", "South site"), never in a name.
        assert_eq!(
            none(tok.clone(), "site").await,
            nothing,
            "a search matched a column the search does not read"
        );
    }
    // "Quill" is only the name of a person the coordinator cannot see.
    assert_eq!(
        none(w.coord_a.clone(), "Quill").await,
        none(w.coord_a.clone(), "Zzzqx").await,
        "a search found someone through a person the reader cannot see"
    );
    assert_eq!(w.names(&w.manager, "?q=Quill").await.1, 1);
}

/// People pickers (G16, feat/individual-actor): an individual names the user id the rest of the pack knows the person
/// by (`actor_id`). Staff link it to a user holding a membership at the individual's site; the rule reads only those
/// memberships, so a person's roles elsewhere change nothing, and it runs when the link changes. Not unique (ia-1).
/// The picker lists linked individuals only (`actor_id` is_not_empty), under the caller's view, and sends `actor_id`.
#[tokio::test]
async fn individuals_link_the_user_id_pickers_send() {
    let Some(w) = world().await else { return };
    let (tutor_a, kid_a, kid_b) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let (tutor_b, parent_a, referent_a) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    for (who, site, role) in [
        (tutor_a, w.site_a, "tutor"),
        (tutor_b, w.site_b, "tutor"),
        (parent_a, w.site_a, "parent"),
        (referent_a, w.site_a, "referent"),
        (kid_a, w.site_a, "learner"),
        // kid_a also holds a role this coordinator may not see.
        (kid_a, w.site_b, "learner"),
        (kid_b, w.site_b, "learner"),
    ] {
        w.db.bootstrap_member(w.tenant, ActorId(who), site, role, &[])
            .await;
    }
    let ta = w.person(w.site_a, "Tess", "Avery", "tutor").await;
    let la = w.person(w.site_a, "Lou", "Avery", "learner").await;
    let unlinked = w.person(w.site_a, "Una", "Avery", "learner").await;
    let lb = w.person(w.site_b, "Lee", "Brook", "learner").await;
    let link = |id: &str, actor: J, tok: &str| {
        let (path, tok) = (format!("/v1/records/individual/{id}"), tok.to_string());
        let w = &w;
        async move {
            let (_, cur) = w.call("GET", &path, &tok, None).await;
            w.call(
                "PATCH",
                &path,
                &tok,
                Some(json!({ "actor_id": actor, "version": cur["version"] })),
            )
            .await
        }
    };
    let rule = (
        StatusCode::UNPROCESSABLE_ENTITY,
        json!("individual.actor_not_member"),
    );
    let c = w.coord_a.clone();

    // The site's coordinator links a tutor and a learner of the site, whatever else the learner holds elsewhere.
    for (id, actor) in [(&ta, tutor_a), (&la, kid_a)] {
        let (st, j) = link(id, json!(actor), &c).await;
        assert_eq!(
            (st, &j["actor_id"]),
            (StatusCode::OK, &json!(actor.to_string())),
            "{j}"
        );
    }
    // Refused by the rule alike: an id nobody holds, a user with no membership at this individual's site, a user
    // whose role there does not go with the individual's kind (a learner individual and a tutor).
    for (actor, who) in [
        (Uuid::new_v4(), "an unknown id"),
        (kid_b, "a member of another site"),
        (tutor_a, "a tutor for a learner individual"),
    ] {
        let (st, j) = link(&unlinked, json!(actor), &c).await;
        assert_eq!((st, j["code"].clone()), rule, "{who}: {j}");
    }
    // Not unique: a second individual may name the same user (a refusal would tell of one the writer cannot see).
    let (st, j) = link(&unlinked, json!(kid_a), &c).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = link(&unlinked, J::Null, &c).await;
    assert_eq!(
        (st, &j["actor_id"]),
        (StatusCode::OK, &J::Null),
        "unlinking: {j}"
    );
    // A manager reads staff and family memberships, never a learner's (fam-4, gcc-3): the relation reads what the
    // writer sees (`read: visible`), so a hidden membership neither refuses nor helps. A manager linking a guardian
    // individual of site A gets the exact answer (the parent there links, an unknown id is refused); linking a
    // learner individual, they get the same answer whether or not the user is a learner there. The site's
    // coordinator, who sees the site's families and learners, gets the exact answer.
    let ga = w.person(w.site_a, "Gus", "Avery", "guardian").await;
    let mut manager_answers = vec![];
    for (id, actor) in [
        (&ga, parent_a),
        (&ga, Uuid::new_v4()),
        (&lb, kid_b),
        (&lb, Uuid::new_v4()),
    ] {
        let (st, j) = link(id, json!(actor), &w.manager).await;
        manager_answers.push((st, j["code"].clone()));
    }
    assert_eq!(
        manager_answers,
        vec![
            (StatusCode::OK, J::Null),
            rule.clone(),
            rule.clone(),
            rule.clone()
        ],
        "manager: a guardian links to a parent they see, learner links answer alike"
    );
    let (st, j) = link(&ga, json!(parent_a), &c).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "the site's coordinator links the parent: {j}"
    );
    let (st, j) = link(&ga, J::Null, &c).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // Staff the manager sees: a referent of site A links to a staff individual of site A, at create too; a tutor of
    // site B does not link to a tutor individual of site A (the site narrows what is read).
    let (st, j) = w
        .call(
            "POST",
            "/v1/records/individual",
            &w.manager,
            Some(json!({ "site_id": w.site_a, "first_name": "Rae", "last_name": "Ref", "kind": "staff", "actor_id": referent_a })),
        )
        .await;
    assert_eq!(
        (st, &j["actor_id"]),
        (StatusCode::CREATED, &json!(referent_a.to_string())),
        "create with a link: {j}"
    );
    let ta2 = w.person(w.site_a, "Tia", "Avery", "tutor").await;
    let (st, j) = link(&ta2, json!(tutor_b), &w.manager).await;
    assert_eq!(
        (st, j["code"].clone()),
        rule,
        "a tutor of another site: {j}"
    );

    // The picker: linked individuals only, under the caller's view. The coordinator of site A gets the three linked
    // people of site A (never the unlinked ones, never site B's).
    let picker = format!(
        "?filter={}&sort=last_name",
        urlencode(r#"{"field":"actor_id","op":"is_not_empty"}"#)
    );
    let (st, j) = w
        .call("GET", &format!("/v1/records/individual{picker}"), &c, None)
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let mut sent: Vec<String> = j["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["actor_id"].as_str().unwrap().to_string())
        .collect();
    sent.sort();
    let mut want = vec![
        tutor_a.to_string(),
        kid_a.to_string(),
        referent_a.to_string(),
    ];
    want.sort();
    assert_eq!((sent, j["total"].clone()), (want, json!(3)), "{j}");

    // The site decides what the rule reads: a manager moving a linked tutor's individual to site B, sending the same
    // user back, is refused (the tutor holds no membership there).
    let (_, cur) = w.get(&w.manager, &ta).await;
    let (st, j) = w
        .call(
            "PATCH",
            &format!("/v1/records/individual/{ta}"),
            &w.manager,
            Some(json!({ "site_id": w.site_b, "actor_id": tutor_a, "version": cur["version"] })),
        )
        .await;
    assert_eq!(
        (st, j["code"].clone()),
        rule,
        "moved to site B with the same user: {j}"
    );

    // The kind decides the role the rule asks for. A linked person's kind is locked (G6), so staff unlink, then send
    // the new kind with the link: a tutor's user linked as a learner is refused. Linked back as a tutor, it passes.
    // A kind is changed by who may create the new one: a manager, at first.
    let patch = |tok: &String, body: J| {
        let (w, c, ta, tok) = (&w, &c, &ta, tok.clone());
        async move {
            let (_, cur) = w.get(c, ta).await;
            let mut body = body;
            body["version"] = cur["version"].clone();
            w.call(
                "PATCH",
                &format!("/v1/records/individual/{ta}"),
                &tok,
                Some(body),
            )
            .await
        }
    };
    let (st, j) = patch(&c, json!({ "actor_id": null })).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = patch(
        &w.manager,
        json!({ "kind": "learner", "actor_id": tutor_a }),
    )
    .await;
    assert_eq!(
        (st, j["code"].clone()),
        rule,
        "a kind change keeps the rule: {j}"
    );
    let (st, j) = patch(&c, json!({ "actor_id": tutor_a })).await;
    assert_eq!(st, StatusCode::OK, "linked back as a tutor: {j}");

    // Checked when the link changes: a rename that sends the same actor back passes after the membership is gone.
    w.db.exec(&format!(
        "DELETE FROM memberships WHERE tenant_id = '{}' AND actor_id = '{tutor_a}'",
        w.tenant.0
    ))
    .await;
    let (_, cur) = w.get(&c, &ta).await;
    let (st, j) = w
        .call(
            "PATCH",
            &format!("/v1/records/individual/{ta}"),
            &c,
            Some(json!({ "first_name": "Tessa", "actor_id": tutor_a, "version": cur["version"] })),
        )
        .await;
    assert_eq!(
        (st, &j["first_name"]),
        (StatusCode::OK, &json!("Tessa")),
        "{j}"
    );
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// G88: a pupil's profile flags (a minor or not) are personal data of minors, internal like the birth date: a
/// remote coordinator, who reads every person but no internal field, reads null and cannot single out the pupils
/// holding one by filtering; staff of the pupil's site read and filter them.
#[tokio::test]
async fn profile_flags_are_internal_for_a_remote_coordinator() {
    let Some(w) = world().await else { return };
    let mut ids = vec![];
    for (first, flags) in [("Nina", json!(["minor"])), ("Noah", J::Null)] {
        let body = json!({ "site_id": w.site_a, "first_name": first, "last_name": "Field", "kind": "learner", "profile_flags": flags });
        let (st, j) = w
            .call("POST", "/v1/records/individual", &w.manager, Some(body))
            .await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        ids.push(j["id"].as_str().unwrap().to_string());
    }
    let (_, j) = w.get(&w.manager, &ids[0]).await;
    assert_eq!(
        j["profile_flags"],
        json!(["minor"]),
        "staff read the flags: {j}"
    );
    let (_, j) = w.get(&w.remote, &ids[0]).await;
    assert_eq!(
        j["profile_flags"],
        J::Null,
        "a remote coordinator reads no profile flags: {j}"
    );
    let q = format!(
        "/v1/records/individual?limit=100&filter={}",
        urlencode(r#"{"field":"profile_flags","op":"contains_any","values":["minor"]}"#)
    );
    let found = |tok: String| {
        let (w, q, want) = (&w, q.clone(), ids[0].clone());
        async move {
            let (st, j) = w.call("GET", &q, &tok, None).await;
            assert_eq!(st, StatusCode::OK, "{j}");
            j["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["id"].as_str() == Some(want.as_str()))
        }
    };
    assert!(found(w.manager.clone()).await, "staff filter on the flags");
    assert!(
        !found(w.remote.clone()).await,
        "a remote coordinator cannot single out the pupils with special needs by filtering"
    );
}

/// Runs the onboarding module's step command on person `id`, as the module does (the kernel port, in the caller's
/// name), setting `dates`; answers the person as the edge reads it.
async fn step(
    w: &W,
    who: &kernel_api::RequestCtx,
    id: &str,
    dates: &[(&str, &str)],
) -> Result<J, kernel_api::PortError> {
    use kernel_api::{Record, RecordId, Records, Value};
    let id = RecordId(Uuid::parse_str(id).unwrap());
    let cur = Records::get(&*w.s.kernel, who, "individuals", id).await?;
    let mut fields = Record::from([("version".to_string(), cur["version"].clone())]);
    for (f, d) in dates {
        fields.insert(f.to_string(), Value::Date(d.parse().unwrap()));
    }
    w.s.kernel
        .command(
            who,
            "individuals",
            id,
            "onboarding_step",
            Record::new(),
            fields,
        )
        .await?;
    let manager = w.manager.clone();
    Ok(w.get(&manager, &id.0.to_string()).await.1)
}

/// The onboarding step dates (ADR 032, k-command-no-lifecycle): no generic create, update or command edge writes
/// them; the module's command does, a command that moves no state on a person, with the person's edit access and
/// only its own fields.
#[tokio::test]
async fn the_onboarding_step_dates_are_written_only_by_the_modules_command() {
    let Some(w) = world().await else { return };
    let person =
        json!({ "site_id": w.site_a, "first_name": "Ada", "last_name": "Step", "kind": "tutor" });
    let (st, p) = w
        .call(
            "POST",
            "/v1/records/individual",
            &w.manager,
            Some(person.clone()),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{p}");
    let id = p["id"].as_str().unwrap().to_string();
    let wall = "ADR 032: a step date written by a generic edge";
    let mut dated = person.clone();
    dated["info_meeting_on"] = json!("2026-09-02");
    let (st, j) = w
        .call("POST", "/v1/records/individual", &w.manager, Some(dated))
        .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{wall}: {j}");
    let patch = json!({ "version": p["version"], "info_meeting_on": "2026-09-02" });
    let (st, j) = w
        .call(
            "PATCH",
            &format!("/v1/records/individual/{id}"),
            &w.manager,
            Some(patch),
        )
        .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{wall}: {j}");
    let cmd = json!({ "fields": { "version": p["version"], "info_meeting_on": "2026-09-02" } });
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/records/individual/{id}/onboarding_step"),
            &w.manager,
            Some(cmd),
        )
        .await;
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::UNPROCESSABLE_ENTITY, &json!("command.unknown")),
        "{wall}: {j}"
    );
    assert_eq!(
        w.get(&w.manager, &id).await.1["onboarding_steps"],
        json!(0),
        "{wall}"
    );

    // The module's command: a person's own fields only, by whoever may edit the person.
    let notes = step(&w, &w.admin, &id, &[("entered_on", "2026-09-01")]).await;
    match notes {
        Err(kernel_api::PortError::Invalid(r)) => {
            assert_eq!(r.code, "command.field_not_allowed", "{r:?}")
        }
        other => panic!("a step wrote a field that is not a step's: {other:?}"),
    }
    let remote = kernel_api::RequestCtx::user(w.tenant, ActorId(w.remote_actor));
    let by_reader = step(&w, &remote, &id, &[("info_meeting_on", "2026-09-02")]).await;
    assert!(
        matches!(by_reader, Err(kernel_api::PortError::Forbidden)),
        "ADR 032: a step done by a reader without edit: {by_reader:?}"
    );
    let j = step(&w, &w.admin, &id, &[("info_meeting_on", "2026-09-02")])
        .await
        .expect("a step");
    assert_eq!(
        (&j["info_meeting_on"], &j["onboarding_steps"]),
        (&json!("2026-09-02"), &json!(1)),
        "{j}"
    );
    // The row says who could run the step (through the module's route): an editor yes, a reader no.
    let wall = "a command that moves no state is flagged as for no state";
    assert_eq!(j["_can"]["onboarding_step"], json!(true), "{wall}: {j}");
    let (_, r) = w.get(&w.remote, &id).await;
    assert_eq!(r["_can"]["onboarding_step"], json!(false), "{r}");
}

/// The people profile (D1, G22, G23, G70, G71): a person's profile fields, with contact fields and notes masked by
/// audience (staff who look after the person read them, a remote coordinator reads null), the computed engagement
/// end and onboarding steps, the profile rules (name length on create and on change, birth date range, engagement
/// length, exit after entry) and the multi-select filter `contains_any`.
#[tokio::test]
async fn the_people_profile_masks_contacts_and_holds_its_rules() {
    let Some(w) = world().await else { return };
    let create = |extra: J| {
        let mut body = json!({ "site_id": w.site_a, "first_name": "Nora", "last_name": "Field", "kind": "learner" });
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let w = &w;
        async move {
            w.call("POST", "/v1/records/individual", &w.manager, Some(body))
                .await
        }
    };
    let (st, p) = create(json!({
        "status": "pre_registered", "gender": "female", "birth_date": "2014-05-01",
        "email": "nora@example.org", "phone": "+15550101", "address_line": "1 Main Street", "postal_code": "75001",
        "city": "Springfield", "department": "75", "notes": "Prefers mornings", "exit_reason": "Moved away",
        "modes": ["in_person", "remote"], "volunteer_roles": ["teacher"],
        "entered_on": "2026-09-01", "engagement_starts_on": "2026-09-15", "engagement_months": 6, "hours_target": 40
    }))
    .await;
    assert_eq!(st, StatusCode::CREATED, "{p}");
    let id = p["id"].as_str().unwrap().to_string();
    // Two onboarding steps done, through the module's command (ADR 032).
    let p = step(
        &w,
        &w.admin,
        &id,
        &[
            ("info_meeting_on", "2026-09-02"),
            ("rules_accepted_on", "2026-09-03"),
        ],
    )
    .await
    .expect("two steps");
    // Computed by the database from the record's own fields.
    assert_eq!(
        (
            &p["engagement_ends_on"],
            &p["onboarding_steps"],
            &p["status"]
        ),
        (&json!("2027-03-15"), &json!(2), &json!("pre_registered")),
        "{p}"
    );
    // The steps done as keys (G-PCA-5), next to their count: what a `steps` cell draws.
    assert_eq!(
        p["onboarding_done"],
        json!({ "info_meeting": true, "rules": true, "record": false, "contract": false, "certificate": false }),
        "the steps done as keys: {p}"
    );

    // Contacts and notes by audience: the manager and the site's coordinator read them, the remote coordinator
    // (who reads the directory) reads null, and the rest of the profile alike.
    const MASKED: [&str; 9] = [
        "email",
        "phone",
        "address_line",
        "postal_code",
        "city",
        "notes",
        "exit_reason",
        "birth_date",
        "gender",
    ];
    for (tok, who) in [(&w.manager, "manager"), (&w.coord_a, "site coordinator")] {
        let (st, j) = w.get(tok, &id).await;
        assert_eq!(st, StatusCode::OK, "{who}: {j}");
        assert_eq!(j["email"], json!("nora@example.org"), "{who}: {j}");
        assert_eq!(j["notes"], json!("Prefers mornings"), "{who}: {j}");
        assert_eq!(
            (&j["birth_date"], &j["gender"], &j["exit_reason"]),
            (&json!("2014-05-01"), &json!("female"), &json!("Moved away")),
            "{who}: {j}"
        );
    }
    let (st, j) = w.get(&w.remote, &id).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // Beyond their site they read how to reach the person, and nothing else of it (owner, 26 Dec, k-read-scopes).
    let reach = (&j["email"], &j["phone"]);
    assert_eq!(
        reach,
        (&json!("nora@example.org"), &json!("+15550101")),
        "{j}"
    );
    for f in &MASKED[2..] {
        assert_eq!(j[*f], J::Null, "remote coordinator reads {f}: {j}");
    }
    assert_eq!(
        (&j["department"], &j["modes"], &j["onboarding_steps"]),
        (&json!("75"), &json!(["in_person", "remote"]), &json!(2)),
        "{j}"
    );
    // The list and the export, as the remote coordinator: the same fields read empty there.
    let (st, list) = w
        .call("GET", "/v1/records/individual?limit=100", &w.remote, None)
        .await;
    assert_eq!(st, StatusCode::OK, "{list}");
    let row = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == json!(id))
        .cloned()
        .unwrap_or_else(|| panic!("the remote coordinator lists the person: {list}"));
    let reach = (&row["email"], &row["phone"]);
    assert_eq!(
        reach,
        (&json!("nora@example.org"), &json!("+15550101")),
        "{row}"
    );
    for f in &MASKED[2..] {
        assert_eq!(row[*f], J::Null, "remote coordinator lists {f}: {row}");
    }
    let (st, _, csv) = w
        .raw(
            "GET",
            "/v1/records/individual/export.csv?fields=first_name,email,phone,birth_date,gender,exit_reason,notes",
            &w.remote,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{csv}");
    // The person is exported, with the masked columns present (by their labels) and empty.
    let header = csv.lines().next().unwrap_or_default();
    for col in [
        "Email",
        "Phone",
        "Birth date",
        "Gender",
        "Exit reason",
        "Notes",
    ] {
        assert!(
            header.contains(col),
            "the export names the {col} column: {csv}"
        );
    }
    assert!(
        csv.lines()
            .any(|l| l.starts_with(r#""Nora","nora@example.org","#)
                && l.contains("+15550101")
                && l.ends_with(r#","","","","""#)),
        "the remote coordinator exports the contacts, the other masked columns empty: {csv}"
    );
    for secret in ["2014-05-01", "female", "Moved away", "Prefers mornings"] {
        assert!(
            !csv.contains(secret),
            "remote coordinator exports {secret}: {csv}"
        );
    }

    // The rules, each with its own code.
    for (extra, code) in [
        (json!({ "first_name": "N" }), "individual.name_too_short"),
        (
            json!({ "birth_date": "2025-06-01" }),
            "individual.birth_date_out_of_range",
        ),
        (
            json!({ "birth_date": "1900-01-01" }),
            "individual.birth_date_out_of_range",
        ),
        (
            json!({ "engagement_starts_on": "2026-09-15", "engagement_months": 5 }),
            "individual.engagement_months_not_offered",
        ),
        (
            json!({ "entered_on": "2026-09-01", "exited_on": "2026-08-01" }),
            "individual.exit_before_entry",
        ),
    ] {
        let (st, j) = create(extra.clone()).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some(code)),
            "{extra}: {j}"
        );
    }
    let (st, j) = create(json!({ "modes": ["by_post"] })).await;
    assert_eq!(
        st,
        StatusCode::UNPROCESSABLE_ENTITY,
        "an undeclared mode: {j}"
    );

    // Boundaries: the range ends of the counts, entry and exit on one day, every offered engagement length, a birth
    // date just inside and just outside 3 years (the rule's 1095 days, the server's clock).
    let today = kernel_api::Utc::now().date_naive();
    let days_ago = |n: i64| (today - chrono::Duration::days(n)).to_string();
    for (extra, ok) in [
        (json!({ "hours_target": 0 }), true),
        (json!({ "hours_target": 2000 }), true),
        (json!({ "hours_target": 2001 }), false),
        (
            json!({ "entered_on": "2026-09-01", "exited_on": "2026-09-01" }),
            true,
        ),
        (
            json!({ "engagement_starts_on": "2026-01-31", "engagement_months": 3 }),
            true,
        ),
        (
            json!({ "engagement_starts_on": "2026-01-31", "engagement_months": 12 }),
            true,
        ),
        (json!({ "birth_date": days_ago(1097) }), true),
        (json!({ "birth_date": days_ago(1093) }), false),
    ] {
        let (st, j) = create(extra.clone()).await;
        assert_eq!(st == StatusCode::CREATED, ok, "{extra}: {j}");
    }
    // The end of a month runs to the last day of the shorter month.
    let (_, j) =
        create(json!({ "engagement_starts_on": "2025-11-30", "engagement_months": 3 })).await;
    assert_eq!(j["engagement_ends_on"], json!("2026-02-28"), "{j}");

    // Followed by a staff person the writer sees: never a learner, never oneself; a hidden or unknown individual is
    // refused alike (the reference check), and so is another agency's.
    let staff = w.person(w.site_a, "Sam", "Staff", "staff").await;
    let staff_b = w.person(w.site_b, "Sid", "Staff", "staff").await;
    let pupil = w.person(w.site_a, "Pia", "Pupil", "learner").await;
    let set_manager = |id: String, managed: J, tok: String| {
        let w = &w;
        async move {
            let (_, cur) = w.get(&tok, &id).await;
            w.call(
                "PATCH",
                &format!("/v1/records/individual/{id}"),
                &tok,
                Some(json!({ "managed_by": managed, "version": cur["version"] })),
            )
            .await
        }
    };
    let (st, j) = set_manager(id.clone(), json!(staff), w.manager.clone()).await;
    assert_eq!(
        (st, &j["managed_by_label"]),
        (StatusCode::OK, &json!("Sam Staff")),
        "{j}"
    );
    for (who_id, managed, who) in [
        (id.clone(), json!(pupil), "a learner"),
        (staff.clone(), json!(staff), "oneself"),
    ] {
        let (st, j) = set_manager(who_id, managed, w.manager.clone()).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Some("individual.manager_not_staff")
            ),
            "{who}: {j}"
        );
    }
    let (st, theirs) = w
        .call(
            "POST",
            "/v1/records/individual",
            &w.other_manager,
            Some(json!({ "site_id": w.other_site, "first_name": "Tom", "last_name": "Their", "kind": "staff" })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{theirs}");
    let mut refs = vec![];
    for managed in [json!(staff_b), json!(Uuid::new_v4()), theirs["id"].clone()] {
        let (st, j) = set_manager(id.clone(), managed, w.coord_a.clone()).await;
        refs.push((st, j["code"].clone()));
    }
    assert_eq!(
        refs[0], refs[1],
        "a hidden staff person differs from an unknown id"
    );
    assert_eq!(
        refs[2], refs[1],
        "another agency's person differs from an unknown id"
    );
    assert_eq!(refs[0].1, json!("field.ref_not_found"), "{refs:?}");

    // A one-letter name written before the rule stays editable: a whole-form edit that sends it back unchanged
    // passes; changing a name to one letter does not.
    let legacy = w.person(w.site_a, "Lu", "Old", "learner").await;
    w.db.exec(&format!(
        "UPDATE individuals SET first_name = 'L' WHERE tenant_id = '{}' AND id = '{legacy}'",
        w.tenant.0
    ))
    .await;
    let (_, cur) = w.get(&w.manager, &legacy).await;
    let path = format!("/v1/records/individual/{legacy}");
    let (st, j) = w
        .call(
            "PATCH",
            &path,
            &w.manager,
            Some(json!({ "first_name": "L", "last_name": "Old", "department": "13", "version": cur["version"] })),
        )
        .await;
    assert_eq!(
        (st, &j["department"]),
        (StatusCode::OK, &json!("13")),
        "a one-letter name sent back unchanged: {j}"
    );
    let (st, j) = w
        .call(
            "PATCH",
            &path,
            &w.manager,
            Some(json!({ "last_name": "O", "version": j["version"] })),
        )
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("individual.name_too_short")
        ),
        "{j}"
    );

    // contains_any on a multi-select: people taking part remotely; an undeclared option is refused.
    let filter = |f: &str| format!("/v1/records/individual?filter={}", urlencode(f));
    let (st, j) = w
        .call(
            "GET",
            &filter(r#"{"field":"modes","op":"contains_any","values":["remote"]}"#),
            &w.manager,
            None,
        )
        .await;
    assert_eq!(
        (st, &j["total"]),
        (StatusCode::OK, &json!(1)),
        "contains_any remote: {j}"
    );
    assert_eq!(j["items"][0]["id"], json!(id), "contains_any remote: {j}");
    let (st, j) = w
        .call(
            "GET",
            &format!(
                "/v1/records/individual/count?filter={}",
                urlencode(r#"{"field":"volunteer_roles","op":"contains_any","values":["teacher","civic_service"]}"#)
            ),
            &w.manager,
            None,
        )
        .await;
    assert_eq!((st, &j["total"]), (StatusCode::OK, &json!(1)), "{j}");
    let (st, j) = w
        .call(
            "GET",
            &filter(r#"{"field":"modes","op":"contains_any","values":["by_post"]}"#),
            &w.manager,
            None,
        )
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("filter.not_an_option")
        ),
        "an undeclared option: {j}"
    );
}

/// A guardian's children (G24): the people whose user id a guardian's memberships list in `children`, each counted
/// once (a child listed on two memberships, or whose user id two directory rows hold, counts once), filterable and sortable. Both reads are under the reader's
/// own view: the site-A coordinator reads the site-A family membership but not site B's, and counts only the children
/// they may see (a site-B child listed at site A is left out); a network coordinator reads them all, and so does a
/// manager, who reads a family's membership across the agency (owner decision, 4 Dec); a remote coordinator, who never
/// reads a family's membership (its children list), counts nothing. Another guardian's children never count.
#[tokio::test]
async fn a_guardian_counts_the_children_the_reader_may_see() {
    let Some(w) = world().await else { return };
    let t = w.tenant.0;
    let (g, h) = (Uuid::new_v4(), Uuid::new_v4());
    let kids: Vec<Uuid> = (0..5).map(|_| Uuid::new_v4()).collect();
    let person = |kind: &'static str, first: &'static str, site: Uuid, actor: Uuid| {
        let w = &w;
        async move {
            let (st, j) = w
                .call(
                    "POST",
                    "/v1/records/individual",
                    &w.manager,
                    Some(json!({ "site_id": site, "first_name": first, "last_name": "Family", "kind": kind })),
                )
                .await;
            assert_eq!(st, StatusCode::CREATED, "{j}");
            let id = j["id"].as_str().unwrap().to_string();
            // The link is set-up data here (the link rule has its own test above).
            w.db.exec(&format!("UPDATE individuals SET actor_id = '{actor}' WHERE tenant_id = '{t}' AND id = '{id}';"))
                .await;
            id
        }
    };
    let gina = person("guardian", "Gina", w.site_a, g).await;
    let hugo = person("guardian", "Hugo", w.site_a, h).await;
    // Children: three at site A, two at site B.
    for (i, (first, site)) in [
        ("Ann", w.site_a),
        ("Ben", w.site_a),
        ("Cal", w.site_b),
        ("Dot", w.site_b),
        ("Eli", w.site_a),
    ]
    .into_iter()
    .enumerate()
    {
        person("learner", first, site, kids[i]).await;
    }
    // Ben's user id on a second directory row (not unique, lesson ia-1): still one child.
    person("learner", "Benny", w.site_a, kids[1]).await;
    // Gina's memberships: at site A for Ann, Ben and Cal (Cal lives at site B), at site B for Ben (again) and Dot.
    // Hugo's, at site A: Eli.
    let membership = |who: Uuid, site: Uuid, children: &[Uuid]| {
        format!(
            "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope, children) VALUES ('{t}', '{}', '{who}', '{site}', 'parent', '[]', '{}');",
            Uuid::new_v4(),
            json!(children.iter().map(|u| u.to_string()).collect::<Vec<_>>())
        )
    };
    w.db.exec(
        &[
            membership(g, w.site_a, &[kids[0], kids[1], kids[2]]),
            membership(g, w.site_b, &[kids[1], kids[3]]),
            membership(h, w.site_a, &[kids[4]]),
        ]
        .concat(),
    )
    .await;
    let net_coord = Uuid::new_v4();
    w.db.bootstrap_member(w.tenant, ActorId(net_coord), w.net, "coordinator", &[w.net])
        .await;
    let net = w.s.auth.issue(w.tenant, ActorId(net_coord), 3600).unwrap();
    let count = |id: String, tok: String| {
        let w = &w;
        async move {
            let (st, list) = w
                .call(
                    "GET",
                    "/v1/records/individual?limit=100&f.kind=guardian",
                    &tok,
                    None,
                )
                .await;
            assert_eq!(st, StatusCode::OK, "{list}");
            let row = list["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["id"] == json!(id))
                .cloned();
            row.map(|r| r["children_count"].as_i64().unwrap_or(-1))
                .unwrap_or(-2)
        }
    };
    assert_eq!(
        count(hugo.clone(), w.coord_a.clone()).await,
        1,
        "another guardian's children are their own"
    );
    assert_eq!(
        count(gina.clone(), w.coord_a.clone()).await,
        2,
        "site-A coordinator: Ann and Ben once (Cal is hidden, site B's membership unread)"
    );
    assert_eq!(
        count(gina.clone(), net.clone()).await,
        4,
        "network coordinator: Ann, Ben once, Cal and Dot"
    );
    assert_eq!(
        count(gina.clone(), w.manager.clone()).await,
        4,
        "a manager reads every family's membership: Ann, Ben once, Cal and Dot"
    );
    assert_eq!(
        count(gina.clone(), w.remote.clone()).await,
        0,
        "a remote coordinator reads no family membership either"
    );
    assert_eq!(count(hugo.clone(), net.clone()).await, 1, "Hugo: Eli alone");

    // Filterable and sortable under the same view.
    let names = |path: String, tok: String| {
        let w = &w;
        async move {
            let (st, j) = w.call("GET", &path, &tok, None).await;
            assert_eq!(st, StatusCode::OK, "{j}");
            j["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| r["first_name"].as_str().unwrap().to_string())
                .collect::<Vec<_>>()
        }
    };
    assert_eq!(
        names(
            "/v1/records/individual?f.kind=guardian&sort=-children_count".into(),
            net.clone()
        )
        .await,
        ["Gina", "Hugo"]
    );
    assert_eq!(
        names(
            "/v1/records/individual?f.kind=guardian&f.children_count=2".into(),
            w.coord_a.clone()
        )
        .await,
        ["Gina"],
        "the filter reads the reader's own count"
    );
    assert_eq!(
        names(
            "/v1/records/individual?f.kind=guardian&f.children_count=4".into(),
            w.coord_a.clone()
        )
        .await,
        Vec::<String>::new(),
        "a count the reader cannot see matches nothing"
    );
    assert_eq!(
        names(
            "/v1/records/individual?f.kind=guardian&f.children_count=4".into(),
            w.manager.clone()
        )
        .await,
        ["Gina"],
        "the manager filters on the count they read"
    );
    assert_eq!(
        names(
            "/v1/records/individual?f.kind=guardian&f.children_count=0".into(),
            w.remote.clone()
        )
        .await,
        ["Gina", "Hugo"],
        "a remote coordinator, who reads no family membership, counts 0 for each"
    );
}

/// The contact columns of the people lists (G23): staff who look after a person (the manager, the site's
/// coordinator) list their email and phone; a provider (tutor) or a guardian lists no one else's, on any read route:
/// their list holds their own row alone (their own contacts, `self_view`), the other person reads like an unknown
/// id, and neither the export nor a search finds the other person's contacts.
#[tokio::test]
async fn staff_list_contacts_providers_and_guardians_do_not() {
    let Some(w) = world().await else { return };
    let (tutor, parent) = (Uuid::new_v4(), Uuid::new_v4());
    w.db.bootstrap_member(w.tenant, ActorId(tutor), w.site_a, "tutor", &[])
        .await;
    w.db.bootstrap_member(w.tenant, ActorId(parent), w.site_a, "parent", &[])
        .await;
    // The manager adds the people with their contacts; the site's coordinator links the provider and the guardian
    // to their users (the coordinator sees the memberships the link is checked against).
    let add = |first: &str, last: &str, kind: &str, email: &str, phone: &str| {
        let body = json!({ "site_id": w.site_a, "first_name": first, "last_name": last, "kind": kind, "email": email, "phone": phone });
        let w = &w;
        async move {
            let (st, j) = w
                .call("POST", "/v1/records/individual", &w.manager, Some(body))
                .await;
            assert_eq!(st, StatusCode::CREATED, "{j}");
            j["id"].as_str().unwrap().to_string()
        }
    };
    let nora = add("Nora", "Field", "learner", "nora@example.test", "+15550101").await;
    let tom = add("Tom", "Tutor", "tutor", "tom@example.test", "+15550102").await;
    let gil = add(
        "Gil",
        "Guardian",
        "guardian",
        "gil@example.test",
        "+15550103",
    )
    .await;
    for (id, actor) in [(&tom, tutor), (&gil, parent)] {
        let (st, j) = w
            .call(
                "PATCH",
                &format!("/v1/records/individual/{id}"),
                &w.coord_a,
                Some(json!({ "actor_id": actor, "version": 1 })),
            )
            .await;
        assert_eq!(st, StatusCode::OK, "{j}");
    }
    let contacts = |list: &J| -> Vec<(String, J, J)> {
        let mut v: Vec<_> = list["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                (
                    r["display_name"].as_str().unwrap().to_string(),
                    r["email"].clone(),
                    r["phone"].clone(),
                )
            })
            .collect();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        v
    };
    // Staff: the contact columns, filled for every person they look after.
    for (tok, who) in [(&w.manager, "manager"), (&w.coord_a, "site coordinator")] {
        let (st, list) = w
            .call("GET", "/v1/records/individual?limit=100", tok, None)
            .await;
        assert_eq!(st, StatusCode::OK, "{who}: {list}");
        assert_eq!(
            contacts(&list),
            vec![
                (
                    "Gil Guardian".into(),
                    json!("gil@example.test"),
                    json!("+15550103")
                ),
                (
                    "Nora Field".into(),
                    json!("nora@example.test"),
                    json!("+15550101")
                ),
                (
                    "Tom Tutor".into(),
                    json!("tom@example.test"),
                    json!("+15550102")
                ),
            ],
            "{who} lists the contact columns"
        );
        let (st, _, csv) = w
            .raw(
                "GET",
                "/v1/records/individual/export.csv?fields=first_name,email,phone",
                tok,
                None,
            )
            .await;
        assert_eq!(st, StatusCode::OK, "{csv}");
        assert!(
            csv.contains("nora@example.test") && csv.contains("+15550101"),
            "{who} exports the contacts: {csv}"
        );
    }
    // A provider and a guardian: their own row and contacts only; nobody else's contacts on any route.
    for (actor, own, own_email, other_emails, who) in [
        (
            tutor,
            "Tom Tutor",
            "tom@example.test",
            ["nora@example.test", "gil@example.test"],
            "tutor",
        ),
        (
            parent,
            "Gil Guardian",
            "gil@example.test",
            ["nora@example.test", "tom@example.test"],
            "guardian",
        ),
    ] {
        let tok = w.s.auth.issue(w.tenant, ActorId(actor), 3600).unwrap();
        let (st, list) = w
            .call("GET", "/v1/records/individual?limit=100", &tok, None)
            .await;
        assert_eq!(st, StatusCode::OK, "{who}: {list}");
        let rows = contacts(&list);
        assert_eq!(
            rows.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(),
            vec![own],
            "the {who} lists their own row alone: {list}"
        );
        assert_eq!(rows[0].1, json!(own_email), "{who}: {list}");
        let (_, _, csv) = w
            .raw(
                "GET",
                "/v1/records/individual/export.csv?fields=first_name,email,phone",
                &tok,
                None,
            )
            .await;
        let (_, _, search) = w
            .raw("GET", "/v1/records/individual?q=Nora", &tok, None)
            .await;
        let (_, _, count) = w
            .raw("GET", "/v1/records/individual/count?by=kind", &tok, None)
            .await;
        let (st, _, read) = w
            .raw("GET", &format!("/v1/records/individual/{nora}"), &tok, None)
            .await;
        assert_eq!(st, StatusCode::NOT_FOUND, "the {who} reads Nora: {read}");
        for text in [list.to_string(), csv, search, count, read] {
            for secret in other_emails.iter().chain(&["+15550101"]) {
                assert!(
                    !text.contains(secret),
                    "the {who} reads another person's contact {secret}: {text}"
                );
            }
        }
    }
}

/// Activity counts on a person (D2): pairs, sessions and attendances keyed on the user id the person holds
/// (`actor_id`), only in the listed states, each under the reader's own view of the counted records, sortable, and 0
/// for a tenant with the scheduling module off (a platform entity counting a module's records, gated at read time).
#[tokio::test]
async fn a_person_counts_their_pairs_sessions_and_attendance() {
    let Some(w) = world().await else { return };
    let (tutor, kid) = (Uuid::new_v4(), Uuid::new_v4());
    for (who, role) in [(tutor, "tutor"), (kid, "learner")] {
        w.db.bootstrap_member(w.tenant, ActorId(who), w.site_a, role, &[])
            .await;
    }
    let link = |kind: &'static str, first: &'static str, actor: Uuid| {
        let w = &w;
        async move {
            let (st, j) = w
                .call(
                    "POST",
                    "/v1/records/individual",
                    &w.manager,
                    Some(json!({ "site_id": w.site_a, "first_name": first, "last_name": "Count", "kind": kind })),
                )
                .await;
            assert_eq!(st, StatusCode::CREATED, "{j}");
            let id = j["id"].as_str().unwrap().to_string();
            let (st, j) = w
                .call(
                    "PATCH",
                    &format!("/v1/records/individual/{id}"),
                    &w.coord_a,
                    Some(json!({ "actor_id": actor, "version": j["version"] })),
                )
                .await;
            assert_eq!(st, StatusCode::OK, "{j}");
            id
        }
    };
    let t_ind = link("tutor", "Tom", tutor).await;
    let k_ind = link("learner", "Kim", kid).await;
    // Pairs: one active, one paused, one ended (not counted); one of another site's tutor (not this person).
    let t = w.tenant.0;
    let pair = |status: &str, provider: Uuid| {
        format!(
            "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, provider_id, beneficiary_id, starts_on, status) \
             VALUES ('{t}', '{}', '{}', 'Pair', '{}', '{provider}', '{kid}', '2026-09-01', '{status}');",
            Uuid::new_v4(),
            w.site_a,
            Uuid::new_v4()
        )
    };
    let mut sql = [
        pair("active", tutor),
        pair("paused", tutor),
        pair("ended", tutor),
        pair("active", Uuid::new_v4()),
    ]
    .concat();
    // Sessions: two done, one planned; attendances: present, late, absent, and one not recorded.
    let mut occ = vec![];
    for status in ["done", "done", "planned", "planned"] {
        let id = Uuid::new_v4();
        occ.push(id);
        sql.push_str(&format!(
            "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, status, title, starts_at, ends_at) \
             VALUES ('{t}', '{id}', '{}', '{tutor}', '{kid}', '{status}', 'Session', now(), now() + interval '1 hour');",
            w.site_a
        ));
    }
    for (o, attendance) in occ
        .iter()
        .zip(["'present'", "'late'", "'absent_unexcused'", "NULL"])
    {
        sql.push_str(&format!(
            "INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role, attendance) \
             VALUES ('{t}', '{}', '{o}', '{}', '{kid}', 'beneficiary', {attendance});",
            Uuid::new_v4(),
            w.site_a
        ));
    }
    let occ_b = Uuid::new_v4();
    // At site B, which the site-A coordinator does not manage: an active pair and a done session of the same two
    // people. A narrower reader counts only what they see, so the site-A coordinator's counts below leave them out.
    sql.push_str(&format!(
        "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, provider_id, beneficiary_id, starts_on, status) \
         VALUES ('{t}', '{}', '{}', 'Pair B', '{}', '{tutor}', '{kid}', '2026-09-01', 'active'); \
         INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, status, title, starts_at, ends_at) \
         VALUES ('{t}', '{occ_b}', '{}', '{tutor}', '{kid}', 'done', 'Session B', now(), now() + interval '1 hour'); \
         INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role, attendance) \
         VALUES ('{t}', '{}', '{occ_b}', '{}', '{kid}', 'beneficiary', 'present');",
        Uuid::new_v4(),
        w.site_b,
        Uuid::new_v4(),
        w.site_b,
        Uuid::new_v4(),
        w.site_b
    ));
    w.db.exec(&sql).await;

    let counts = |id: String, tok: String| {
        let w = &w;
        async move {
            // Counts are read-model columns of a list.
            let (st, list) = w
                .call("GET", "/v1/records/individual?limit=100", &tok, None)
                .await;
            assert_eq!(st, StatusCode::OK, "{list}");
            let j = list["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["id"] == json!(id))
                .cloned()
                .unwrap_or(J::Null);
            [
                "pairs_provided",
                "pairs_received",
                "sessions_given",
                "sessions_attended",
                "attendance_present",
                "attendance_recorded",
            ]
            .map(|f| j[f].as_i64().unwrap_or(-1))
        }
    };
    // The site's coordinator sees the site's pairs, sessions and attendance.
    assert_eq!(
        counts(t_ind.clone(), w.coord_a.clone()).await,
        [2, 0, 2, 0, 0, 0],
        "the tutor's counts (site B's pair and session not counted)"
    );
    assert_eq!(
        counts(k_ind.clone(), w.coord_a.clone()).await,
        [0, 3, 0, 2, 2, 3],
        "the learner's counts (site B's pair, session and attendance not counted)"
    );
    let tutor_a = counts(t_ind.clone(), w.coord_a.clone()).await;
    assert_eq!(tutor_a[0], 2, "an ended pair does not count");
    // The manager reads every site: the totals.
    assert_eq!(
        counts(t_ind.clone(), w.manager.clone()).await,
        [3, 0, 3, 0, 0, 0],
        "the manager's totals for the tutor"
    );
    assert_eq!(
        counts(k_ind.clone(), w.manager.clone()).await,
        [0, 4, 0, 3, 3, 4],
        "the manager's totals for the learner"
    );
    // Under the self view (G6): each person lists only their own row, its counts under their own view of the
    // counted records: their own pairs, sessions and attendances (the `*-own-*` policies, site B's included), so the
    // manager's totals; the ended pair and planned sessions still do not count, nor another tutor's pair for the tutor.
    let self_tok = |who: Uuid| w.s.auth.issue(w.tenant, ActorId(who), 3600).unwrap();
    assert_eq!(
        w.names(&self_tok(kid), "").await,
        (vec!["Kim Count".to_string()], 1),
        "the learner lists their own row only"
    );
    assert_eq!(
        counts(k_ind.clone(), self_tok(kid)).await,
        [0, 4, 0, 3, 3, 4],
        "the learner's own counts under the self view"
    );
    assert_eq!(
        counts(t_ind.clone(), self_tok(tutor)).await,
        [3, 0, 3, 0, 0, 0],
        "the tutor's own counts under the self view"
    );
    // Sorted by a count: the learner with the most sessions attended first.
    let (st, j) = w
        .call(
            "GET",
            "/v1/records/individual?sort=-sessions_attended&limit=1",
            &w.coord_a,
            None,
        )
        .await;
    assert_eq!(
        (st, &j["items"][0]["id"]),
        (StatusCode::OK, &json!(k_ind)),
        "{j}"
    );
    // Filtered by a count (G28), typed and plain: the people with at least one active pair as the beneficiary.
    let with_pairs = |tok: String, q: String| {
        let w = &w;
        async move {
            let (st, j) = w
                .call("GET", &format!("/v1/records/individual{q}"), &tok, None)
                .await;
            assert_eq!(st, StatusCode::OK, "count filter answer: {j}");
            j["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| r["id"].as_str().unwrap().to_string())
                .collect::<Vec<_>>()
        }
    };
    let typed = format!(
        "?filter={}",
        urlencode(r#"{"field":"pairs_received","op":"range","from":1}"#)
    );
    assert_eq!(
        with_pairs(w.coord_a.clone(), typed.clone()).await,
        vec![k_ind.clone()],
        "filtered by a count"
    );
    assert_eq!(
        with_pairs(w.coord_a.clone(), "?f.pairs_provided=2".into()).await,
        vec![t_ind.clone()],
        "a plain filter on a count"
    );
    // The same plain filter under two readers: the manager counts three pairs for the tutor, the site-A coordinator
    // two (site B's is not theirs), so `f.pairs_provided=3` finds the tutor for the manager only.
    assert_eq!(
        with_pairs(w.manager.clone(), "?f.pairs_provided=3".into()).await,
        vec![t_ind.clone()],
        "the manager filters on the totals"
    );
    assert_eq!(
        with_pairs(w.coord_a.clone(), "?f.pairs_provided=3".into()).await,
        Vec::<String>::new(),
        "a count filter under the reader's view (site A only)"
    );
    // The filter counts under the reader's view: a remote coordinator, who sees remote pairs only, finds nobody.
    assert_eq!(
        with_pairs(w.remote.clone(), typed).await,
        Vec::<String>::new(),
        "a count filter under the reader's view"
    );
    // G-PCA2-1: minutes given (the summed lengths of the sessions done: one hour each), an attendance rate (present
    // or late over recorded, a whole percent, null with none recorded) and months since entry, each under the
    // reader's view like the counts they read: the site-A coordinator leaves site B's session and attendance out.
    let entered = chrono::Utc::now()
        .date_naive()
        .checked_sub_months(chrono::Months::new(14))
        .unwrap()
        - chrono::Days::new(5);
    w.db.exec(&format!(
        "UPDATE individuals SET entered_on = '{entered}' WHERE tenant_id = '{t}' AND id = '{t_ind}';"
    ))
    .await;
    let measures = |id: String, tok: String| {
        let w = &w;
        async move {
            let (st, list) = w
                .call("GET", "/v1/records/individual?limit=100", &tok, None)
                .await;
            assert_eq!(st, StatusCode::OK, "{list}");
            let row = list["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["id"] == json!(id))
                .cloned()
                .unwrap_or(J::Null);
            ["minutes_given", "attendance_rate", "months_since_entry"].map(|f| row[f].clone())
        }
    };
    assert_eq!(
        measures(t_ind.clone(), w.coord_a.clone()).await,
        [json!(120), J::Null, json!(14)],
        "the tutor's minutes given (site B's session not counted), no attendance recorded, 14 months since entry"
    );
    assert_eq!(
        measures(k_ind.clone(), w.coord_a.clone()).await,
        [json!(0), json!(67), J::Null],
        "the learner's attendance rate as the site-A coordinator reads it (2 of 3), no entry date"
    );
    assert_eq!(
        measures(t_ind.clone(), w.manager.clone()).await[0],
        json!(180),
        "the manager's total minutes for the tutor"
    );
    assert_eq!(
        measures(k_ind.clone(), w.manager.clone()).await[1],
        json!(75),
        "the manager's attendance rate for the learner (3 of 4)"
    );
    // The detail read carries them too (G-PCA-2).
    let (st, d) = w
        .call(
            "GET",
            &format!("/v1/records/individual/{t_ind}"),
            &w.coord_a,
            None,
        )
        .await;
    assert_eq!(
        (st, &d["minutes_given"], &d["months_since_entry"]),
        (StatusCode::OK, &json!(120), &json!(14)),
        "the detail read's measures: {d}"
    );
    // They filter and sort like counts, under the reader's view: 67 for the site-A coordinator, 75 for the manager.
    assert_eq!(
        with_pairs(w.coord_a.clone(), "?f.attendance_rate=67".into()).await,
        vec![k_ind.clone()],
        "a filter on a ratio"
    );
    assert_eq!(
        with_pairs(w.manager.clone(), "?f.attendance_rate=67".into()).await,
        Vec::<String>::new(),
        "a filter on a ratio under the reader's view"
    );
    let range = format!(
        "?filter={}",
        urlencode(r#"{"field":"months_since_entry","op":"range","from":12}"#)
    );
    assert_eq!(
        with_pairs(w.coord_a.clone(), range).await,
        vec![t_ind.clone()],
        "a filter on an age"
    );
    assert_eq!(
        with_pairs(w.coord_a.clone(), "?f.minutes_given=120".into()).await,
        vec![t_ind.clone()],
        "a filter on a sum"
    );
    assert_eq!(
        with_pairs(w.coord_a.clone(), "?sort=-minutes_given&limit=1".into()).await,
        vec![t_ind.clone()],
        "sorted by a sum"
    );
    // With the scheduling module off for the tenant, every count reads 0, the directory still answers.
    // (Every module off: the others need scheduling.)
    w.s.kernel
        .set_tenant_setting(&w.admin, "modules.enabled", json!([]))
        .await
        .unwrap();
    assert_eq!(
        counts(k_ind.clone(), w.coord_a.clone()).await,
        [0, 0, 0, 0, 0, 0],
        "counts with the scheduling module off"
    );
    // ... and the entity's description names no counted entity of an off module (a count into a platform entity,
    // a guardian's children or a tutor's background checks, keeps its name).
    let (st, meta) = w.call("GET", "/v1/meta/individual", &w.coord_a, None).await;
    assert_eq!(st, StatusCode::OK, "{meta}");
    let named: Vec<&J> = meta["read_model"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["kind"] == "count")
        .filter(|c| c["name"] != "children_count" && c["name"] != "checks_waiting")
        .map(|c| &c["entity"])
        .collect();
    assert!(
        !named.is_empty() && named.iter().all(|e| e.is_null()),
        "counts name no entity of an off module: {meta}"
    );
}

/// G-PCW-41: a person's matching status, graded as the matching page grades a provider (ADR 022): the pairs that hold
/// a place (active or paused) against the places they offer (their active ledger's slots; one place with none), what
/// is left capped by the ledger's places left: 0 not matched, 1 partly, 2 fully. It reads under the reader's view like
/// the counts it reads, filters and sorts like a count, and the entity's description labels each level.
#[tokio::test]
async fn a_person_reads_their_matching_status_under_their_view() {
    let Some(w) = world().await else { return };
    let t = w.tenant.0;
    let people = [
        "Arch", "Hid", "Idle", "One", "Over", "Part", "Paus", "Seen", "Two",
    ]
    .map(|n| (n, Uuid::new_v4()));
    let who = |n: &str| people.iter().find(|p| p.0 == n).unwrap().1;
    let mut ids = vec![];
    for (first, actor) in people {
        w.db.bootstrap_member(w.tenant, ActorId(actor), w.site_a, "tutor", &[])
            .await;
        let (st, j) = w
            .call(
                "POST",
                "/v1/records/individual",
                &w.manager,
                Some(json!({ "site_id": w.site_a, "first_name": first, "last_name": "Match", "kind": "tutor" })),
            )
            .await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        let id = j["id"].as_str().unwrap().to_string();
        let (st, j) = w
            .call(
                "PATCH",
                &format!("/v1/records/individual/{id}"),
                &w.coord_a,
                Some(json!({ "actor_id": actor, "version": j["version"] })),
            )
            .await;
        assert_eq!(st, StatusCode::OK, "{j}");
        ids.push(id);
    }
    let pair = |site: Uuid, status: &str, provider: Uuid| {
        format!(
            "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, provider_id, beneficiary_id, starts_on, status) \
             VALUES ('{t}', '{}', '{site}', 'Pair', '{}', '{provider}', '{}', '2026-09-01', '{status}');",
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4()
        )
    };
    let ledger = |site: Uuid, party: Uuid, slots: i32, remaining: i32, status: &str| {
        format!(
            "INSERT INTO capacities (tenant_id, id, site_id, party_id, slots, remaining, status) \
             VALUES ('{t}', '{}', '{site}', '{party}', {slots}, {remaining}, '{status}');",
            Uuid::new_v4()
        )
    };
    let (a, b) = (w.site_a, w.site_b);
    w.db.exec(
        &[
            // Two places, both taken: a paused pair at site A and an active one at site B. The site-A coordinator
            // sees one pair, but the ledger has nothing left: full for both readers, as on the matching page.
            ledger(a, who("Two"), 2, 0, "active"),
            pair(a, "paused", who("Two")),
            pair(b, "active", who("Two")),
            // Two places, one held by a paused pair; an ended pair holds none: partly (rev5 #296). The ledger's own
            // count still says both are left, so only the grade tells the paused pair from the ended one.
            ledger(a, who("Paus"), 2, 2, "active"),
            pair(a, "paused", who("Paus")),
            pair(a, "ended", who("Paus")),
            // One place and two active pairs (an overbooked ledger): nothing is left, never less than nothing, full as
            // the matching page grades it (`holds::grade` clamps at 0).
            ledger(a, who("Over"), 1, 0, "active"),
            pair(a, "active", who("Over")),
            pair(a, "active", who("Over")),
            // Three places, one taken at site A: partly, for both.
            ledger(a, who("Part"), 3, 2, "active"),
            pair(a, "active", who("Part")),
            // A site-A ledger with one of two places left, taken by a site-B pair: the site-A coordinator sees no
            // pair, yet not every place is left: partly, as the matching page grades it (rev5 MUST 1).
            ledger(a, who("Seen"), 2, 1, "active"),
            pair(b, "active", who("Seen")),
            // A site-B ledger and pair: partly for the manager; the site-A coordinator sees neither, so no pair.
            ledger(b, who("Hid"), 2, 1, "active"),
            pair(b, "active", who("Hid")),
            // No ledger: one place, filled by one active pair (an ended pair holds none).
            pair(a, "active", who("One")),
            pair(a, "ended", who("One")),
            // Two places and no pair: not matched.
            ledger(a, who("Idle"), 2, 2, "active"),
            // An archived ledger counts nothing: one place, one pair, full.
            ledger(a, who("Arch"), 5, 5, "archived"),
            pair(a, "active", who("Arch")),
        ]
        .concat(),
    )
    .await;
    let read = |tok: String, q: &'static str| {
        let (w, ids) = (&w, &ids);
        async move {
            let (st, list) = w
                .call(
                    "GET",
                    &format!("/v1/records/individual?limit=100{q}"),
                    &tok,
                    None,
                )
                .await;
            assert_eq!(st, StatusCode::OK, "{list}");
            list["items"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|r| ids.iter().any(|i| r["id"] == json!(i)))
                .map(|r| {
                    let n = |f: &str| r[f].as_i64().unwrap_or(-1);
                    let first = r["first_name"].as_str().unwrap().to_string();
                    (
                        first,
                        n("places_offered"),
                        n("places_left"),
                        n("matching_status"),
                    )
                })
                .collect::<Vec<_>>()
        }
    };
    let row =
        |n: &str, offered: i64, left: i64, status: i64| (n.to_string(), offered, left, status);
    let manager = read(w.manager.clone(), "&sort=first_name").await;
    let paus = manager.iter().find(|r| r.0 == "Paus").cloned().unwrap();
    // The ledger still says both places are left; the grade counts the pairs that hold one.
    assert!(paus.3 > 0, "a paused pair holds a place: {paus:?}");
    assert!(paus.3 < 2, "an ended pair holds no place: {paus:?}");
    let over = manager.iter().find(|r| r.0 == "Over").cloned().unwrap();
    assert_eq!(over.3, 2, "more pairs than places: full, not partly");
    assert_eq!(
        manager,
        vec![
            row("Arch", 0, 0, 2),
            row("Hid", 2, 1, 1),
            row("Idle", 2, 2, 0),
            row("One", 0, 0, 2),
            row("Over", 1, 0, 2),
            row("Part", 3, 2, 1),
            row("Paus", 2, 2, 1),
            row("Seen", 2, 1, 1),
            row("Two", 2, 0, 2)
        ],
        "the manager's statuses"
    );
    // The site-A coordinator, case by case, then as a whole.
    let coord = read(w.coord_a.clone(), "&sort=first_name").await;
    let of = |n: &str| coord.iter().find(|r| r.0 == n).cloned().unwrap();
    assert_eq!(
        (of("Hid").1, of("Hid").2),
        (0, 0),
        "a ledger the reader cannot see offers them no place"
    );
    assert_eq!(
        of("Hid").3,
        0,
        "no ledger the reader sees: one place, no pair, not matched"
    );
    assert_eq!(
        of("Two").3,
        2,
        "the ledger caps what is left: one pair seen, both places taken, full"
    );
    assert_eq!(of("Seen").3, 1, "no pair seen but a place taken: partly");
    assert_eq!(of("Over").3, 2, "the same for the site-A coordinator");
    assert_eq!(
        of("Paus"),
        row("Paus", 2, 2, 1),
        "the same for the site-A coordinator"
    );
    assert_eq!(
        coord,
        vec![
            row("Arch", 0, 0, 2),
            row("Hid", 0, 0, 0),
            row("Idle", 2, 2, 0),
            row("One", 0, 0, 2),
            row("Over", 1, 0, 2),
            row("Part", 3, 2, 1),
            row("Paus", 2, 2, 1),
            row("Seen", 2, 1, 1),
            row("Two", 2, 0, 2)
        ],
        "the site-A coordinator's: site B's ledger and pair are not theirs"
    );
    // Filtered and sorted like a count, under the reader's view.
    let names =
        |rows: Vec<(String, i64, i64, i64)>| rows.into_iter().map(|r| r.0).collect::<Vec<_>>();
    assert_eq!(
        names(read(w.coord_a.clone(), "&f.matching_status=1&sort=first_name").await),
        ["Part", "Paus", "Seen"],
        "partly matched, for the site-A coordinator"
    );
    assert_eq!(
        names(read(w.manager.clone(), "&f.matching_status=1&sort=first_name").await),
        ["Hid", "Part", "Paus", "Seen"],
        "partly matched, for the manager"
    );
    let mut first_two = names(read(w.coord_a.clone(), "&sort=matching_status").await)[..2].to_vec();
    first_two.sort();
    assert_eq!(
        first_two,
        ["Hid", "Idle"],
        "sorted by the status: not matched first"
    );
    // The description names the fill and labels its levels in order.
    let (st, meta) = w.call("GET", "/v1/meta/individual", &w.coord_a, None).await;
    assert_eq!(st, StatusCode::OK, "{meta}");
    let fill = meta["read_model"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "matching_status")
        .cloned()
        .unwrap_or(J::Null);
    assert_eq!(
        (
            &fill["kind"],
            &fill["of"],
            &fill["over"],
            &fill["room"],
            &fill["levels"]
        ),
        (
            &json!("fill"),
            &json!("pairs_provided"),
            &json!("places_offered"),
            &json!("places_left"),
            &json!(["Not matched", "Partly matched", "Fully matched"])
        ),
        "{fill}"
    );
}

/// A fill with no `room` (it is optional): what is left is the places less the pairs, never capped by a ledger count,
/// so a person with places and no pair reads not matched, and one whose ledger says nothing is left but who holds one
/// pair of two places reads partly.
#[tokio::test]
async fn a_fill_without_room_reads_the_places_less_the_pairs() {
    let from = "over: places_offered, room: places_left, over_default: 1";
    let owned: Vec<(String, String)> = manifest::tutoring_sources()
        .files
        .iter()
        .map(|(p, t)| {
            let t = if *p == "packs/tutoring/blueprints/individual.yaml" {
                assert!(t.contains(from), "the pack's fill changed");
                t.replacen(from, "over: places_offered, over_default: 1", 1)
            } else {
                t.to_string()
            };
            (p.to_string(), t)
        })
        .collect();
    let m = manifest::Manifest::from_sources(&manifest::Sources {
        files: owned
            .iter()
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect(),
    })
    .unwrap_or_else(|e| panic!("{e}"));
    let Some(w) = world_on(Box::leak(Box::new(m))).await else {
        return;
    };
    let t = w.tenant.0;
    let mut sql = String::new();
    let mut ids = vec![];
    for (first, slots, remaining, pairs) in [("Idle", 2, 2, 0), ("Half", 2, 0, 1)] {
        let actor = Uuid::new_v4();
        w.db.bootstrap_member(w.tenant, ActorId(actor), w.site_a, "tutor", &[])
            .await;
        let body = json!({ "site_id": w.site_a, "first_name": first, "last_name": "Room", "kind": "tutor" });
        let (st, j) = w
            .call("POST", "/v1/records/individual", &w.manager, Some(body))
            .await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        let path = format!("/v1/records/individual/{}", j["id"].as_str().unwrap());
        let link = json!({ "actor_id": actor, "version": j["version"] });
        let (st, l) = w.call("PATCH", &path, &w.coord_a, Some(link)).await;
        assert_eq!(st, StatusCode::OK, "{l}");
        ids.push(j["id"].clone());
        sql += &format!(
            "INSERT INTO capacities (tenant_id, id, site_id, party_id, slots, remaining, status) \
             VALUES ('{t}', '{}', '{}', '{actor}', {slots}, {remaining}, 'active');",
            Uuid::new_v4(),
            w.site_a
        );
        for _ in 0..pairs {
            sql += &format!(
                "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, provider_id, beneficiary_id, starts_on, status) \
                 VALUES ('{t}', '{}', '{}', 'Pair', '{}', '{actor}', '{}', '2026-09-01', 'active');",
                Uuid::new_v4(),
                w.site_a,
                Uuid::new_v4(),
                Uuid::new_v4()
            );
        }
    }
    w.db.exec(&sql).await;
    let (st, list) = w
        .call(
            "GET",
            "/v1/records/individual?limit=100&sort=first_name",
            &w.manager,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{list}");
    let got: Vec<(String, i64)> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| ids.contains(&r["id"]))
        .map(|r| {
            (
                r["first_name"].as_str().unwrap().to_string(),
                r["matching_status"].as_i64().unwrap_or(-1),
            )
        })
        .collect();
    assert_eq!(
        got,
        [("Half".to_string(), 1), ("Idle".to_string(), 0)],
        "WITHOUT ROOM: capped by nothing"
    );
}

/// The self profile (G6, read only): a person reads their own individual, contacts included (`access.self_view`) but
/// never the staff notes or exit reason, through the user it is linked to (`actor_id`), while they hold the
/// membership its kind goes with and it is neither archived nor suspended; never another person's, nothing of
/// another agency, and every refusal reads like an unknown id. A linked person's kind is locked.
#[tokio::test]
async fn a_person_reads_their_own_profile_only() {
    let Some(w) = world().await else { return };
    let (me, oli) = (Uuid::new_v4(), Uuid::new_v4());
    for who in [me, oli] {
        w.db.bootstrap_member(w.tenant, ActorId(who), w.site_a, "learner", &[])
            .await;
    }
    // The person is also a learner at the other site: they keep the learner role when their site A membership ends.
    w.db.bootstrap_member(w.tenant, ActorId(me), w.site_b, "learner", &[])
        .await;
    let mine = w.person(w.site_a, "Mia", "Self", "learner").await;
    let other = w.person(w.site_a, "Oli", "Else", "learner").await;
    for (id, email) in [(&mine, "mia@example.test"), (&other, "oli@example.test")] {
        let (_, cur) = w.get(&w.coord_a, id).await;
        // Both linked, each to their own user: only "is it you" tells them apart.
        let link = if *id == mine { json!(me) } else { json!(oli) };
        let (st, j) = w
            .call(
                "PATCH",
                &format!("/v1/records/individual/{id}"),
                &w.coord_a,
                Some(json!({ "actor_id": link, "email": email, "version": cur["version"] })),
            )
            .await;
        assert_eq!(st, StatusCode::OK, "{j}");
    }
    // Staff notes and the exit reason on the person's own record: never shown to them.
    let (_, cur) = w.get(&w.coord_a, &mine).await;
    let (st, j) = w
        .call(
            "PATCH",
            &format!("/v1/records/individual/{mine}"),
            &w.coord_a,
            Some(json!({ "notes": "Staff only note", "exit_reason": "Staff only reason", "phone": "+15550142", "version": cur["version"] })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let tok = w.s.auth.issue(w.tenant, ActorId(me), 3600).unwrap();
    let (st, j) = w.get(&tok, &mine).await;
    assert_eq!(
        (st, &j["email"], &j["phone"], &j["first_name"]),
        (
            StatusCode::OK,
            &json!("mia@example.test"),
            &json!("+15550142"),
            &json!("Mia")
        ),
        "the person reads their own profile: {j}"
    );
    assert_eq!(
        (&j["notes"], &j["exit_reason"]),
        (&J::Null, &J::Null),
        "the person reads staff fields: {j}"
    );
    // The list, the export and the history alike.
    let (st, list) = w.call("GET", "/v1/records/individual", &tok, None).await;
    assert_eq!(st, StatusCode::OK, "{list}");
    let row = &list["items"][0];
    assert_eq!(
        (&row["email"], &row["notes"], &row["exit_reason"]),
        (&json!("mia@example.test"), &J::Null, &J::Null),
        "the list holds the person's own row: {row}"
    );
    let (st, _, csv) = w
        .raw(
            "GET",
            "/v1/records/individual/export.csv?fields=first_name,email,notes,exit_reason",
            &tok,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{csv}");
    assert!(csv.contains("mia@example.test"), "{csv}");
    let (st, _, hist) = w
        .raw("GET", &format!("/v1/history/individual/{mine}"), &tok, None)
        .await;
    assert_eq!(st, StatusCode::OK, "{hist}");
    for secret in ["Staff only note", "Staff only reason"] {
        assert!(
            !csv.contains(secret) && !hist.contains(secret),
            "the person reads {secret}: {csv} {hist}"
        );
    }
    // Another person: not found, like an id nobody holds, with the same body; the list holds the caller alone.
    let path = |id: &str| format!("/v1/records/individual/{id}");
    let unknown = w
        .raw("GET", &path(&Uuid::new_v4().to_string()), &tok, None)
        .await;
    let (st, _, body) = w.raw("GET", &path(&other), &tok, None).await;
    assert_eq!(
        (st, &body),
        (StatusCode::NOT_FOUND, &unknown.2),
        "another person's profile reads like an unknown id"
    );
    assert_eq!(unknown.0, StatusCode::NOT_FOUND);
    // The history alike: another person's reads like an id nobody holds.
    let hist = |id: String| format!("/v1/history/individual/{id}");
    let unknown_hist = w
        .raw("GET", &hist(Uuid::new_v4().to_string()), &tok, None)
        .await;
    let other_hist = w.raw("GET", &hist(other.clone()), &tok, None).await;
    assert_eq!(
        (other_hist.0, &other_hist.2),
        (unknown_hist.0, &unknown_hist.2),
        "another person's history reads like an unknown id"
    );
    assert_eq!(unknown_hist.0, StatusCode::NOT_FOUND);
    let (names, total) = w.names(&tok, "").await;
    assert_eq!((names, total), (vec!["Mia Self".to_string()], 1));
    // Read only beyond the self edit (first name, last name and phone: a_person_edits_their_own_name_and_phone_only).
    let (_, cur) = w.get(&tok, &mine).await;
    let (st, j) = w
        .call(
            "PATCH",
            &format!("/v1/records/individual/{mine}"),
            &tok,
            Some(json!({ "email": "mia2@example.test", "version": cur["version"] })),
        )
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{j}");
    // A pupil comes back from the archive only with a guardian who is not archived (G78): Mia has one.
    let gil = Uuid::new_v4();
    w.db.add_guardian(w.tenant, ActorId(gil), w.site_a, &[me])
        .await;
    let gil_ind = w.person(w.site_a, "Gil", "Self", "guardian").await;
    let (st, j) = patch_as(&w, &w.coord_a, &gil_ind, json!({ "actor_id": gil })).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // An archived or suspended person's access is closed (k-access-end): every call answers identity.access_closed.
    for status in ["archived", "suspended", "active"] {
        let (_, cur) = w.get(&w.coord_a, &mine).await;
        let (st, j) = w
            .call(
                "PATCH",
                &path(&mine),
                &w.coord_a,
                Some(json!({ "status": status, "version": cur["version"] })),
            )
            .await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let (st, _, body) = w.raw("GET", &path(&mine), &tok, None).await;
        if status == "active" {
            assert_eq!(st, StatusCode::OK, "{body}");
        } else {
            assert_eq!(
                (st, body.contains("identity.access_closed")),
                (StatusCode::FORBIDDEN, true),
                "status {status}: the person's access is closed: {body}"
            );
        }
    }
    // A linked person's kind is locked: unlink first.
    let (_, cur) = w.get(&w.coord_a, &mine).await;
    let (st, j) = w
        .call(
            "PATCH",
            &path(&mine),
            &w.coord_a,
            Some(json!({ "kind": "tutor", "version": cur["version"] })),
        )
        .await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::CONFLICT,
            &json!("individual.kind_locked_while_linked")
        ),
        "the kind changes while linked: {j}"
    );
    // A person reference never names the system principal or an automation principal (a link to one grants
    // nothing): an individual's link and a membership alike.
    let principal = kernel::automations::principal_actor("reminders").0;
    for actor in [Uuid::nil(), principal] {
        let (_, cur) = w.get(&w.coord_a, &other).await;
        let (st, j) = w
            .call(
                "PATCH",
                &path(&other),
                &w.coord_a,
                Some(json!({ "actor_id": actor, "version": cur["version"] })),
            )
            .await;
        assert_eq!(
            (st, &j["code"]),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                &json!("field.reserved_actor")
            ),
            "an individual links a principal: {j}"
        );
        let (st, j) = w
            .call(
                "POST",
                "/v1/records/membership",
                &w.manager,
                Some(json!({ "actor_id": actor, "org_unit_id": w.site_a, "role": "learner" })),
            )
            .await;
        assert_eq!(
            (st, &j["code"]),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                &json!("field.reserved_actor")
            ),
            "a membership names a principal: {j}"
        );
    }
    // The view lives with the membership: once it ends, the profile is gone.
    w.db.exec(&format!(
        "DELETE FROM memberships WHERE tenant_id = '{}' AND actor_id = '{me}' AND org_unit_id = '{}'",
        w.tenant.0, w.site_a
    ))
    .await;
    let (st, _, body) = w.raw("GET", &path(&mine), &tok, None).await;
    let still = w
        .raw("GET", &path(&Uuid::new_v4().to_string()), &tok, None)
        .await;
    assert_eq!(
        (st, &body),
        (StatusCode::NOT_FOUND, &still.2),
        "the profile outlives the membership"
    );
    // Another agency's manager: not found.
    let (st, _) = w.get(&w.other_manager, &mine).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

/// Every self policy (G6), one per role and the kind it goes with: the person linked to an individual of that kind
/// at a site where they hold that role reads their own contacts. Units match exactly: a tutor membership at the
/// network does not keep the self view of a site once the site's membership ends. And the self fields follow the
/// self policies only (`view_self`): a remote coordinator, who reads every person, reads their own guardian
/// record's contacts only while its parent membership lives and it is not archived.
#[tokio::test]
async fn every_self_policy_matches_its_kind_and_unit() {
    let Some(w) = world().await else { return };
    // The self policies alone: the directory shows a remote coordinator no contact.
    let directory = json!(["coordinator:site", "remote_coordinator:agency"]);
    w.s.kernel
        .set_tenant_setting(&w.admin, "people.read_scopes", directory)
        .await
        .unwrap();
    let net = w.net;
    // Link `id` to `user` (by the site coordinator, or the manager, who see different memberships) with an email.
    let link = |id: String, user: Uuid, email: String| {
        let w = &w;
        async move {
            let mut last = J::Null;
            for tok in [&w.coord_a, &w.manager] {
                let (_, cur) = w.get(tok, &id).await;
                let (st, j) = w
                    .call(
                        "PATCH",
                        &format!("/v1/records/individual/{id}"),
                        tok,
                        Some(
                            json!({ "actor_id": user, "email": email, "version": cur["version"] }),
                        ),
                    )
                    .await;
                if st == StatusCode::OK {
                    return;
                }
                last = j;
            }
            panic!("link {id} to {user}: {last}");
        }
    };
    for (role, kind) in [
        ("tutor", "tutor"),
        ("learner", "learner"),
        ("parent", "guardian"),
        ("referent", "staff"),
        ("coordinator", "staff"),
        ("remote_coordinator", "staff"),
        ("manager", "staff"),
    ] {
        let user = Uuid::new_v4();
        w.db.bootstrap_member(w.tenant, ActorId(user), w.site_a, role, &[w.site_a])
            .await;
        let id = w.person(w.site_a, "Selma", role, kind).await;
        let email = format!("{role}@example.test");
        link(id.clone(), user, email.clone()).await;
        let tok = w.s.auth.issue(w.tenant, ActorId(user), 3600).unwrap();
        let (st, j) = w.get(&tok, &id).await;
        assert_eq!(
            (st, &j["email"], &j["notes"]),
            (StatusCode::OK, &json!(email), &J::Null),
            "{role}/{kind}: the person reads their own contacts"
        );
        if role == "tutor" {
            // A tutor membership at the network as well; the site's ends: the network's does not keep the view.
            w.db.bootstrap_member(w.tenant, ActorId(user), net, "tutor", &[])
                .await;
            w.db.exec(&format!(
                "DELETE FROM memberships WHERE tenant_id = '{}' AND actor_id = '{user}' AND org_unit_id = '{}'",
                w.tenant.0, w.site_a
            ))
            .await;
            let path = |x: &str| format!("/v1/records/individual/{x}");
            let unknown = w
                .raw("GET", &path(&Uuid::new_v4().to_string()), &tok, None)
                .await;
            let (st, _, body) = w.raw("GET", &path(&id), &tok, None).await;
            assert_eq!(
                (st, &body),
                (StatusCode::NOT_FOUND, &unknown.2),
                "a membership at a parent unit keeps the self view"
            );
        }
    }

    // A remote coordinator (who reads every person) linked to a guardian record through a parent membership.
    let rc = Uuid::new_v4();
    w.db.bootstrap_member(w.tenant, ActorId(rc), net, "remote_coordinator", &[net])
        .await;
    w.db.bootstrap_member(w.tenant, ActorId(rc), w.site_a, "parent", &[])
        .await;
    let g = w.person(w.site_a, "Remy", "Guardian", "guardian").await;
    link(g.clone(), rc, "remy@example.test".into()).await;
    let tok = w.s.auth.issue(w.tenant, ActorId(rc), 3600).unwrap();
    assert_eq!(
        self_email(&w, &tok, &g).await,
        json!("remy@example.test"),
        "the guardian reads their own contacts"
    );
    // Archived: still in the directory, but no self view.
    let (_, cur) = w.get(&w.coord_a, &g).await;
    let (st, j) = w
        .call(
            "PATCH",
            &format!("/v1/records/individual/{g}"),
            &w.coord_a,
            Some(json!({ "status": "archived", "version": cur["version"] })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        self_email(&w, &tok, &g).await,
        J::Null,
        "an archived guardian record shows its contacts through another grant"
    );
    let (_, cur) = w.get(&w.coord_a, &g).await;
    let (st, j) = w
        .call(
            "PATCH",
            &format!("/v1/records/individual/{g}"),
            &w.coord_a,
            Some(json!({ "status": "active", "version": cur["version"] })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // The parent membership ends: the directory still shows the record, without the contacts.
    w.db.exec(&format!(
        "DELETE FROM memberships WHERE tenant_id = '{}' AND actor_id = '{rc}' AND role = 'parent'",
        w.tenant.0
    ))
    .await;
    assert_eq!(
        self_email(&w, &tok, &g).await,
        J::Null,
        "an ended membership shows contacts through another grant"
    );
}

/// The email a reader reads on a person they can see.
async fn self_email(w: &W, tok: &str, id: &str) -> J {
    let (st, j) = w.get(tok, id).await;
    assert_eq!(st, StatusCode::OK, "the reader reads the person: {j}");
    j["email"].clone()
}

impl W {
    /// A person added and linked to user `actor` by the manager; returns its id.
    async fn linked(&self, site: Uuid, first: &str, last: &str, kind: &str, actor: Uuid) -> String {
        let id = self.person(site, first, last, kind).await;
        let (_, cur) = self.get(&self.manager, &id).await;
        let (st, j) = self
            .call(
                "PATCH",
                &format!("/v1/records/individual/{id}"),
                &self.manager,
                Some(json!({ "actor_id": actor, "version": cur["version"] })),
            )
            .await;
        assert_eq!(st, StatusCode::OK, "link {first}: {j}");
        id
    }
    /// Ids of a list answer, in order, and its total.
    async fn ids(&self, tok: &str, query: &str) -> (StatusCode, Vec<String>, J) {
        let (st, j) = self
            .call("GET", &format!("/v1/records/individual{query}"), tok, None)
            .await;
        let ids = j["items"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|r| r["id"].as_str().unwrap_or_default().to_string())
                    .collect()
            })
            .unwrap_or_default();
        (st, ids, j)
    }
}

/// G86 "my profile": `self=true` narrows a list (and its count and export) to the caller's own individual, the one
/// linked to their user, inside their view; a coordinator who reads every person of their site lists only their own.
/// A record read with `self=true` answers another person's id like an id nobody holds. An entity without a person
/// attribute refuses it (`list.no_self`), and only `true` or `false` is taken.
#[tokio::test]
async fn self_narrows_a_list_and_a_read_to_the_callers_own_entry() {
    let Some(w) = world().await else { return };
    let cs = Uuid::new_v4();
    w.db.bootstrap_member(w.tenant, ActorId(cs), w.site_a, "coordinator", &[w.site_a])
        .await;
    let tok = w.s.auth.issue(w.tenant, ActorId(cs), 3600).unwrap();
    let own = w.linked(w.site_a, "Cora", "Self", "staff", cs).await;
    let other = w.person(w.site_a, "Tia", "Other", "tutor").await;
    // Without `self` the coordinator reads both; with it, their own entry only.
    let (st, all, j) = w.ids(&tok, "").await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert!(all.contains(&own) && all.contains(&other), "{all:?}");
    let (st, mine, j) = w.ids(&tok, "?self=true").await;
    assert_eq!(
        (st, mine.clone(), j["total"].clone()),
        (StatusCode::OK, vec![own.clone()], json!(1)),
        "a coordinator lists only their own entry with self: {j}"
    );
    let (st, j) = w
        .call("GET", "/v1/records/individual/count?self=true", &tok, None)
        .await;
    assert_eq!(
        (st, &j["total"]),
        (StatusCode::OK, &json!(1)),
        "the count: {j}"
    );
    let (st, _, csv) = w
        .raw(
            "GET",
            "/v1/records/individual/export.csv?fields=first_name&self=true",
            &tok,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{csv}");
    assert!(
        csv.contains("Cora") && !csv.contains("Tia"),
        "the export: {csv}"
    );
    // The manager, who reads everybody, has no entry of their own: an empty list.
    let (st, mine, j) = w.ids(&w.manager, "?self=true").await;
    assert_eq!((st, mine.len()), (StatusCode::OK, 0), "{j}");
    // A read with `self`: their own, yes; another person's like an id nobody holds.
    let (st, j) = w
        .call(
            "GET",
            &format!("/v1/records/individual/{own}?self=true"),
            &tok,
            None,
        )
        .await;
    assert_eq!(
        (st, &j["first_name"]),
        (StatusCode::OK, &json!("Cora")),
        "{j}"
    );
    let unknown = w
        .call(
            "GET",
            &format!("/v1/records/individual/{}?self=true", Uuid::new_v4()),
            &tok,
            None,
        )
        .await;
    assert_eq!(unknown.0, StatusCode::NOT_FOUND);
    let theirs = w
        .call(
            "GET",
            &format!("/v1/records/individual/{other}?self=true"),
            &tok,
            None,
        )
        .await;
    assert_eq!(
        theirs, unknown,
        "another person's entry read with self answers like an unknown id"
    );
    // No person attribute, a bad value.
    let (st, j) = w
        .call("GET", "/v1/records/org_unit?self=true", &tok, None)
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("list.no_self")),
        "an entity without a person attribute refuses self: {j}"
    );
    let (st, j) = w
        .call("GET", "/v1/records/individual?self=yes", &tok, None)
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("field.wrong_type")),
        "self takes only true or false: {j}"
    );
}

/// G86 for both staff roles that read a wide directory: a coordinator (their site) and a manager (the agency), each
/// with an entry of their own and other people's entries linked to other users in reach. Their plain list still
/// returns everyone in their scope; with `self=true` each lists exactly their own entry, never the other's, and
/// another linked person's entry does not count as theirs.
#[tokio::test]
async fn self_lists_only_their_own_entry_for_a_coordinator_and_a_manager() {
    let Some(w) = world().await else { return };
    let (cs, ms, tu) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    w.db.bootstrap_member(w.tenant, ActorId(cs), w.site_a, "coordinator", &[w.site_a])
        .await;
    w.db.bootstrap_member(w.tenant, ActorId(ms), w.site_b, "manager", &[])
        .await;
    w.db.bootstrap_member(w.tenant, ActorId(tu), w.site_a, "tutor", &[])
        .await;
    let coord = w.s.auth.issue(w.tenant, ActorId(cs), 3600).unwrap();
    let manager = w.s.auth.issue(w.tenant, ActorId(ms), 3600).unwrap();
    let coord_own = w.linked(w.site_a, "Cleo", "Coord", "staff", cs).await;
    let manager_own = w.linked(w.site_b, "Mara", "Manager", "staff", ms).await;
    let tutor_own = w.linked(w.site_a, "Theo", "Tutor", "tutor", tu).await;
    let plain_a = w.person(w.site_a, "Ana", "Plain", "tutor").await;
    let plain_b = w.person(w.site_b, "Ben", "Plain", "tutor").await;

    // Plain lists: everyone in scope.
    let (st, all, j) = w.ids(&coord, "?limit=100").await;
    assert_eq!(st, StatusCode::OK, "{j}");
    for id in [&coord_own, &tutor_own, &plain_a] {
        assert!(all.contains(id), "the coordinator lists site A: {all:?}");
    }
    for id in [&manager_own, &plain_b] {
        assert!(
            !all.contains(id),
            "the coordinator does not list site B: {all:?}"
        );
    }
    let (st, all, j) = w.ids(&manager, "?limit=100").await;
    assert_eq!(st, StatusCode::OK, "{j}");
    for id in [&coord_own, &manager_own, &tutor_own, &plain_a, &plain_b] {
        assert!(all.contains(id), "the manager lists the agency: {all:?}");
    }

    // `self=true`: exactly one's own entry, with a total to match.
    for (who, tok, own) in [
        ("coordinator", &coord, &coord_own),
        ("manager", &manager, &manager_own),
    ] {
        let (st, mine, j) = w.ids(tok, "?self=true").await;
        assert_eq!(
            (st, mine, j["total"].clone()),
            (StatusCode::OK, vec![own.clone()], json!(1)),
            "a {who} lists only their own entry with self: {j}"
        );
    }
}

/// G6 self edit (D49): a person changes their own first name, last name, phone and time zone, and nothing else: another field,
/// alone or with theirs, needs `edit` (403, as any visible record the caller may not change); another person's
/// record answers like an id nobody holds; the name rules still hold; a
/// suspended person's own record is out of their reach. Staff edit as before.
#[tokio::test]
async fn a_person_edits_their_own_name_and_phone_only() {
    let Some(w) = world().await else { return };
    let (me, oli) = (Uuid::new_v4(), Uuid::new_v4());
    for who in [me, oli] {
        w.db.bootstrap_member(w.tenant, ActorId(who), w.site_a, "tutor", &[])
            .await;
    }
    let mine = w.linked(w.site_a, "Mia", "Self", "tutor", me).await;
    let other = w.linked(w.site_a, "Oli", "Else", "tutor", oli).await;
    let tok = w.s.auth.issue(w.tenant, ActorId(me), 3600).unwrap();
    let patch = |id: &str, body: J| {
        let (tok, id) = (tok.clone(), id.to_string());
        let w = &w;
        async move {
            let (_, cur) = w.get(&w.manager, &id).await;
            let mut b = body;
            b["version"] = cur["version"].clone();
            w.call(
                "PATCH",
                &format!("/v1/records/individual/{id}"),
                &tok,
                Some(b),
            )
            .await
        }
    };
    // Their own name: through the self-edit grant (they may not `edit` the record).
    let (st, j) = patch(&mine, json!({ "first_name": "Mira", "last_name": "Selfe" })).await;
    // Its rules read the birth date, a field only they (through their self view) and staff read.
    assert_ne!(
        j["code"], "field.hidden",
        "a self edit reads the self-view fields its rules read: {j}"
    );
    assert_eq!(
        st,
        StatusCode::OK,
        "a person edits their own name, through the self-edit grant: {j}"
    );
    // Their phone: an internal field only they (through their self view) and staff read.
    let (st, j) = patch(&mine, json!({ "phone": "+15550199" })).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "a person edits their own phone, a field only they and staff read: {j}"
    );
    assert_eq!(
        (&j["first_name"], &j["last_name"], &j["phone"]),
        (&json!("Mira"), &json!("Selfe"), &json!("+15550199")),
        "the answer shows their own name and phone: {j}"
    );
    let (_, staff) = w.get(&w.manager, &mine).await;
    assert_eq!(staff["phone"], "+15550199", "stored: {staff}");
    // Their own time zone (k-reader-time-zone): a zone the kernel knows, else refused at the field.
    let (st, j) = patch(&mine, json!({ "time_zone": "America/New_York" })).await;
    assert_eq!(
        (st, &j["time_zone"]),
        (StatusCode::OK, &json!("America/New_York")),
        "a person sets their own time zone: {j}"
    );
    for bad in ["Mars/Olympus_Mons", "not a zone"] {
        let (st, j) = patch(&mine, json!({ "time_zone": bad })).await;
        assert_eq!(
            (st, j["code"].as_str(), j["params"]["field"].as_str()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Some("field.bad_format"),
                Some("time_zone")
            ),
            "a time zone the kernel does not know ({bad}) is refused at the field: {j}"
        );
    }
    // The flag the screens read.
    let (_, _, list) = w.ids(&tok, "?self=true").await;
    assert_eq!(
        (
            &list["items"][0]["_can"]["self_update"],
            &list["items"][0]["_can"]["edit"]
        ),
        (&json!(true), &json!(false)),
        "{list}"
    );
    // Any other field, alone or with theirs: not theirs to change.
    // A field they read (email) or not (the staff notes: refused first as a hidden field, as for any reader without
    // `view_internal`), alone or with theirs.
    for (body, code) in [
        (json!({ "email": "mira@example.test" }), "access.forbidden"),
        (
            json!({ "first_name": "Mira", "email": "mira@example.test" }),
            "access.forbidden",
        ),
        (
            json!({ "first_name": "Mira", "notes": "mine now" }),
            "field.hidden",
        ),
        (json!({ "department": "75" }), "access.forbidden"),
        (json!({ "status": "active" }), "access.forbidden"),
    ] {
        let (st, j) = patch(&mine, body.clone()).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (StatusCode::FORBIDDEN, Some(code)),
            "a self edit beyond first name, last name and phone ({body}) is refused: {j}"
        );
    }
    let (_, stored) = w.get(&w.manager, &mine).await;
    assert_eq!(
        (&stored["email"], &stored["department"], &stored["notes"]),
        (&J::Null, &J::Null, &J::Null),
        "nothing beyond the self fields was written: {stored}"
    );
    // Another person's record: like an id nobody holds.
    let unknown = w
        .call(
            "PATCH",
            &format!("/v1/records/individual/{}", Uuid::new_v4()),
            &tok,
            Some(json!({ "first_name": "Probe", "version": 1 })),
        )
        .await;
    assert_eq!(unknown.0, StatusCode::NOT_FOUND);
    let (st, j) = patch(&other, json!({ "first_name": "Probe" })).await;
    assert_eq!(
        (st, &j),
        (unknown.0, &unknown.1),
        "another person's record answers a self edit like an unknown id"
    );
    let (_, o) = w.get(&w.manager, &other).await;
    assert_eq!(o["first_name"], "Oli", "{o}");
    // The rules of a plain update hold for a self edit.
    let (st, j) = patch(&mine, json!({ "first_name": "M" })).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("individual.name_too_short")
        ),
        "{j}"
    );
    // Acting for someone: a_guardian_acting_for_their_child_never_self_edits.
    // Suspended: their access is closed (k-access-end), their own record included.
    let (_, cur) = w.get(&w.manager, &mine).await;
    let (st, j) = w
        .call(
            "PATCH",
            &format!("/v1/records/individual/{mine}"),
            &w.manager,
            Some(json!({ "status": "suspended", "version": cur["version"] })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = patch(&mine, json!({ "first_name": "Late" })).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("identity.access_closed")),
        "a suspended person's self edit is refused: their access is closed"
    );
    // Staff edit as before, beyond the self fields.
    let (st, j) = patch_as(&w, &w.coord_a, &mine, json!({ "notes": "staff note" })).await;
    assert_eq!(st, StatusCode::OK, "staff edit as before: {j}");
}

/// k-onboarding-own-answers: a person answers what their situation asks (`self_update.until`) themself, as staff
/// would, until their file is validated; then those answers are staff's again, while their name and phone stay theirs.
/// The agency says which answers are open (`person.own_answers`): a closed one needs `edit`, and the flag the screens
/// read follows both. Another person's answers stay out of reach.
#[tokio::test]
async fn a_person_answers_for_their_situation_until_their_file_is_validated() {
    let Some(w) = world().await else { return };
    let (me, oli) = (Uuid::new_v4(), Uuid::new_v4());
    for who in [me, oli] {
        w.db.bootstrap_member(w.tenant, ActorId(who), w.site_a, "tutor", &[])
            .await;
    }
    let mine = w.linked(w.site_a, "Mia", "Self", "tutor", me).await;
    let other = w.linked(w.site_a, "Oli", "Else", "tutor", oli).await;
    let tok = w.s.auth.issue(w.tenant, ActorId(me), 3600).unwrap();
    let flags = |list: &J| {
        let can = &list["items"][0]["_can"];
        (can["self_update"].clone(), can["self_answers"].clone())
    };
    let answers = json!({ "city": "Lyon", "address_line": "1 rue Haute", "employer_other": "A firm", "birth_date": "1990-05-04" });
    let (st, j) = patch_as(&w, &tok, &mine, answers.clone()).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "a person answers for their own situation: {j}"
    );
    let (_, stored) = w.get(&w.manager, &mine).await;
    for (f, v) in answers.as_object().unwrap() {
        assert_eq!(&stored[f], v, "stored: {f} {stored}");
    }
    let (_, _, list) = w.ids(&tok, "?self=true").await;
    assert_eq!(
        flags(&list),
        (json!(true), json!(true)),
        "both flags on before validation: {list}"
    );
    // Another person's answers: like an id nobody holds.
    let (st, j) = patch_as(&w, &tok, &other, json!({ "city": "Probe" })).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "another person's answers: {j}");
    // The agency opens the city alone: the employer needs `edit`, the city is still theirs.
    w.s.kernel
        .set_tenant_setting(&w.admin, "person.own_answers", json!(["city"]))
        .await
        .unwrap();
    for body in [
        json!({ "employer_other": "Another firm" }),
        json!({ "city": "Nice", "employer_other": "Another firm" }),
    ] {
        let (st, j) = patch_as(&w, &tok, &mine, body.clone()).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (StatusCode::FORBIDDEN, Some("access.forbidden")),
            "an answer the agency keeps with staff ({body}): {j}"
        );
    }
    let (st, j) = patch_as(&w, &tok, &mine, json!({ "city": "Nice" })).await;
    assert_eq!(st, StatusCode::OK, "an answer the agency opens: {j}");
    w.s.kernel
        .set_tenant_setting(&w.admin, "person.own_answers", json!([]))
        .await
        .unwrap();
    let (st, j) = patch_as(&w, &tok, &mine, json!({ "city": "Pau" })).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "no answer open: {j}");
    let (_, _, list) = w.ids(&tok, "?self=true").await;
    assert_eq!(
        flags(&list),
        (json!(true), json!(false)),
        "no answer open, the flag is off: {list}"
    );
    // An answer the form rules clear when the person changes an open one (ADR 033) is cleared for them as for staff,
    // open or not: the agency opens their situation alone, and a studying situation's establishment goes with it.
    let mut item = std::collections::BTreeMap::new();
    for code in ["student", "retired"] {
        let body = json!({ "kind": "situation", "code": code, "label": format!("Item {code}") });
        let (st, j) = w
            .call("POST", "/v1/records/ref_item", &w.manager, Some(body))
            .await;
        assert_eq!(st, StatusCode::CREATED, "{code}: {j}");
        item.insert(code, j["id"].clone());
    }
    w.s.kernel
        .set_tenant_setting(&w.admin, "person.situations_studying", json!(["student"]))
        .await
        .unwrap();
    let studying = json!({ "situation_id": item["student"], "establishment_other": "A school" });
    let (st, j) = patch_as(&w, &w.coord_a, &mine, studying).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    w.s.kernel
        .set_tenant_setting(&w.admin, "person.own_answers", json!(["situation_id"]))
        .await
        .unwrap();
    let (st, j) = patch_as(&w, &tok, &mine, json!({ "situation_id": item["retired"] })).await;
    assert_eq!(
        (st, &j["establishment_other"]),
        (StatusCode::OK, &J::Null),
        "a form rule clears a closed answer for the person, as for staff: {j}"
    );
    w.s.kernel
        .set_tenant_setting(
            &w.admin,
            "person.own_answers",
            json!(["city", "employer_other"]),
        )
        .await
        .unwrap();
    // The team validates the file: the answers are staff's again, the name and phone stay the person's. Whether their
    // background check holds is another rule's (`a_dossier_is_validated_after_the_check`).
    w.s.kernel
        .set_tenant_setting(&w.admin, "background_check.dossier", json!(false))
        .await
        .unwrap();
    step_on(
        &w,
        &w.admin,
        &mine,
        &[("record_validated_on", "2026-10-02")],
    )
    .await
    .expect("staff validate the file");
    for body in [
        json!({ "city": "Pau" }),
        json!({ "employer_other": "Late firm" }),
        json!({ "first_name": "Mira", "city": "Pau" }),
    ] {
        let (st, j) = patch_as(&w, &tok, &mine, body.clone()).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (StatusCode::FORBIDDEN, Some("access.forbidden")),
            "after validation, an answer ({body}) is staff's: {j}"
        );
    }
    let (st, j) = patch_as(
        &w,
        &tok,
        &mine,
        json!({ "first_name": "Mira", "phone": "+15550199" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "their name and phone stay theirs: {j}");
    let (_, _, list) = w.ids(&tok, "?self=true").await;
    assert_eq!(
        flags(&list),
        (json!(true), json!(false)),
        "after validation: {list}"
    );
    let (_, stored) = w.get(&w.manager, &mine).await;
    assert_eq!(
        (&stored["city"], &stored["employer_other"]),
        (&json!("Nice"), &json!("A firm")),
        "{stored}"
    );
    // Staff still change them.
    let (st, j) = patch_as(&w, &w.coord_a, &mine, json!({ "city": "Pau" })).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "staff change a validated person's answers: {j}"
    );
}

/// G6 self edit, acting for someone (review of lane KD6): a self edit is the caller's own, acting as themself. A
/// guardian acting for their child (`X-Acting-For`, a real guardianship, so the acting-for check lets it through) is
/// judged by their own policies (ADR 004), which grant them `self_update` on their own record: still, while acting for
/// the child, they may not self-edit it (403, as any visible record the caller may not change), though they do
/// without the header; the child's record stays out of their sight (404, like an id nobody holds). Nothing written.
#[tokio::test]
async fn a_guardian_acting_for_their_child_never_self_edits() {
    let Some(w) = world().await else { return };
    let (kid, parent) = (Uuid::new_v4(), Uuid::new_v4());
    w.db.bootstrap_member(w.tenant, ActorId(kid), w.site_a, "learner", &[])
        .await;
    w.db.add_guardian(w.tenant, ActorId(parent), w.site_a, &[kid])
        .await;
    let mut ids = vec![];
    for (first, kind, who) in [("Lea", "learner", kid), ("Gus", "guardian", parent)] {
        let id = w.person(w.site_a, first, "Home", kind).await;
        let (st, j) = patch_as(&w, &w.coord_a, &id, json!({ "actor_id": who })).await;
        assert_eq!(
            st,
            StatusCode::OK,
            "the site's coordinator links {first}: {j}"
        );
        ids.push(id);
    }
    let (child_rec, own_rec) = (&ids[0], &ids[1]);
    let tok = w.s.auth.issue(w.tenant, ActorId(parent), 3600).unwrap();
    let patch_for = |id: &str, first: &str| {
        let (tok, id, first) = (tok.clone(), id.to_string(), first.to_string());
        let w = &w;
        async move {
            let (_, cur) = w.get(&w.manager, &id).await;
            let body = json!({ "first_name": first, "version": cur["version"] });
            let path = format!("/v1/records/individual/{id}");
            let (st, _, text) = w.raw_for("PATCH", &path, &tok, kid, Some(body)).await;
            (st, serde_json::from_str::<J>(&text).unwrap_or(J::Null))
        }
    };
    // Acting for the child: the acting-for check passes (they read their own record so).
    let (st, _, text) = w
        .raw_for(
            "GET",
            &format!("/v1/records/individual/{own_rec}"),
            &tok,
            kid,
            None,
        )
        .await;
    assert_eq!(
        st,
        StatusCode::OK,
        "the guardian acts for their child: {text}"
    );
    // Their own first name, acting for the child: refused, the grant notwithstanding.
    let (st, j) = patch_for(own_rec, "Probe").await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("access.forbidden")),
        "a guardian acting for their child never self-edits, not even their own record: {j}"
    );
    // The child's first name, acting for the child: out of the guardian's sight, like an unknown id.
    let (st, j) = patch_for(child_rec, "Probe").await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::NOT_FOUND, Some("record.not_found")),
        "a guardian acting for their child does not reach the child's record: {j}"
    );
    for (id, first) in [(child_rec, "Lea"), (own_rec, "Gus")] {
        let (_, stored) = w.get(&w.manager, id).await;
        assert_eq!(stored["first_name"], first, "nothing written: {stored}");
    }
    // As themself, the same edit of their own record goes through: the refusal above is the acting-for one.
    let (st, j) = patch_as(&w, &tok, own_rec, json!({ "first_name": "Gust" })).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "the guardian self-edits their own name as themself: {j}"
    );
}

/// G41 (walkthrough): a guardian reads the site of each child, and their own, by name (`site_label` is in the summary):
/// they see the units where they hold a parent membership, view only, and no other unit, which answers like an id
/// nobody holds. A child at another site of the agency shows the site as null, not the unit's name.
#[tokio::test]
async fn a_guardian_reads_their_family_s_site_by_name() {
    let Some(w) = world().await else { return };
    let (kid, far_kid, parent) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    w.db.bootstrap_member(w.tenant, ActorId(kid), w.site_a, "learner", &[])
        .await;
    w.db.bootstrap_member(w.tenant, ActorId(far_kid), w.site_b, "learner", &[])
        .await;
    w.db.add_guardian(w.tenant, ActorId(parent), w.site_a, &[kid, far_kid])
        .await;
    let coord_b = Uuid::new_v4();
    w.db.bootstrap_member(
        w.tenant,
        ActorId(coord_b),
        w.site_b,
        "coordinator",
        &[w.site_b],
    )
    .await;
    let coord_b = w.s.auth.issue(w.tenant, ActorId(coord_b), 3600).unwrap();
    let mut ids = vec![];
    for (first, site, kind, who, by) in [
        ("Lea", w.site_a, "learner", kid, &w.coord_a),
        ("Sam", w.site_b, "learner", far_kid, &coord_b),
        ("Gus", w.site_a, "guardian", parent, &w.coord_a),
    ] {
        let id = w.person(site, first, "Home", kind).await;
        let (st, j) = patch_as(&w, by, &id, json!({ "actor_id": who })).await;
        assert_eq!(
            st,
            StatusCode::OK,
            "the site's coordinator links {first}: {j}"
        );
        ids.push(id);
    }
    let tok = w.s.auth.issue(w.tenant, ActorId(parent), 3600).unwrap();
    let site = |id: &str| {
        let (w, tok, id) = (&w, tok.clone(), id.to_string());
        async move {
            let (st, j) = w.get(&tok, &id).await;
            assert_eq!(st, StatusCode::OK, "{j}");
            j["site_label"].clone()
        }
    };
    assert_eq!(
        (site(&ids[0]).await, site(&ids[2]).await),
        (json!("North site"), json!("North site")),
        "the child's site and their own read by name"
    );
    assert_eq!(
        site(&ids[1]).await,
        J::Null,
        "a child at a site where the guardian holds no membership: the site reads null"
    );
    let (st, j) = w
        .call("GET", "/v1/records/org_unit?limit=50", &tok, None)
        .await;
    let names: Vec<_> = j["items"]
        .as_array()
        .map(|a| a.iter().map(|r| r["name"].clone()).collect())
        .unwrap_or_default();
    assert_eq!(
        (st, names),
        (StatusCode::OK, vec![json!("North site")]),
        "a guardian sees their own site only: {j}"
    );
    let unit = |id: Uuid| {
        let (w, tok) = (&w, tok.clone());
        async move {
            let (st, j) = w
                .call("GET", &format!("/v1/records/org_unit/{id}"), &tok, None)
                .await;
            (st, j["code"].clone())
        }
    };
    assert_eq!(
        unit(w.site_b).await,
        unit(Uuid::new_v4()).await,
        "another unit answers like an id nobody holds"
    );
    let (st, j) = w
        .call(
            "PATCH",
            &format!("/v1/records/org_unit/{}", w.site_a),
            &tok,
            Some(json!({ "name": "Renamed", "version": 1 })),
        )
        .await;
    assert!(
        st == StatusCode::FORBIDDEN || st == StatusCode::NOT_FOUND,
        "a guardian renames no unit: {st} {j}"
    );
}

/// k-own-school-name (owner, 30 Dec 2026): a tutor and a pupil read the name of the school where they hold that role, on
/// their own entry and as a unit, and nothing else of it; another school answers like an id nobody holds.
#[tokio::test]
async fn a_tutor_and_a_pupil_read_the_name_of_their_own_school_only() {
    let Some(w) = world().await else { return };
    for (role, first) in [("tutor", "Tia"), ("learner", "Lou")] {
        let who = Uuid::new_v4();
        w.db.bootstrap_member(w.tenant, ActorId(who), w.site_a, role, &[])
            .await;
        let id = w.person(w.site_a, first, "Home", role).await;
        let (st, j) = patch_as(&w, &w.coord_a, &id, json!({ "actor_id": who })).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let tok = w.s.auth.issue(w.tenant, ActorId(who), 3600).unwrap();
        let (st, j) = w.get(&tok, &id).await;
        assert_eq!(
            (st, &j["site_label"]),
            (StatusCode::OK, &json!("North site")),
            "A {role} DOES NOT READ THE NAME OF THEIR SCHOOL: {j}"
        );
        let units = |q: String| {
            let (w, tok) = (&w, tok.clone());
            async move {
                let path = format!("/v1/records/org_unit{q}");
                w.call("GET", &path, &tok, None).await
            }
        };
        let (st, j) = units("?limit=50".into()).await;
        let names: Vec<_> = (j["items"].as_array().into_iter().flatten())
            .map(|r| r["name"].clone())
            .collect();
        assert_eq!(
            (st, names),
            (StatusCode::OK, vec![json!("North site")]),
            "A {role} READS ANOTHER SCHOOL: {j}"
        );
        let (st, j) = units(format!("/{}", w.site_a)).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        // Every other field, one by one: a new one is out of their sight until it is decided.
        let shown = (j.as_object().unwrap().iter())
            .filter(|(k, v)| !v.is_null() && !["id", "_can"].contains(&k.as_str()))
            .map(|(k, _)| k.as_str());
        assert_eq!(
            shown.collect::<Vec<_>>(),
            ["name"],
            "A {role} READS MORE THAN THE NAME: {j}"
        );
        let (far, none) = (
            units(format!("/{}", w.site_b)).await,
            units(format!("/{}", Uuid::new_v4())).await,
        );
        assert_eq!(
            (far.0, &far.1["code"]),
            (none.0, &none.1["code"]),
            "ANOTHER SCHOOL ANSWERS A {role} UNLIKE AN ID NOBODY HOLDS"
        );
        // What is hidden cannot be asked for either.
        let (st, j) = units("?f.kind=site".into()).await;
        assert_eq!(
            (st, &j["code"]),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                &json!("list.summary_only")
            ),
            "A {role} FILTERS ON WHAT IS HIDDEN: {j}"
        );
        let body = json!({ "name": "Renamed", "version": 1 });
        let path = format!("/v1/records/org_unit/{}", w.site_a);
        let (st, j) = w.call("PATCH", &path, &tok, Some(body)).await;
        assert!(
            st == StatusCode::FORBIDDEN || st == StatusCode::NOT_FOUND,
            "A {role} RENAMES THEIR SCHOOL: {st} {j}"
        );
        let path = format!("/v1/records/site_profile?f.org_unit_id={}", w.site_a);
        let (st, j) = w.call("GET", &path, &tok, None).await;
        let some = j["items"].as_array().is_some_and(|a| !a.is_empty());
        assert!(!some, "A {role} READS THE SHEET OF THEIR SCHOOL: {st} {j}");
    }
}

/// A coordinator who also tutors, at another school or at their own, filters, sorts and counts the schools they read in
/// full as before; the school they know by name only answers none of it (`access.summary_beside`).
#[tokio::test]
async fn a_coordinator_who_tutors_still_filters_their_schools() {
    let Some(w) = world().await else { return };
    for at in [w.site_a, w.site_b] {
        let who = Uuid::new_v4();
        for (site, role) in [(w.site_b, "coordinator"), (at, "tutor")] {
            w.db.bootstrap_member(w.tenant, ActorId(who), site, role, &[site])
                .await;
        }
        let tok = w.s.auth.issue(w.tenant, ActorId(who), 3600).unwrap();
        let ask = |q: &str| {
            let (w, tok, path) = (&w, tok.clone(), format!("/v1/records/org_unit{q}"));
            async move { w.call("GET", &path, &tok, None).await }
        };
        let names = |j: &J| -> Vec<String> {
            let rows = j["items"].as_array().into_iter().flatten();
            rows.map(|r| r["name"].as_str().unwrap().into()).collect()
        };
        // On the name, every school they know answers.
        let (st, j) = ask("?sort=name").await;
        let all: &[&str] = match at == w.site_a {
            true => &["North site", "South site"],
            false => &["South site"],
        };
        assert_eq!(
            (st, names(&j)),
            (StatusCode::OK, all.iter().map(|s| s.to_string()).collect()),
            "{j}"
        );
        for q in [
            "?f.kind=site",
            "?sort=site_city",
            "?sort=-sessions_done",
            "?f.kind=site&sort=name",
        ] {
            let (st, j) = ask(q).await;
            assert_eq!(
                st,
                StatusCode::OK,
                "A COORDINATOR WHO TUTORS LOSES A FILTER ({q}): {j}"
            );
            assert_eq!(
                (names(&j), &j["total"]),
                (vec!["South site".to_string()], &json!(1)),
                "A SCHOOL KNOWN BY NAME ANSWERS WHAT IS HIDDEN ({q}): {j}"
            );
        }
        let (st, j) = ask("?f.site_department=75").await;
        assert_eq!((st, names(&j)), (StatusCode::OK, vec![]), "{j}");
        let (st, j) = ask("/count?by=kind").await;
        assert_eq!(
            (st, &j["total"]),
            (StatusCode::OK, &json!(1)),
            "COUNTED: {j}"
        );
        let (st, j) = ask("/values?field=kind").await;
        assert_eq!(st, StatusCode::OK, "{j}");
        assert_eq!(j["values"][0]["count"], json!(1), "COUNTED BY VALUE: {j}");
    }
}

/// A list that searches a looked-up name (k-search-sources) refuses the search of a guardian, who reads their child as a
/// summary without it: an answer would tell what the name is. Staff search it beside the child's own name.
#[tokio::test]
async fn a_guardian_searches_no_looked_up_name_outside_the_summary() {
    let mut src = manifest::tutoring_sources();
    let f = src.files.iter_mut();
    let f = f
        .filter(|(p, _)| p.ends_with("/individual.yaml"))
        .find(|(_, x)| x.contains("search: [first_name, last_name]"));
    let f = f.expect("the people list searches their names");
    let wide = "search: [first_name, last_name, programme_label]";
    f.1 = Box::leak(
        f.1.replacen("search: [first_name, last_name]", wide, 1)
            .into_boxed_str(),
    );
    let man = Box::leak(Box::new(manifest::Manifest::from_sources(&src).unwrap()));
    let Some(w) = world_on(man).await else { return };
    let (kid, parent) = (Uuid::new_v4(), Uuid::new_v4());
    w.db.bootstrap_member(w.tenant, ActorId(kid), w.site_a, "learner", &[])
        .await;
    w.db.add_guardian(w.tenant, ActorId(parent), w.site_a, &[kid])
        .await;
    let id = w.person(w.site_a, "Lea", "Home", "learner").await;
    let (st, j) = patch_as(&w, &w.coord_a, &id, json!({ "actor_id": kid })).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, ids, j) = w.ids(&w.manager, "?q=home%20lea").await;
    assert_eq!((st, ids), (StatusCode::OK, vec![id]), "staff: {j}");
    let tok = w.s.auth.issue(w.tenant, ActorId(parent), 3600).unwrap();
    let (st, _, j) = w.ids(&tok, "?q=lea").await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("list.summary_only")),
        "SEARCH OUTSIDE THE SUMMARY: {j}"
    );
}

/// G41: a guardian reads each child they have legal authority for as a summary (`access.summary` on individual: name,
/// kind, site, school level, status), listed and read by id; every other field, count and age of the child reads null
/// for them, while their own record reads in full. Another family's child answers like an id nobody holds, and a list
/// filter or sort on a field outside the summary is refused before any read (`list.summary_only`).
#[tokio::test]
async fn a_guardian_reads_each_child_as_a_summary() {
    let Some(w) = world().await else { return };
    let (kid, other_kid, parent) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    for k in [kid, other_kid] {
        w.db.bootstrap_member(w.tenant, ActorId(k), w.site_a, "learner", &[])
            .await;
    }
    w.db.add_guardian(w.tenant, ActorId(parent), w.site_a, &[kid])
        .await;
    let mut ids = vec![];
    for (first, kind, who) in [
        ("Lea", "learner", kid),
        ("Max", "learner", other_kid),
        ("Gus", "guardian", parent),
    ] {
        let id = w.person(w.site_a, first, "Home", kind).await;
        let (st, j) = patch_as(&w, &w.coord_a, &id, json!({ "actor_id": who })).await;
        assert_eq!(
            st,
            StatusCode::OK,
            "the site's coordinator links {first}: {j}"
        );
        ids.push(id);
    }
    let (child, other, own) = (ids[0].clone(), ids[1].clone(), ids[2].clone());
    for (id, on) in [(&child, "2026-01-06"), (&own, "2026-01-05")] {
        let (st, j) = patch_as(&w, &w.manager, id, json!({ "entered_on": on })).await;
        assert_eq!(st, StatusCode::OK, "{j}");
    }
    let tok = w.s.auth.issue(w.tenant, ActorId(parent), 3600).unwrap();

    let (st, j) = w.get(&tok, &child).await;
    assert_eq!(st, StatusCode::OK, "a guardian reads their child: {j}");
    assert_eq!(
        (
            j["first_name"].as_str(),
            j["status"].is_null(),
            j["kind"].as_str()
        ),
        (Some("Lea"), false, Some("learner")),
        "the summary fields read as stored: {j}"
    );
    assert_eq!(
        j["entered_on"],
        J::Null,
        "a child's stored field outside the summary reads null for the guardian: {j}"
    );
    assert_eq!(
        (&j["months_since_entry"], &j["sessions_attended"]),
        (&J::Null, &J::Null),
        "a child's count or age outside the summary reads null for the guardian: {j}"
    );
    let (st, j) = w.get(&tok, &own).await;
    assert_eq!(
        (st, j["entered_on"].as_str()),
        (StatusCode::OK, Some("2026-01-05")),
        "the guardian's own record still reads in full: {j}"
    );
    let (_, j) = w.get(&w.coord_a, &child).await;
    assert_eq!(
        j["entered_on"].as_str(),
        Some("2026-01-06"),
        "staff read the child in full: {j}"
    );

    // Another family's child and an id nobody holds: one answer.
    let (st_other, j_other) = w.get(&tok, &other).await;
    let (st_none, j_none) = w.get(&tok, &Uuid::new_v4().to_string()).await;
    assert_eq!(
        (st_other, j_other["code"].as_str()),
        (st_none, j_none["code"].as_str()),
        "another family's child is out of sight: {j_other} / {j_none}"
    );
    assert_eq!(st_other, StatusCode::NOT_FOUND);
    // A child's history tells their other fields: the guardian reads none, like another family's child's.
    let history = |id: &str| {
        let (w, tok, path) = (&w, tok.clone(), format!("/v1/history/individual/{id}"));
        async move { w.call("GET", &path, &tok, None).await }
    };
    let ((st_h, j_h), (st_ho, j_ho)) = (history(&child).await, history(&other).await);
    assert_eq!(
        (st_h, j_h["code"].as_str()),
        (st_ho, j_ho["code"].as_str()),
        "a child read as a summary has no history for the guardian: {j_h}"
    );
    let (st, j) = history(&own).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "the guardian reads their own history: {j}"
    );

    // The list: the child (summary) and their own record (full), never another family's child.
    let (st, ids, j) = w.ids(&tok, "?limit=100&sort=last_name").await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert!(
        ids.contains(&child) && ids.contains(&own) && !ids.contains(&other),
        "the guardian lists their child and themself only: {j}"
    );
    let row = |id: &str| {
        j["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == json!(id))
            .cloned()
            .unwrap()
    };
    assert_eq!(
        (
            row(&child)["entered_on"].clone(),
            row(&own)["entered_on"].clone()
        ),
        (J::Null, json!("2026-01-05")),
        "listed, the child's other fields read null, their own do not: {j}"
    );
    // The export holds the same: the child's name, never their other fields.
    let (st, _, csv) = w
        .raw(
            "GET",
            "/v1/records/individual/export.csv?fields=first_name,entered_on",
            &tok,
            None,
        )
        .await;
    assert!(
        st == StatusCode::OK
            && csv.contains("Lea")
            && csv.contains("2026-01-05")
            && !csv.contains("2026-01-06"),
        "a guardian's export holds the child's summary only: {st} {csv}"
    );
    // A filter or sort outside the summary would sort or narrow the children by a hidden value: refused.
    for q in [
        "?sort=entered_on",
        "?f.support_kind=individual",
        "?sort=-months_since_entry",
    ] {
        let (st, _, j) = w.ids(&tok, q).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some("list.summary_only")),
            "a guardian filters and sorts on summary fields only ({q}): {j}"
        );
    }
    let (st, ids, j) = w.ids(&tok, "?f.status=active&sort=first_name").await;
    assert!(st == StatusCode::OK && ids.len() <= 2, "{j}");

    // Learners only: a record of another kind held by the same child's user id (they also tutor) is not theirs to
    // read, the same answer as an id nobody holds.
    w.db.bootstrap_member(w.tenant, ActorId(kid), w.site_a, "tutor", &[])
        .await;
    let as_tutor = w.person(w.site_a, "Lea", "Work", "tutor").await;
    let (st, j) = patch_as(&w, &w.coord_a, &as_tutor, json!({ "actor_id": kid })).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = w.get(&tok, &as_tutor).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (st_none, j_none["code"].as_str()),
        "a guardian reads only their child's learner record, not another kind: {j}"
    );

    // Another agency, in the same database: a guardian there whose membership names our child's user id, and their
    // own child as a control. They read their own child, and never ours: not by id, list, export or history.
    let far = TenantId(Uuid::new_v4());
    w.db.add_tenant(far, true).await;
    let (far_net, far_site) = (Uuid::new_v4(), Uuid::new_v4());
    w.db.add_org(far, &[(far_net, None), (far_site, Some(far_net))])
        .await;
    let (far_coord, far_parent, far_kid) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    w.db.bootstrap_member(far, ActorId(far_coord), far_net, "manager", &[])
        .await;
    w.db.bootstrap_member(far, ActorId(far_kid), far_site, "learner", &[])
        .await;
    w.db.add_guardian(far, ActorId(far_parent), far_site, &[far_kid, kid])
        .await;
    let ctok = w.s.auth.issue(far, ActorId(far_coord), 3600).unwrap();
    let (st, j) = w
        .call(
            "POST",
            "/v1/records/individual",
            &ctok,
            Some(json!({ "site_id": far_site, "first_name": "Ada", "last_name": "Far", "kind": "learner" })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let far_child = j["id"].as_str().unwrap().to_string();
    // Set up as the owner: the link itself is tested in a_person_reads_their_own_profile_only.
    w.db.exec(&format!(
        "UPDATE individuals SET actor_id = '{far_kid}' WHERE tenant_id = '{}' AND id = '{far_child}';",
        far.0
    ))
    .await;
    let ftok = w.s.auth.issue(far, ActorId(far_parent), 3600).unwrap();
    let (st, j) = w.get(&ftok, &far_child).await;
    assert_eq!(
        (st, j["first_name"].as_str()),
        (StatusCode::OK, Some("Ada")),
        "the other agency's guardian reads their own child: {j}"
    );
    let (st, j) = w.get(&ftok, &child).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (st_none, j_none["code"].as_str()),
        "another agency's guardian reads our child: {j}"
    );
    let (st, j) = w
        .call(
            "GET",
            &format!("/v1/history/individual/{child}"),
            &ftok,
            None,
        )
        .await;
    assert_eq!(
        st,
        StatusCode::NOT_FOUND,
        "another agency's guardian reads our child's history: {j}"
    );
    let (st, ids, j) = w.ids(&ftok, "?limit=100").await;
    assert!(
        st == StatusCode::OK && ids.contains(&far_child) && !ids.contains(&child),
        "another agency's guardian lists our child: {j}"
    );
    let (st, _, csv) = w
        .raw(
            "GET",
            "/v1/records/individual/export.csv?fields=first_name",
            &ftok,
            None,
        )
        .await;
    assert!(
        st == StatusCode::OK && csv.contains("Ada") && !csv.contains("Lea"),
        "another agency's guardian exports our child: {st} {csv}"
    );
}

/// G78 archive guards: nobody is archived with an active or paused pair, a guardian neither while a child (of their
/// parent memberships) has one; a pupil comes back from the archive only with a guardian who is not archived. A
/// guardian membership the writer cannot see refuses the guardian's archive instead of skipping that child.
#[tokio::test]
async fn archiving_holds_open_pairs_and_follows_the_guardian() {
    let Some(w) = world().await else { return };
    let (tutor, kid, kid2, lone, parent) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    w.db.bootstrap_member(w.tenant, ActorId(tutor), w.site_a, "tutor", &[])
        .await;
    for k in [kid, kid2, lone] {
        w.db.bootstrap_member(w.tenant, ActorId(k), w.site_a, "learner", &[])
            .await;
    }
    w.db.add_guardian(w.tenant, ActorId(parent), w.site_a, &[kid, kid2])
        .await;
    let mut ids = vec![];
    for (first, kind, who) in [
        ("Tom", "tutor", tutor),
        ("Kim", "learner", kid),
        ("Kit", "learner", kid2),
        ("Lou", "learner", lone),
        ("Gus", "guardian", parent),
    ] {
        let id = w.person(w.site_a, first, "Home", kind).await;
        let (st, j) = patch_as(&w, &w.coord_a, &id, json!({ "actor_id": who })).await;
        assert_eq!(st, StatusCode::OK, "link {first}: {j}");
        ids.push(id);
    }
    let [t_ind, k_ind, k2_ind, lone_ind, g_ind] = <[String; 5]>::try_from(ids).unwrap();
    let t = w.tenant.0;
    let pair = Uuid::new_v4();
    w.db.exec(&format!(
        "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, provider_id, beneficiary_id, starts_on, status) \
         VALUES ('{t}', '{pair}', '{}', 'Pair', '{}', '{tutor}', '{kid}', '2026-09-01', 'paused');",
        w.site_a,
        Uuid::new_v4()
    ))
    .await;
    let status = |id: &str| {
        let (w, id) = (&w, id.to_string());
        async move { w.get(&w.manager, &id).await.1["status"].clone() }
    };
    let set = |id: &str, to: &str| {
        let (w, id, to) = (&w, id.to_string(), to.to_string());
        async move { patch_as(w, &w.manager, &id, json!({ "status": to })).await }
    };

    let (st, j) = set(&t_ind, "archived").await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::CONFLICT, Some("individual.archive_open_pair")),
        "a tutor with a paused pair is not archived: {j}"
    );
    let (st, j) = set(&g_ind, "archived").await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::CONFLICT, Some("individual.archive_open_pair")),
        "a guardian whose child has an open pair is not archived: {j}"
    );
    assert_eq!(
        (status(&g_ind).await, status(&k2_ind).await),
        (json!("active"), json!("active")),
        "a refused archive writes nothing"
    );

    w.db.exec(&format!(
        "UPDATE engagements SET status = 'ended' WHERE tenant_id = '{t}' AND id = '{pair}';"
    ))
    .await;
    let (st, j) = set(&g_ind, "archived").await;
    assert_eq!(
        st,
        StatusCode::OK,
        "with the pair ended, the guardian is archived: {j}"
    );
    assert_eq!(
        (status(&k_ind).await, status(&t_ind).await),
        (json!("active"), json!("active")),
        "a guardian's archive writes no one else"
    );
    let (st, j) = set(&k_ind, "archived").await;
    assert_eq!(
        st,
        StatusCode::OK,
        "a pupil with no open pair is archived: {j}"
    );
    let (st, j) = set(&k_ind, "active").await;
    assert_eq!(
        (st, j["code"].as_str()),
        (
            StatusCode::CONFLICT,
            Some("individual.reactivate_without_guardian")
        ),
        "a pupil comes back only with a guardian who is not archived: {j}"
    );
    let (st, j) = set(&g_ind, "active").await;
    assert_eq!(st, StatusCode::OK, "the guardian comes back: {j}");
    let (st, j) = set(&k_ind, "active").await;
    assert_eq!(
        st,
        StatusCode::OK,
        "a pupil comes back with their guardian back: {j}"
    );
    let (st, j) = set(&lone_ind, "archived").await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = set(&lone_ind, "active").await;
    assert_eq!(
        (st, j["code"].as_str()),
        (
            StatusCode::CONFLICT,
            Some("individual.reactivate_without_guardian")
        ),
        "a pupil with no guardian at all stays archived: {j}"
    );

    // A second parent membership of the guardian, at site B, lists another child: the site-A coordinator cannot
    // see it, so their archive of the guardian is refused, never applied to the children they see only.
    let far_kid = Uuid::new_v4();
    w.db.exec(&format!(
        "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope, children) \
         VALUES ('{t}', '{}', '{parent}', '{}', 'parent', '[]', '[\"{far_kid}\"]');",
        Uuid::new_v4(),
        w.site_b
    ))
    .await;
    let (st, j) = patch_as(&w, &w.coord_a, &g_ind, json!({ "status": "archived" })).await;
    assert!(
        st == StatusCode::FORBIDDEN || st == StatusCode::NOT_FOUND,
        "a guardian with a membership the writer cannot see is not archived by them: {st} {j}"
    );
    assert_eq!(
        (status(&g_ind).await, status(&k_ind).await),
        (json!("active"), json!("pre_registered")),
        "nothing written"
    );

    // Another agency in the same database (user ids are shared across agencies). (a) Our guardian's user also has a
    // parent membership there, listing a child with an active pair there: it does not hold our guardian's archive.
    // The control, in our agency, is the same set-up and refuses.
    let far = TenantId(Uuid::new_v4());
    w.db.add_tenant(far, true).await;
    let far_site = Uuid::new_v4();
    w.db.add_org(far, &[(far_site, None)]).await;
    let (far_kid, far_pair, far_tutor) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    w.db.add_guardian(far, ActorId(parent), far_site, &[far_kid])
        .await;
    let pair_sql = |tenant: Uuid, id: Uuid, site: Uuid, by: Uuid, to: Uuid| {
        format!(
            "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, provider_id, beneficiary_id, starts_on, status) \
             VALUES ('{tenant}', '{id}', '{site}', 'Pair', '{}', '{by}', '{to}', '2026-09-01', 'active');",
            Uuid::new_v4()
        )
    };
    w.db.exec(&pair_sql(far.0, far_pair, far_site, far_tutor, far_kid))
        .await;
    let own_pair = Uuid::new_v4();
    w.db.exec(&pair_sql(t, own_pair, w.site_a, tutor, kid2))
        .await;
    let (st, j) = set(&g_ind, "archived").await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::CONFLICT, Some("individual.archive_open_pair")),
        "control: a child of ours with an active pair holds the guardian's archive: {j}"
    );
    w.db.exec(&format!(
        "UPDATE engagements SET status = 'ended' WHERE tenant_id = '{t}' AND id = '{own_pair}';"
    ))
    .await;
    let (st, j) = set(&g_ind, "archived").await;
    assert_eq!(
        st,
        StatusCode::OK,
        "another agency's child's pair holds our guardian's archive: {j}"
    );
    let (st, j) = set(&g_ind, "active").await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // (b) Another agency's parent membership listing our learner's user id, with an active guardian record there, is
    // no guardian of ours: the pupil stays archived. The control: the same in our agency lets them come back.
    let far_parent = Uuid::new_v4();
    w.db.add_guardian(far, ActorId(far_parent), far_site, &[lone])
        .await;
    w.db.exec(&format!(
        "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id) \
         VALUES ('{}', '{}', '{far_site}', 'Fay', 'Far', 'guardian', '{far_parent}');",
        far.0,
        Uuid::new_v4()
    ))
    .await;
    let (st, j) = set(&lone_ind, "active").await;
    assert_eq!(
        (st, j["code"].as_str()),
        (
            StatusCode::CONFLICT,
            Some("individual.reactivate_without_guardian")
        ),
        "another agency's guardian brings our pupil back: {j}"
    );
    let near_parent = Uuid::new_v4();
    w.db.add_guardian(w.tenant, ActorId(near_parent), w.site_a, &[lone])
        .await;
    let near_ind = w.person(w.site_a, "Nan", "Home", "guardian").await;
    let (st, j) = patch_as(
        &w,
        &w.coord_a,
        &near_ind,
        json!({ "actor_id": near_parent }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = set(&lone_ind, "active").await;
    assert_eq!(
        st,
        StatusCode::OK,
        "control: a guardian of ours brings the pupil back: {j}"
    );

    // With the scheduling module off for the tenant, its pairs are not there: an open one holds no archive.
    w.db.exec(&format!(
        "UPDATE engagements SET status = 'active' WHERE tenant_id = '{t}' AND id = '{pair}';"
    ))
    .await;
    w.s.kernel
        .set_tenant_setting(&w.admin, "modules.enabled", json!([]))
        .await
        .unwrap();
    let (st, j) = set(&t_ind, "archived").await;
    assert_eq!(
        st,
        StatusCode::OK,
        "with the scheduling module off, a pair is not there to hold the archive: {j}"
    );
}

/// G78: a hop past the related maximum refuses (`command.related_too_many`) rather than judging part of the rows: with
/// the maximum at 1, a guardian with two parent memberships is not archived.
#[tokio::test]
async fn a_hop_past_the_related_maximum_refuses() {
    let Some(w) = world_on(pack_with_config("command.related_max: 1")).await else {
        return;
    };
    let (parent, kid, kid2) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    w.db.add_guardian(w.tenant, ActorId(parent), w.site_a, &[kid])
        .await;
    let g = w.person(w.site_a, "Gus", "Home", "guardian").await;
    let (st, j) = patch_as(&w, &w.coord_a, &g, json!({ "actor_id": parent })).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let set = |to: &str| {
        let (w, g, to) = (&w, g.clone(), to.to_string());
        async move { patch_as(w, &w.manager, &g, json!({ "status": to })).await }
    };
    let (st, j) = set("archived").await;
    assert_eq!(
        st,
        StatusCode::OK,
        "one parent membership is within the maximum: {j}"
    );
    let (st, j) = set("active").await;
    assert_eq!(st, StatusCode::OK, "{j}");
    w.db.add_guardian(w.tenant, ActorId(parent), w.site_a, &[kid2])
        .await;
    let (st, j) = set("archived").await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::CONFLICT, Some("command.related_too_many")),
        "a hop past the related maximum refuses: {j}"
    );
}

async fn patch_as(w: &W, tok: &str, id: &str, body: J) -> (StatusCode, J) {
    let (_, cur) = w.get(&w.manager, id).await;
    let mut b = body;
    b["version"] = cur["version"].clone();
    w.call(
        "PATCH",
        &format!("/v1/records/individual/{id}"),
        tok,
        Some(b),
    )
    .await
}

/// G-PCW-17: the people lists filter on a person's city and on the start of their postcode (a department), inside
/// the reader's view; a postcode's pattern characters match literally.
#[tokio::test]
async fn people_filter_on_city_and_postcode_start() {
    let Some(w) = world().await else { return };
    for (site, first, city, code) in [
        (w.site_a, "Ada", "Paris", "75011"),
        (w.site_a, "Leo", "Paris", "75020"),
        (w.site_a, "Mia", "Lyon", "69003"),
        // Holds the department's digits, not at its start: a prefix does not find it.
        (w.site_a, "Noa", "Lyon", "69750"),
        (w.site_b, "Sol", "Paris", "75005"),
    ] {
        let id = w.person(site, first, "Place", "learner").await;
        let (st, j) = patch_as(
            &w,
            &w.manager,
            &id,
            json!({ "city": city, "postal_code": code }),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{j}");
    }
    let by = |f: J| format!("?sort=display_name&filter={}", urlencode(&f.to_string()));
    let dept = json!({ "field": "postal_code", "op": "starts_with", "value": "75" });
    assert_eq!(
        w.names(&w.manager, &by(dept.clone())).await,
        (
            vec!["Ada Place".into(), "Leo Place".into(), "Sol Place".into()],
            3
        ),
        "PLACE FILTER: a department's postcodes are not found"
    );
    assert_eq!(
        w.names(&w.coord_a, &by(dept)).await.1,
        2,
        "the start of a postcode narrows inside the coordinator's view"
    );
    let lyon = json!({ "field": "city", "op": "eq", "value": "Lyon" });
    assert_eq!(
        w.names(&w.manager, &by(lyon)).await,
        (vec!["Mia Place".into(), "Noa Place".into()], 2)
    );
    for literal in ["7_", "%", "."] {
        let f = json!({ "field": "postal_code", "op": "starts_with", "value": literal });
        assert_eq!(
            w.names(&w.manager, &by(f)).await.1,
            0,
            "PLACE FILTER: {literal:?} is read as a pattern"
        );
    }
}

/// Owner decision V (ADR 004): a self-viewed field filters only on the rows where the reader reads it unmasked. A
/// person without `view_internal` finds their own row by their own city, as their read shows it, and a term on
/// another city finds nothing; staff find everyone in the city. Sort and search on it stay refused (the manifest).
#[tokio::test]
async fn a_self_viewed_place_filters_only_where_the_reader_sees_it() {
    let Some(w) = world().await else { return };
    let me = Uuid::new_v4();
    w.db.bootstrap_member(w.tenant, ActorId(me), w.site_a, "learner", &[])
        .await;
    let mine = w.person(w.site_a, "Ivy", "Self", "learner").await;
    let other = w.person(w.site_a, "Ned", "Else", "learner").await;
    let linked = json!({ "actor_id": me, "city": "Nantes" });
    for (id, body) in [(&mine, linked), (&other, json!({ "city": "Nantes" }))] {
        let (st, j) = patch_as(&w, &w.coord_a, id, body).await;
        assert_eq!(st, StatusCode::OK, "{j}");
    }
    let tok = w.s.auth.issue(w.tenant, ActorId(me), 3600).unwrap();
    let by = |city: &str| {
        let f = json!({ "field": "city", "op": "eq", "value": city });
        format!("?sort=display_name&filter={}", urlencode(&f.to_string()))
    };
    assert_eq!(
        w.names(&tok, &by("Nantes")).await,
        (vec!["Ivy Self".into()], 1),
        "SELF PLACE FILTER: THE PERSON DOES NOT FIND THEIR OWN ROW BY THEIR OWN CITY"
    );
    assert_eq!(
        w.names(&tok, &by("Lyon")).await.1,
        0,
        "another city finds their row"
    );
    assert_eq!(
        w.names(&w.coord_a, &by("Nantes")).await,
        (vec!["Ivy Self".into(), "Ned Else".into()], 2),
        "staff find everyone in the city"
    );
}

/// G-PCW-18, part 1: the people lists filter on their school's region (the school sheet's `region`, a lookup),
/// inside the reader's view of people, and the region reads under the reader's view of school sheets: a reader who
/// may not see the sheets finds nobody by region.
#[tokio::test]
async fn people_filter_on_their_school_s_region() {
    let Some(w) = world().await else { return };
    // School sheets are kept, and read, by a manager whose membership scope covers the sites (the pack's rule).
    let keeper = Uuid::new_v4();
    w.db.bootstrap_member(w.tenant, ActorId(keeper), w.net, "manager", &[w.net])
        .await;
    let keeper = w.s.auth.issue(w.tenant, ActorId(keeper), 3600).unwrap();
    for (site, region) in [(w.site_a, "North"), (w.site_b, "South")] {
        let body = json!({ "org_unit_id": site, "category": "school", "region": region });
        let (st, j) = w
            .call("POST", "/v1/records/site_profile", &keeper, Some(body))
            .await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
    }
    w.person(w.site_a, "Ada", "Region", "learner").await;
    w.person(w.site_b, "Sol", "Region", "learner").await;
    let by = |f: J| format!("?sort=display_name&filter={}", urlencode(&f.to_string()));
    let north = json!({ "field": "site_region", "op": "eq", "value": "North" });
    assert_eq!(
        w.names(&keeper, &by(north.clone())).await,
        (vec!["Ada Region".into()], 1),
        "SITE REGION: people are not found by their school's region"
    );
    let south = json!({ "field": "site_region", "op": "eq", "value": "South" });
    assert_eq!(
        w.names(&w.coord_a, &by(south)).await.1,
        0,
        "the region narrows inside the coordinator's view"
    );
    assert_eq!(w.names(&w.coord_a, &by(north.clone())).await.1, 1);
    let base = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packs/tutoring/access/policies.cedar"),
    )
    .unwrap();
    let closed = format!(
        "{base}\n@id(\"test-no-sheets\")\nforbid (principal in Role::\"coordinator\", action == Action::\"view\", resource is SiteProfile);\n"
    );
    w.s.kernel
        .publish_policies(&w.admin, &closed)
        .await
        .expect("the admin publishes");
    assert_eq!(
        w.names(&w.coord_a, &by(north)).await.1,
        0,
        "SITE REGION: a reader who may not see school sheets finds people by region"
    );
}

/// A name is found with or without its accents, its ligature or its curly apostrophe, however it was written, by the
/// search and by a filter; a letter that differs still finds nothing, and pattern characters stay plain.
#[tokio::test]
async fn a_search_reads_names_without_their_accents() {
    let Some(w) = world().await else { return };
    w.person(w.site_a, "Hélène", "Lecœur", "learner").await;
    // the accents written as characters of their own
    w.person(w.site_a, "E\u{301}loi\u{308}se", "L\u{2019}Haÿ", "learner")
        .await;
    w.person(w.site_a, "Helga", "Lecur", "learner").await;
    let hel = vec!["Hélène Lecœur".to_string()];
    let elo = vec!["E\u{301}loi\u{308}se L\u{2019}Haÿ".to_string()];
    for (words, want) in [
        ("helene", &hel),
        ("Hélène", &hel),
        ("HÉLÈNE lecoeur", &hel),
        ("Lecœur", &hel),
        ("eloise", &elo),
        ("Éloïse l'hay", &elo),
        ("helena", &vec![]),
        ("h%l%ne", &vec![]),
        // as it is typed: the ligature is found by its first half, and by its second
        ("leco", &hel),
        ("eur", &hel),
        // what a pattern would read as an operator is a letter to look for
        ("h.l.ne", &vec![]),
        ("helene|helga", &vec![]),
        ("(helene", &vec![]),
        ("[a-z]", &vec![]),
        ("^helene", &vec![]),
        ("helene\\", &vec![]),
        (&"é".repeat(2000), &vec![]),
    ] {
        let q = format!("?q={}", urlencode(words));
        assert_eq!(
            &w.names(&w.manager, &q).await.0,
            want,
            "WITHOUT ITS ACCENTS: {words}"
        );
    }
    w.db.exec("UPDATE individuals SET city = 'Hélèneville' WHERE first_name = 'Hélène'")
        .await;
    let starts =
        "?filter=%7B%22field%22:%22city%22,%22op%22:%22starts_with%22,%22value%22:%22hele%22%7D";
    assert_eq!(
        w.names(&w.manager, starts).await.0,
        hel,
        "A FILTER by accents"
    );
}

/// A filter by words and the values a filter offers read a text without its accents too, on the row and looked up; an
/// accent alone asks for nothing, so it finds nobody and is too short to look for.
#[tokio::test]
async fn a_filter_reads_words_without_their_accents() {
    let Some(w) = world().await else { return };
    let (t, a, net) = (w.tenant.0, w.site_a, w.net);
    let who = Uuid::new_v4();
    w.db.bootstrap_member(w.tenant, ActorId(who), net, "manager", &[net])
        .await;
    let keeper = w.s.auth.issue(w.tenant, ActorId(who), 3600).unwrap();
    w.person(a, "Ada", "Ștefan", "learner").await;
    w.person(w.site_b, "Sol", "Else", "learner").await;
    w.db.exec(&format!(
        "UPDATE individuals SET city = 'Hélèneville', actor_id = '{who}' WHERE tenant_id = '{t}' AND first_name = 'Ada'"
    ))
    .await;
    let ada = vec!["Ada Ștefan".to_string()];
    for (field, op, value, found) in [
        ("last_name", "contains", "stefa", true),
        ("last_name", "contains", "ȘTÉF", true),
        ("last_name", "contains", "stefe", false),
        ("city", "starts_with", "hele", true),
        ("city", "starts_with", "\u{301}", false),
        ("last_name", "contains", "\u{301}", false),
    ] {
        let f = json!({ "field": field, "op": op, "value": value }).to_string();
        let path = format!("?filter={}", urlencode(&f));
        let want = if found { ada.clone() } else { vec![] };
        let got = w.names(&keeper, &path).await.0;
        assert_eq!(got, want, "FILTER {field} {op} {value}");
    }
    // Looked up: who holds a role.
    for (value, n) in [("ada stef", 1), ("ada stefe", 0), ("\u{301}", 0)] {
        let f = json!({ "field": "person_label", "op": "contains", "value": value }).to_string();
        let path = format!("/v1/records/membership?filter={}", urlencode(&f));
        let (st, j) = w.call("GET", &path, &keeper, None).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        assert_eq!(j["total"], json!(n), "LOOKED UP {value}: {j}");
    }
    let marks = format!("?q={}", urlencode("\u{301}\u{323}"));
    assert_eq!(w.names(&keeper, &marks).await.1, 0, "AN ACCENT ALONE");
    let find = async |x: &str| {
        let path = format!(
            "/v1/records/individual/values?field=city&find={}",
            urlencode(x)
        );
        w.call("GET", &path, &keeper, None).await
    };
    let (st, j) = find("helene").await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        j["values"][0]["value"], "Hélèneville",
        "VALUES BY WORDS: {j}"
    );
    let (st, j) = find("e\u{301}\u{323}").await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "ONE LETTER: {j}");
}

/// G-PCW-22: a search of several words finds a person by full name in either order (each word matches one search
/// field), never someone only one word fits, never outside the reader's view; past the filter's terms it is refused.
#[tokio::test]
async fn a_search_matches_each_word_in_any_order() {
    let Some(w) = world().await else { return };
    w.person(w.site_a, "Chloé", "Laurent", "learner").await;
    w.person(w.site_a, "Laurent", "Moreau", "tutor").await;
    w.person(w.site_b, "Chloé", "Martin", "learner").await;
    let q = |s: &str| {
        let enc: String = s
            .bytes()
            .map(|c| match c {
                b'a'..=b'z' | b'A'..=b'Z' => (c as char).to_string(),
                _ => format!("%{c:02X}"),
            })
            .collect();
        format!("?sort=display_name&q={enc}")
    };
    for s in ["Chloé Laurent", "Laurent Chloé", "  laurent   chlo  "] {
        assert_eq!(
            w.names(&w.manager, &q(s)).await,
            (vec!["Chloé Laurent".into()], 1),
            "SEARCH WORDS: {s:?} does not find the person by full name"
        );
    }
    assert_eq!(
        w.names(&w.manager, &q("Laurent")).await.1,
        2,
        "one word still matches any field"
    );
    assert_eq!(w.names(&w.manager, &q("Chloé Moreau")).await.1, 0);
    // the words narrow inside the reader's view: the other site's Chloé is not found by a coordinator of site A
    assert_eq!(w.names(&w.coord_a, &q("Chloé Martin")).await, (vec![], 0));
    // RULE-LST-004: a search a line, and whoever one of them finds is listed, still inside the reader's view
    let (names, n) = w.names(&w.manager, &q("Chloé Laurent\n\nMoreau\n")).await;
    assert_eq!(
        (names, n),
        (vec!["Chloé Laurent".into(), "Laurent Moreau".into()], 2),
        "SEARCH LINES: one of several searches is not enough to be found"
    );
    // in both orders: an OR out of its brackets would escape the view on one side only
    for both in ["Martin\nMoreau", "Moreau\nMartin"] {
        assert_eq!(
            w.names(&w.coord_a, &q(both)).await,
            (vec!["Laurent Moreau".into()], 1),
            "SEARCH LINES: a search of several lines leaves the reader's view"
        );
    }
    let many = vec!["a"; 21].join(" ");
    let (st, j) = w
        .call(
            "GET",
            &format!("/v1/records/individual{}", q(&many)),
            &w.manager,
            None,
        )
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("filter.too_many_terms")
        ),
        "SEARCH WORDS: more words than a filter's terms are not refused: {j}"
    );
}
/// `step` as the onboarding module runs it for a caller who may not read the version (a guardian reads a summary):
/// the version as staff read it, the command as `who`.
async fn step_on(
    w: &W,
    who: &kernel_api::RequestCtx,
    id: &str,
    dates: &[(&str, &str)],
) -> Result<(), kernel_api::PortError> {
    use kernel_api::{Record, RecordId, Records, Value};
    let id = RecordId(Uuid::parse_str(id).unwrap());
    let cur = Records::get(&*w.s.kernel, &w.admin, "individuals", id).await?;
    let mut fields = Record::from([("version".to_string(), cur["version"].clone())]);
    for (f, d) in dates {
        fields.insert(f.to_string(), Value::Date(d.parse().unwrap()));
    }
    let none = Record::new();
    w.s.kernel
        .command(who, "individuals", id, "onboarding_step", none, fields)
        .await
        .map(|_| ())
}

/// `self_update.module_fields` (ADR 032): the module-only `onboarding_step` command writes the person's own
/// acceptance as them, under the self edit's grant, judged on the fields this call sets: only their own row, acting as
/// themself, the acceptance alone. A guardian, for their child or as themself, and a staff date need `edit`.
#[tokio::test]
async fn the_step_command_takes_the_persons_own_acceptance_alone() {
    use kernel_api::{PortError, RequestCtx};
    let Some(w) = world().await else { return };
    let (me, oli, kid, parent) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    for (who, role) in [(me, "tutor"), (oli, "tutor"), (kid, "learner")] {
        w.db.bootstrap_member(w.tenant, ActorId(who), w.site_a, role, &[])
            .await;
    }
    w.db.add_guardian(w.tenant, ActorId(parent), w.site_a, &[kid])
        .await;
    let mine = w.linked(w.site_a, "Mia", "Self", "tutor", me).await;
    let other = w.linked(w.site_a, "Oli", "Else", "tutor", oli).await;
    let child = w.person(w.site_a, "Lea", "Home", "learner").await;
    let (st, j) = patch_as(&w, &w.coord_a, &child, json!({ "actor_id": kid })).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "the site's coordinator links the child: {j}"
    );
    let as_me = RequestCtx::user(w.tenant, ActorId(me));
    let guardian = RequestCtx::user(w.tenant, ActorId(parent));
    let for_child = RequestCtx {
        subject: ActorId(kid),
        ..guardian
    };
    let accept = [("rules_accepted_on", "2026-10-02")];
    let j = step(&w, &as_me, &mine, &accept)
        .await
        .expect("the person's own acceptance, through the module's command");
    assert_eq!(j["rules_accepted_on"], json!("2026-10-02"), "{j}");
    let staff = ("record_validated_on", "2026-10-02");
    for (who, id, dates, what) in [
        (&as_me, &other, &accept[..], "another person's acceptance"),
        (
            &for_child,
            &child,
            &accept[..],
            "a guardian's, acting for the child",
        ),
        (&guardian, &child, &accept[..], "a guardian's, as themself"),
        (
            &as_me,
            &mine,
            &[staff][..],
            "their own review, a staff step",
        ),
        (
            &as_me,
            &mine,
            &[accept[0], staff][..],
            "their acceptance with a staff date",
        ),
    ] {
        let r = step_on(&w, who, id, dates).await;
        assert!(
            matches!(r, Err(PortError::Forbidden | PortError::NotFound)),
            "ADR 032: {what} through the step command: {r:?}"
        );
    }
    // Only a module-only command takes the grant: the same command, not module-only (a pack variant held in
    // memory; at load a command without `to` is module-only), needs `edit` for the person's own acceptance too.
    let mut variant = manifest::tutoring().clone();
    let b = variant
        .blueprints
        .iter_mut()
        .find(|b| b.entity == "individual")
        .unwrap();
    let mut open = b.commands["onboarding_step"].clone();
    open.module_only = false;
    b.commands.insert("open_step".into(), open);
    let variant: &'static manifest::Manifest = Box::leak(Box::new(variant));
    let k = w.db.kernel_on(w.s.clock.clone(), variant);
    let id = kernel_api::RecordId(Uuid::parse_str(&other).unwrap());
    let cur = kernel_api::Records::get(&k, &w.admin, "individuals", id)
        .await
        .unwrap();
    let as_oli = RequestCtx::user(w.tenant, ActorId(oli));
    let fields = kernel_api::Record::from([
        ("version".to_string(), cur["version"].clone()),
        (
            "rules_accepted_on".to_string(),
            kernel_api::Value::Date("2026-10-02".parse().unwrap()),
        ),
    ]);
    let r = kernel_api::Records::command(
        &k,
        &as_oli,
        "individuals",
        id,
        "open_step",
        kernel_api::Record::new(),
        fields,
    )
    .await;
    assert!(
        matches!(r, Err(PortError::Forbidden)),
        "a command that is not module-only took the self edit's grant: {r:?}"
    );

    // The generic edge never takes the acceptance, from the person either: create, update (dry run included), the
    // command routes, bulk, import and a command replayed offline (`Idempotency-Key`).
    let tok = w.s.auth.issue(w.tenant, ActorId(me), 3600).unwrap();
    let (_, cur) = w.get(&w.manager, &mine).await;
    let v = cur["version"].clone();
    let fields = json!({ "version": v, "rules_accepted_on": "2026-10-03" });
    let unknown = json!("command.unknown");
    let cases = [
        (
            "PATCH",
            format!("/v1/records/individual/{mine}"),
            fields.clone(),
            json!("field.not_updatable"),
        ),
        (
            "PATCH",
            format!("/v1/records/individual/{mine}?dry_run=true"),
            fields.clone(),
            json!("field.not_updatable"),
        ),
        (
            "POST",
            format!("/v1/records/individual/{mine}/onboarding_step"),
            json!({ "fields": fields }),
            unknown.clone(),
        ),
        (
            "POST",
            format!("/v1/commands/individual/{mine}/onboarding_step"),
            json!({}),
            unknown.clone(),
        ),
        (
            "POST",
            "/v1/bulk/individual/onboarding_step".to_string(),
            json!({ "items": [{ "id": mine, "fields": fields }] }),
            unknown.clone(),
        ),
    ];
    for (m, path, body, code) in cases {
        let (st, j) = w.call(m, &path, &tok, Some(body)).await;
        assert_eq!(
            (st, &j["code"]),
            (StatusCode::UNPROCESSABLE_ENTITY, &code),
            "ADR 032: the acceptance through {m} {path}: {j}"
        );
    }
    let replay = Request::builder()
        .method("POST")
        .uri(format!("/v1/records/individual/{mine}/onboarding_step"))
        .header("authorization", format!("Bearer {tok}"))
        .header("idempotency-key", "offline-1")
        .header("content-type", "application/json")
        .body(Body::from(json!({ "fields": fields }).to_string()))
        .unwrap();
    let resp = app(w.s.clone()).oneshot(replay).await.unwrap();
    let st = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let j: J = serde_json::from_slice(&bytes).unwrap_or(J::Null);
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::UNPROCESSABLE_ENTITY, &unknown),
        "ADR 032: the acceptance replayed offline: {j}"
    );
    let person = json!({ "site_id": w.site_a, "first_name": "Ana", "last_name": "New", "kind": "tutor",
        "rules_accepted_on": "2026-10-03" });
    let (st, j) = w
        .call(
            "POST",
            "/v1/records/individual",
            &w.manager,
            Some(person.clone()),
        )
        .await;
    assert_eq!(
        st,
        StatusCode::UNPROCESSABLE_ENTITY,
        "ADR 032: a create with the acceptance: {j}"
    );
    let (st, j) = w
        .call(
            "POST",
            "/v1/bulk/individual/create",
            &w.manager,
            Some(json!({ "items": [{ "fields": person }] })),
        )
        .await;
    assert_eq!(st, StatusCode::ACCEPTED, "{j}");
    let tester = Uuid::new_v4();
    w.db.bootstrap_member(w.tenant, ActorId(tester), w.net, "test_admin", &[])
        .await;
    let tester = w.s.auth.issue(w.tenant, ActorId(tester), 3600).unwrap();
    let (st, ran) = w.call("POST", "/test/timers/run", &tester, None).await;
    assert!(st.is_success(), "{st} {ran}");
    let job = format!("/v1/bulk/individual/jobs/{}", j["id"].as_str().unwrap());
    let (_, j) = w.call("GET", &job, &w.manager, None).await;
    assert_eq!(
        (&j["state"], &j["results"][0]["code"]),
        (&json!("done"), &json!("field.not_creatable")),
        "ADR 032: an import with the acceptance: {j}"
    );
    let (_, after) = w.get(&w.manager, &mine).await;
    assert_eq!(after["rules_accepted_on"], json!("2026-10-02"), "{after}");
}

/// Review of kmod/onboarding-self-step (#124): the kernel binds the self edit to the row's own person (`by`, in
/// `update_residual`), not only the pack's policies. A pack variant held in memory widens the tutors' self edit and
/// self profile to every tutor of their site; a tutor still changes their own first name alone.
#[tokio::test]
async fn the_self_edit_stays_on_the_persons_own_row_under_a_wider_policy() {
    use kernel_api::{PortError, Record, RecordId, Records, RequestCtx, Value};
    let Some(w) = world().await else { return };
    let (me, oli) = (Uuid::new_v4(), Uuid::new_v4());
    for who in [me, oli] {
        w.db.bootstrap_member(w.tenant, ActorId(who), w.site_a, "tutor", &[])
            .await;
    }
    let mine = w.linked(w.site_a, "Mia", "Self", "tutor", me).await;
    let other = w.linked(w.site_a, "Oli", "Else", "tutor", oli).await;
    let mut variant = manifest::tutoring().clone();
    let bound = "resource has actor && resource.actor == principal && ";
    for id in ["self-profile-tutor", "self-edit-tutor"] {
        let at = variant.policies.find(&format!("@id(\"{id}\")")).unwrap();
        let end = at + variant.policies[at..].find("};").unwrap();
        let widened = variant.policies[at..end].replacen(bound, "", 1);
        assert_ne!(
            widened,
            variant.policies[at..end],
            "{id} binds the row's person"
        );
        variant.policies.replace_range(at..end, &widened);
    }
    let variant: &'static manifest::Manifest = Box::leak(Box::new(variant));
    let k = w.db.kernel_on(w.s.clock.clone(), variant);
    let as_me = RequestCtx::user(w.tenant, ActorId(me));
    let rename = |id: &str| {
        let (k, id, ctx) = (&k, RecordId(Uuid::parse_str(id).unwrap()), as_me);
        let admin = &w.admin;
        async move {
            let cur = Records::get(k, admin, "individuals", id).await.unwrap();
            let fields = Record::from([
                ("version".to_string(), cur["version"].clone()),
                ("first_name".to_string(), Value::Text("Renamed".into())),
            ]);
            Records::update(k, &ctx, "individuals", id, fields).await
        }
    };
    let r = rename(&other).await;
    assert!(
        matches!(r, Err(PortError::Forbidden | PortError::NotFound)),
        "a tutor renamed another tutor through the widened self edit: {r:?}"
    );
    let r = rename(&mine).await;
    assert!(r.is_ok(), "the tutor's own rename under the variant: {r:?}");
    let (_, j) = w.get(&w.manager, &other).await;
    assert_eq!(
        j["first_name"],
        json!("Oli"),
        "the other tutor's name stays"
    );
}

/// k-meta-lookup-labels: the meta names a lookup on a field as that field's label column, and lists every lookup in
/// its read model with its own type, so a filter panel can draw it.
#[tokio::test]
async fn the_meta_lists_lookups_and_their_labels() {
    let Some(w) = world().await else { return };
    let meta = |e: &'static str| {
        let w = &w;
        async move {
            let (st, j) = w
                .call("GET", &format!("/v1/meta/{e}"), &w.coord_a, None)
                .await;
            assert_eq!(st, StatusCode::OK, "{j}");
            j
        }
    };
    let m = meta("membership").await;
    let actor = (m["fields"].as_array().unwrap().iter())
        .find(|f| f["name"] == "actor_id")
        .unwrap();
    assert_eq!(
        actor["label_column"],
        json!("person_label"),
        "LOOKUP LABEL: a lookup on a field is not its label column: {actor}"
    );
    let o = meta("org_unit").await;
    let col = |n: &str| {
        (o["read_model"].as_array().unwrap().iter())
            .find(|c| c["name"] == n)
            .cloned()
            .unwrap_or(J::Null)
    };
    assert_eq!(
        (&col("site_city")["kind"], &col("site_city")["type"]),
        (&json!("lookup"), &json!("text")),
        "LOOKUP READ MODEL: the read model lists no lookup: {o}"
    );
    assert_eq!(col("site_rooms")["type"], json!("int"), "{o}");
    // A lookup of another field is not the field's label: the school's id has no label column from site_city.
    let id = (o["fields"].as_array().unwrap().iter()).find(|f| f["name"] == "id");
    assert!(id.is_none_or(|f| f["label_column"].is_null()), "{o}");
    // A lookup names its target entity only while that module is on, as a count does.
    assert_eq!(col("legacy_id")["entity"], json!("legacy_ref"), "{o}");
    w.s.kernel
        .set_tenant_setting(&w.admin, "modules.enabled", json!([]))
        .await
        .unwrap();
    let off = meta("org_unit").await;
    let legacy = (off["read_model"].as_array().unwrap().iter())
        .find(|c| c["name"] == "legacy_id")
        .cloned()
        .unwrap_or(J::Null);
    assert!(
        legacy["entity"].is_null(),
        "LOOKUP OFF: a lookup names the entity of a module that is off: {legacy}"
    );
}

/// Owner decision V (ADR 004), the other side: a reader who sees other people's rows but reads their self-viewed
/// places masked (the remote coordinator: view on every person, view_internal on none) finds no one by those places,
/// for any operator; and a person's own row is never found by an internal field outside the self view.
#[tokio::test]
async fn a_masked_place_never_answers_a_filter() {
    let Some(w) = world().await else { return };
    for (first, city, code) in [("Ada", "Lyon", "69003"), ("Leo", "Paris", "75020")] {
        let id = w.person(w.site_a, first, "Place", "learner").await;
        let body = json!({ "city": city, "postal_code": code });
        let (st, j) = patch_as(&w, &w.manager, &id, body).await;
        assert_eq!(st, StatusCode::OK, "{j}");
    }
    let by = |f: J| format!("?sort=display_name&filter={}", urlencode(&f.to_string()));
    assert!(
        w.names(&w.remote, "?sort=display_name").await.1 >= 2,
        "the remote coordinator reads the people"
    );
    for f in [
        json!({ "field": "city", "op": "eq", "value": "Lyon" }),
        json!({ "field": "city", "op": "eq", "value": "Paris" }),
        json!({ "field": "postal_code", "op": "starts_with", "value": "69" }),
        json!({ "field": "city", "op": "not_in", "values": ["Paris"] }),
    ] {
        assert_eq!(
            w.names(&w.remote, &by(f.clone())).await.1,
            0,
            "SELF PLACE FILTER: A READER FINDS A PLACE THEY READ MASKED {f}"
        );
    }
    // `profile_flags` is internal and a filter, but not in the self view: the person reads it masked on their own row.
    let me = Uuid::new_v4();
    w.db.bootstrap_member(w.tenant, ActorId(me), w.site_a, "learner", &[])
        .await;
    let mine = w.person(w.site_a, "Ivy", "Self", "learner").await;
    let body = json!({ "actor_id": me, "profile_flags": ["minor"] });
    let (st, j) = patch_as(&w, &w.coord_a, &mine, body).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let tok = w.s.auth.issue(w.tenant, ActorId(me), 3600).unwrap();
    let flags = json!({ "field": "profile_flags", "op": "contains_any", "values": ["minor"] });
    assert_eq!(
        w.names(&tok, &by(flags)).await.1,
        0,
        "SELF PLACE FILTER: AN INTERNAL FIELD OUTSIDE THE SELF VIEW FINDS ONE'S OWN ROW"
    );
}

/// k-metrics-domain: the tutors with a place left who are free at one of a pupil's times. A place, a tutor's window or
/// a pupil's window the reader may not see counts nothing: not in the number, the filter, the order or the figure.
#[tokio::test]
async fn a_pupil_counts_the_tutors_free_at_their_times() {
    let Some(w) = world().await else { return };
    let (a, b, t) = (w.site_a, w.site_b, w.tenant.0);
    const FROM: &str = "2020-01-01";
    // Whose window, where, its weekday and minutes, its kind, its first and last day.
    type Window<'a> = (Uuid, &'a str, [i32; 2], &'a str, &'a str, &'a str);
    let window = async |who: Uuid, (site, day, at, kind, from, until): Window| {
        w.db.exec(&format!(
            "INSERT INTO availabilities (tenant_id, id, site_id, party_id, kind, weekday, start_minute, end_minute,
             valid_from, valid_until, status) VALUES ('{t}', gen_random_uuid(), '{site}', '{who}', '{kind}', '{day}',
             {}, {}, '{from}', nullif('{until}', '')::date, 'active')",
            at[0], at[1]
        ))
        .await;
    };
    // The pupil's name, what it shows, its window; its tutor's places left, where, and window; who the manager and the
    // coordinator of site A count. Each pupil has an hour of its own, with a gap before the next.
    let hour = |n: i32| [60 * n, 60 * n + 50];
    let on = |site: Uuid, n: i32| (site, "mon", hour(n), "available", FROM, "");
    type Case<'a> = (
        &'a str,
        &'a str,
        Window<'a>,
        i32,
        Uuid,
        Window<'a>,
        [i64; 2],
    );
    let today = chrono::Utc::now().date_naive().to_string();
    let rows: [Case; 17] = [
        (
            "Abel",
            "A PUPIL'S WINDOW THEY DO NOT SEE",
            on(b, 1),
            1,
            a,
            on(a, 1),
            [1, 0],
        ),
        (
            "Bell",
            "A PLACE THEY DO NOT SEE",
            on(a, 2),
            1,
            b,
            on(a, 2),
            [1, 0],
        ),
        (
            "Cole",
            "A TUTOR'S WINDOW THEY DO NOT SEE",
            on(a, 3),
            1,
            a,
            on(b, 3),
            [1, 0],
        ),
        (
            "Dean",
            "A TUTOR WITH TWO WINDOWS IS ONE",
            on(a, 4),
            1,
            a,
            on(a, 4),
            [1, 1],
        ),
        ("Eden", "NO PLACE LEFT", on(a, 5), 0, a, on(a, 5), [0, 0]),
        (
            "Finn",
            "FREE FOR A PART OF IT",
            on(a, 6),
            1,
            a,
            (a, "mon", [360, 400], "available", FROM, ""),
            [0, 0],
        ),
        (
            "Gale",
            "FREE ON ANOTHER DAY",
            on(a, 7),
            1,
            a,
            (a, "tue", hour(7), "available", FROM, ""),
            [0, 0],
        ),
        (
            "Hale",
            "NOT AVAILABLE THEN",
            on(a, 8),
            1,
            a,
            (a, "mon", hour(8), "unavailable", FROM, ""),
            [0, 0],
        ),
        (
            "Ives",
            "A WINDOW THAT HAS ENDED",
            (a, "mon", hour(9), "available", FROM, "2021-01-01"),
            1,
            a,
            (a, "mon", hour(9), "available", FROM, "2021-01-01"),
            [0, 0],
        ),
        (
            "Jett",
            "THE TUTOR'S ENDS BEFORE THE PUPIL'S STARTS",
            (a, "mon", hour(10), "available", "2099-01-01", ""),
            1,
            a,
            (a, "mon", hour(10), "available", FROM, "2098-01-01"),
            [0, 0],
        ),
        (
            "Kent",
            "THE PUPIL'S ENDS BEFORE THE TUTOR'S STARTS",
            (a, "mon", hour(11), "available", FROM, "2098-01-01"),
            1,
            a,
            (a, "mon", hour(11), "available", "2099-01-01", ""),
            [0, 0],
        ),
        (
            "Lane",
            "A TUTOR WHO HAS LEFT",
            on(a, 13),
            1,
            a,
            on(a, 13),
            [0, 0],
        ),
        (
            "Mara",
            "A SUSPENDED TUTOR",
            on(a, 14),
            1,
            a,
            on(a, 14),
            [0, 0],
        ),
        (
            "Nash",
            "A TUTOR WHOSE RECORD THEY DO NOT SEE",
            on(a, 15),
            1,
            a,
            on(a, 15),
            [1, 0],
        ),
        (
            "Pete",
            "THE TUTOR'S LAST DAY IS THE PUPIL'S FIRST",
            (a, "mon", hour(17), "available", "2098-01-01", ""),
            1,
            a,
            (a, "mon", hour(17), "available", FROM, "2098-01-01"),
            [1, 1],
        ),
        (
            "Quin",
            "THE PUPIL'S LAST DAY IS THE TUTOR'S FIRST",
            (a, "mon", hour(18), "available", FROM, "2098-01-01"),
            1,
            a,
            (a, "mon", hour(18), "available", "2098-01-01", ""),
            [1, 1],
        ),
        (
            "Rhea",
            "THE LAST DAY OF BOTH IS TODAY",
            (a, "mon", hour(16), "available", FROM, &today),
            1,
            a,
            (a, "mon", hour(16), "available", FROM, &today),
            [1, 1],
        ),
    ];
    w.db.exec(&format!(
        "INSERT INTO config_values (tenant_id, id, key, value)
         VALUES ('{t}', gen_random_uuid(), 'tenant.time_zone', '\"UTC\"')"
    ))
    .await;
    let place = async |who: Uuid, site: Uuid, left: i32| {
        w.db.exec(&format!(
            "INSERT INTO capacities (tenant_id, id, site_id, party_id, slots, remaining, status)
             VALUES ('{t}', gen_random_uuid(), '{site}', '{who}', 3, {left}, 'active')"
        ))
        .await;
    };
    let person = async |last: &str, kind: &str, status: &str, home: Uuid| {
        let who = Uuid::new_v4();
        w.db.exec(&format!(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, status, actor_id)
             VALUES ('{t}', gen_random_uuid(), '{home}', 'Ann', '{last}', '{kind}', '{status}', '{who}')"
        ))
        .await;
        who
    };
    let pupil = async |last: &str| person(last, "learner", "active", a).await;
    for (name, _, theirs, left, site, tutors, _) in &rows {
        window(pupil(name).await, *theirs).await;
        let (status, home) = match *name {
            "Lane" => ("archived", a),
            "Mara" => ("suspended", a),
            "Nash" => ("active", b),
            _ => ("active", a),
        };
        let tutor = person("Tutor", "tutor", status, home).await;
        place(tutor, *site, *left).await;
        window(tutor, *tutors).await;
        if *name == "Dean" {
            window(tutor, (a, "mon", [235, 295], "available", FROM, "")).await;
        }
    }
    // Someone who also has a place to give, at their own time.
    let both = pupil("Zorn").await;
    place(both, a, 1).await;
    window(both, on(a, 12)).await;

    let list = async |tok: &str, more: &str| -> Vec<(String, i64)> {
        let path = format!("/v1/records/individual?f.kind=learner{more}");
        let (st, j) = w.call("GET", &path, tok, None).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let one = |r: &J| {
            let name = r["last_name"].as_str().unwrap().to_string();
            (name, r["tutors_free"].as_i64().unwrap())
        };
        j["items"].as_array().unwrap().iter().map(one).collect()
    };
    for (n, tok) in [&w.manager, &w.coord_a].into_iter().enumerate() {
        let read = list(tok, "").await;
        assert_eq!(read.len(), rows.len() + 1);
        for (got, (name, shows, .., counted)) in read.iter().zip(&rows) {
            assert_eq!(got, &(name.to_string(), counted[n]), "{shows}: reader {n}");
        }
        assert_eq!(read[rows.len()], ("Zorn".into(), 0), "NOT THEIR OWN TUTOR");
    }
    let mut first = list(&w.coord_a, "&sort=-tutors_free&limit=4").await;
    first.sort();
    let first: Vec<&str> = first.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        first,
        ["Dean", "Pete", "Quin", "Rhea"],
        "THE ORDER TELLS NO MORE"
    );
    let one = json!({ "field": "tutors_free", "op": "range", "from": 1 }).to_string();
    let one = format!("&filter={}", one.replace('"', "%22").replace(' ', ""));
    for (tok, part) in [(&w.manager, 8), (&w.coord_a, 4)] {
        assert_eq!(
            list(tok, &one).await.len(),
            part,
            "THE FILTER TELLS NO MORE"
        );
        let path = "/v1/metrics/individual/pupils_tutor_free";
        let (st, j) = w.call("GET", path, tok, None).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        assert_eq!((&j["part"], &j["whole"]), (&json!(part), &json!(18)), "{j}");
    }
}

/// Nobody is archived from a session under way or still to come, whoever they are at it; a planned one that is over and
/// a cancelled one hold no one. The answer is the same for a session at a site the writer does not see.
#[tokio::test]
async fn no_one_is_archived_with_a_session_to_come() {
    let Some(w) = world().await else { return };
    let (t, far) = (w.tenant.0, w.site_b);
    let (tutor, other, stand_in, guest) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let mut ids = vec![];
    for (first, who) in [("Tom", tutor), ("Sam", stand_in), ("Gil", guest)] {
        w.db.bootstrap_member(w.tenant, ActorId(who), w.site_a, "tutor", &[])
            .await;
        let id = w.person(w.site_a, first, "Home", "tutor").await;
        let (st, j) = patch_as(&w, &w.coord_a, &id, json!({ "actor_id": who })).await;
        assert_eq!(st, StatusCode::OK, "link {first}: {j}");
        ids.push(id);
    }
    // A pupil without an account: the session names their record.
    let kid = w.person(w.site_a, "Kim", "Home", "learner").await;
    ids.push(kid.clone());
    let set = |id: &str, to: &str| {
        let (w, id, to) = (&w, id.to_string(), to.to_string());
        async move { patch_as(w, &w.coord_a, &id, json!({ "status": to })).await }
    };
    // The session at the other site: its state, and its start and end in hours from now.
    let o = Uuid::new_v4();
    w.db.exec(&format!(
        "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, substitute_id, status, title, \
           starts_at, ends_at, delivery_mode, kind) \
         VALUES ('{t}', '{o}', '{far}', '{tutor}', '{kid}', '{stand_in}', 'planned', 'Maths', now(), now(), 'in_person', 'tutorial'); \
         INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role, status) \
         VALUES ('{t}', '{}', '{o}', '{far}', '{guest}', 'provider', 'active');",
        Uuid::new_v4()
    ))
    .await;
    let session = |kind: &str, status: &str, from: i32, to: i32| {
        let sql = format!(
            "UPDATE occurrences SET kind = '{kind}', status = '{status}', starts_at = now() + interval '{from} hours', \
             ends_at = now() + interval '{to} hours' WHERE tenant_id = '{t}' AND id = '{o}';"
        );
        let w = &w;
        async move { w.db.exec(&sql).await }
    };
    for (what, kind, status, from, to) in [
        ("A SESSION TO COME", "tutorial", "planned", 24, 25),
        ("STARTED AND NOT YET OPENED", "tutorial", "planned", -1, 1),
        ("A SESSION UNDER WAY", "tutorial", "in_progress", -1, 1),
        (
            "A SESSION THAT RUNS LATE",
            "tutorial",
            "in_progress",
            -2,
            -1,
        ),
        ("A MEETING TO COME", "meeting", "planned", 24, 25),
    ] {
        session(kind, status, from, to).await;
        for (who, id) in ["THE TUTOR", "THE SUBSTITUTE", "A PARTICIPANT", "THE PUPIL"]
            .iter()
            .zip(&ids)
        {
            let (st, j) = set(id, "archived").await;
            assert_eq!(
                (st, j["code"].as_str()),
                (
                    StatusCode::CONFLICT,
                    Some("individual.archive_open_session")
                ),
                "ARCHIVED WITH {what}, {who}: {j}"
            );
        }
    }
    // Suspending is no leaving, and a change of anything else is not asked.
    for to in ["suspended", "active"] {
        let (st, j) = set(&ids[0], to).await;
        assert_eq!(st, StatusCode::OK, "{to} with a session to come: {j}");
    }
    // Taken off the session, or replaced: free to go, while the others are still held.
    session("tutorial", "planned", 24, 25).await;
    w.db.exec(&format!(
        "UPDATE participations SET status = 'removed' WHERE tenant_id = '{t}' AND party_id = '{guest}'; \
         UPDATE occurrences SET provider_id = '{other}' WHERE tenant_id = '{t}' AND id = '{o}';"
    ))
    .await;
    for id in [&ids[0], &ids[2]] {
        let (st, j) = set(id, "archived").await;
        assert_eq!(st, StatusCode::OK, "taken off the session: {j}");
    }
    // Over and never closed, then cancelled: neither holds the substitute.
    for (status, from, to) in [("planned", -2, -1), ("cancelled", 24, 25)] {
        session("tutorial", status, from, to).await;
        for to in ["archived", "active"] {
            let (st, j) = set(&ids[1], to).await;
            assert_eq!(st, StatusCode::OK, "{status} {from}: {to}: {j}");
        }
    }
}

/// The archive is refused whatever writes it: together with an unlink, by a link put on an archived record, or by a
/// create, one by one or in bulk. A record archived before the session was planned can still be edited and unlinked.
#[tokio::test]
async fn an_archive_is_asked_whatever_writes_it() {
    let Some(w) = world().await else { return };
    let (t, far, who, o) = (w.tenant.0, w.site_b, Uuid::new_v4(), Uuid::new_v4());
    w.db.bootstrap_member(w.tenant, ActorId(who), w.site_a, "tutor", &[])
        .await;
    w.db.exec(&format!(
        "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, status, title, starts_at, ends_at, \
           delivery_mode, kind) \
         VALUES ('{t}', '{o}', '{far}', '{who}', 'planned', 'Maths', now() + interval '24 hours', \
           now() + interval '25 hours', 'in_person', 'tutorial');"
    ))
    .await;
    let refused = |what: &str, st: StatusCode, j: &J| {
        assert!(
            st == StatusCode::CONFLICT && j["code"] == "individual.archive_open_session",
            "{what}: {st} {j}"
        );
    };
    let id = w.person(w.site_a, "Tom", "Home", "tutor").await;
    let set = |id: &str, body: J| {
        let (w, id) = (&w, id.to_string());
        async move { patch_as(w, &w.manager, &id, body).await }
    };
    let (st, j) = set(&id, json!({ "actor_id": who })).await;
    assert_eq!(st, StatusCode::OK, "link: {j}");
    let (st, j) = set(&id, json!({ "status": "archived", "actor_id": null })).await;
    refused("ARCHIVED AND UNLINKED IN ONE WRITE", st, &j);
    // Unlinked first, the record names nobody expected: it is archived, and never linked to them again.
    for body in [json!({ "actor_id": null }), json!({ "status": "archived" })] {
        let (st, j) = set(&id, body).await;
        assert_eq!(st, StatusCode::OK, "{j}");
    }
    let (st, j) = set(&id, json!({ "actor_id": who })).await;
    refused("AN ARCHIVED RECORD LINKED TO SOMEONE EXPECTED", st, &j);
    let new = json!({ "site_id": w.site_a, "first_name": "Tim", "last_name": "Home", "kind": "tutor",
        "actor_id": who, "status": "archived" });
    let post = |path: &'static str, body: J| w.call("POST", path, &w.manager, Some(body));
    let (st, j) = post("/v1/records/individual", new.clone()).await;
    refused("CREATED ARCHIVED", st, &j);
    let (st, j) = post(
        "/v1/bulk/individual/create",
        json!({ "items": [{ "fields": new }] }),
    )
    .await;
    assert_eq!(st, StatusCode::ACCEPTED, "{j}");
    let tester = Uuid::new_v4();
    w.db.bootstrap_member(w.tenant, ActorId(tester), w.net, "test_admin", &[])
        .await;
    let tester = w.s.auth.issue(w.tenant, ActorId(tester), 3600).unwrap();
    let (st, ran) = w.call("POST", "/test/timers/run", &tester, None).await;
    assert!(st.is_success(), "{st} {ran}");
    let job = format!("/v1/bulk/individual/jobs/{}", j["id"].as_str().unwrap());
    let (_, j) = w.call("GET", &job, &w.manager, None).await;
    assert!(
        j.to_string().contains("individual.archive_open_session"),
        "CREATED ARCHIVED IN BULK: {j}"
    );
    // Archived while nothing was planned: the session planned since is no reason to refuse an edit, or the unlink.
    let plan = |status: &str| {
        let sql = format!(
            "UPDATE occurrences SET status = '{status}' WHERE tenant_id = '{t}' AND id = '{o}';"
        );
        let w = &w;
        async move { w.db.exec(&sql).await }
    };
    plan("cancelled").await;
    let (st, j) = set(&id, json!({ "actor_id": who })).await;
    assert_eq!(st, StatusCode::OK, "nothing planned: {j}");
    plan("planned").await;
    for body in [json!({ "city": "Lyon" }), json!({ "actor_id": null })] {
        let (st, j) = set(&id, body).await;
        assert_eq!(st, StatusCode::OK, "AN ARCHIVED RECORD IS ASKED AGAIN: {j}");
    }
}

/// The people lists filter on each onboarding step by its own date, done or not yet: "no information meeting", or a
/// file complete but for the certificate. Those a reader does not see stay out of the answer.
#[tokio::test]
async fn people_filter_on_the_onboarding_steps_left() {
    let Some(w) = world().await else { return };
    const STEPS: [&str; 5] = [
        "info_meeting_on",
        "rules_accepted_on",
        "record_validated_on",
        "contract_signed_on",
        "certificate_on",
    ];
    // Ada has done none, Ben all but the last, Cleo all of them; Dan, at another site, none.
    for (site, first, done) in [
        (w.site_a, "Ada", 0),
        (w.site_a, "Ben", 4),
        (w.site_a, "Cleo", 5),
        (w.site_b, "Dan", 0),
    ] {
        let id = w.person(site, first, "Step", "learner").await;
        let dates: Vec<_> = STEPS[..done].iter().map(|f| (*f, "2026-09-02")).collect();
        if done > 0 {
            step(&w, &w.admin, &id, &dates).await.expect("a step");
        }
    }
    let list = |tok: &str, one: J| {
        let (w, tok) = (&w, tok.to_string());
        let q = urlencode(&one.to_string());
        async move {
            w.names(&tok, &format!("?sort=first_name&filter={q}"))
                .await
                .0
        }
    };
    for (i, f) in STEPS.iter().enumerate() {
        let (left, done) = if i < 4 {
            (vec!["Ada Step"], vec!["Ben Step", "Cleo Step"])
        } else {
            (vec!["Ada Step", "Ben Step"], vec!["Cleo Step"])
        };
        for (op, want) in [("is_empty", left), ("is_not_empty", done)] {
            let got = list(&w.coord_a, json!({ "field": f, "op": op })).await;
            assert_eq!(got, want, "A STEP IS FILTERED BY ITS OWN DATE: {f} {op}");
        }
    }
}

/// A phone number is one a person can dial, for the person and for the one to call beside them.
#[tokio::test]
async fn a_persons_phone_is_a_number() {
    let Some(w) = world().await else { return };
    let id = w.person(w.site_a, "Ada", "Dial", "tutor").await;
    for field in ["phone", "second_contact_phone"] {
        for bad in ["call me", "12", "06 12 34 56 78 or later"] {
            let (st, j) = patch_as(&w, &w.manager, &id, json!({ field: bad })).await;
            assert_eq!(
                (st, &j["code"], &j["params"]["field"]),
                (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    &json!("field.bad_format"),
                    &json!(field)
                ),
                "STORED A PHONE THAT IS NO NUMBER: {field} {bad}: {j}"
            );
        }
        for good in ["+33600000001", "06 00 00 00 01", "06.00.00.00.01"] {
            let (st, j) = patch_as(&w, &w.manager, &id, json!({ field: good })).await;
            assert_eq!((st, &j[field]), (StatusCode::OK, &json!(good)), "{j}");
        }
    }
}
