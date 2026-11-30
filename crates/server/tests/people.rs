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
    site_a: Uuid,
    site_b: Uuid,
    manager: String,
    /// A coordinator who manages site A only.
    coord_a: String,
    /// A remote coordinator: plans remote sessions across sites, reads the whole directory.
    remote: String,
    /// A manager of another agency.
    other_manager: String,
    tenant: TenantId,
    /// The test database (kept for the world's lifetime; owner access for set-up).
    db: TestDb,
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
    let (m, c) = (Uuid::new_v4(), Uuid::new_v4());
    db.bootstrap_member(tenant, ActorId(m), net, "manager", &[])
        .await;
    db.bootstrap_member(tenant, ActorId(c), site_a, "coordinator", &[site_a])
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
    let man = manifest::tutoring();
    let kernel = Arc::new(db.kernel(clock.clone()));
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
        site_a,
        site_b,
        manager,
        coord_a,
        remote,
        other_manager,
        tenant,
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
    // The site label is the coordinator's own site; a coordinator may change these people but not add one.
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
    assert_eq!(j["can"]["create"], false, "{j}");
    let (_, j) = w
        .call("GET", "/v1/records/individual", &w.manager, None)
        .await;
    assert_eq!(j["can"]["create"], true, "{j}");
    // A remote coordinator reads the whole agency, read only: no row is editable and nobody can be added.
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
    assert_eq!(j["can"]["create"], false, "{j}");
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
    // A coordinator does not add people; the refusal does not depend on the site named.
    for site in [w.site_a, w.site_b] {
        let (st, j) = w
            .call(
                "POST",
                "/v1/records/individual",
                &w.coord_a,
                Some(json!({ "site_id": site, "first_name": "New", "last_name": "Person", "kind": "tutor" })),
            )
            .await;
        assert_eq!(st, StatusCode::FORBIDDEN, "{j}");
    }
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
    // A manager reads staff memberships only (fam-4): the relation reads what the writer sees (`read: visible`),
    // so a family membership neither refuses nor helps. A manager linking a guardian individual of site A gets the
    // same answer whether or not the user is a parent there, and so for a learner; the site's coordinator, who sees
    // the site's families, gets the exact answer.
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
        vec![rule.clone(); 4],
        "manager: family links answer alike"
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

    // The kind decides the role the rule asks for: a linked tutor individual turned into a learner one is refused.
    let (_, cur) = w.get(&c, &ta).await;
    let (st, j) = w
        .call(
            "PATCH",
            &format!("/v1/records/individual/{ta}"),
            &c,
            Some(json!({ "kind": "learner", "version": cur["version"] })),
        )
        .await;
    assert_eq!(
        (st, j["code"].clone()),
        rule,
        "a kind change keeps the rule: {j}"
    );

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
