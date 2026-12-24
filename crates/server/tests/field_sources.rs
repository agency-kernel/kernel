//! Dependent choices (ADR 035: `source.live`, `source.depends`) over HTTP on a real database. The tutoring pack takes
//! no source yet, so the test adds choices to `individual`: an activity of the chosen activity type (one, and a list), a
//! label by the person's kind and the caller's role, one by the role alone, one by the record's department, and another
//! person of that department.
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

/// The added fields: name, column type, declaration.
const FIELDS: [(&str, &str, &str); 7] = [
    (
        "act_type_id",
        "uuid",
        "type: uuid, ref: ref_item, ref_where: { kind: activity_type }",
    ),
    (
        "act_id",
        "uuid",
        "type: uuid, ref: ref_item, ref_where: { kind: activity }, source: { live: [active], depends: [{ on: act_type_id, match: link_id }] }",
    ),
    (
        "act_ids",
        "jsonb",
        "type: json, ref: ref_item, rules: { multiple: true }, source: { live: [active], depends: [{ on: act_type_id, match: link_id }] }",
    ),
    (
        "tag_id",
        "uuid",
        "type: uuid, ref: ref_item, source: { depends: [{ on: kind, match: cycle, map: { tutor: [pro], learner: [kid] } }, { on: $roles, match: modes, or_empty: true, map: { manager: [remote], coordinator: [in_person] } }] }",
    ),
    // Only the manager's role has a line in the map.
    (
        "badge_id",
        "uuid",
        "type: uuid, ref: ref_item, source: { depends: [{ on: $roles, match: modes, or_empty: true, map: { manager: [remote] } }] }",
    ),
    (
        "kit_id",
        "uuid",
        "type: uuid, ref: ref_item, source: { depends: [{ on: department, match: cycle, or_empty: true }] }",
    ),
    (
        "peer_id",
        "uuid",
        "type: uuid, ref: individual, source: { depends: [{ on: department, match: department, when_empty: any }], search: { min_length: 2, sort: last_name }, auto_select: true }",
    ),
];

fn manifest() -> &'static manifest::Manifest {
    let path = "packs/tutoring/blueprints/individual.yaml";
    let mut files: Vec<(String, String)> = manifest::tutoring_sources()
        .files
        .iter()
        .map(|(p, t)| (p.to_string(), t.to_string()))
        .collect();
    let f = files.iter_mut().find(|(p, _)| p == path).expect(path);
    let (before, writes) = ("  - { name: volunteer_roles,", "level_ids, entered_on");
    assert!(f.1.contains(before) && f.1.contains(writes));
    let added: String = FIELDS
        .iter()
        .map(|(n, _, d)| {
            format!("  - {{ name: {n}, nullable: true, label: field.individual.level_id, {d} }}\n")
        })
        .collect();
    let names = FIELDS.map(|(n, _, _)| n).join(", ");
    f.1 = f.1.replacen(before, &format!("{added}{before}"), 1);
    f.1 =
        f.1.replace(writes, &format!("level_ids, {names}, entered_on"));
    let m = manifest::Manifest::from_sources(&manifest::Sources {
        files: files
            .iter()
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect(),
    })
    .expect("pack with dependent choices");
    Box::leak(Box::new(m))
}

struct W {
    s: Shared,
    site: Uuid,
    site_b: Uuid,
    manager: String,
    other_manager: String,
    /// A coordinator of `site` only: sees the people of `site`, not those of `site_b`.
    coordinator: String,
    db: TestDb,
}

async fn world() -> Option<W> {
    let man = manifest();
    let db = TestDb::new().await?;
    for (n, ty, _) in FIELDS {
        db.exec(&format!("ALTER TABLE individuals ADD COLUMN {n} {ty}"))
            .await;
    }
    let (tenant, other) = (TenantId(Uuid::new_v4()), TenantId(Uuid::new_v4()));
    let (site, other_site) = (Uuid::new_v4(), Uuid::new_v4());
    let (m, om, co) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let (net, site_b) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    db.add_org(
        tenant,
        &[(net, None), (site, Some(net)), (site_b, Some(net))],
    )
    .await;
    db.bootstrap_member(tenant, ActorId(m), net, "manager", &[net])
        .await;
    db.bootstrap_member(tenant, ActorId(co), site, "coordinator", &[site])
        .await;
    db.add_tenant(other, true).await;
    db.add_org(other, &[(other_site, None)]).await;
    db.bootstrap_member(other, ActorId(om), other_site, "manager", &[])
        .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let kernel = Arc::new(
        server::edge::widest_rates(man)
            .into_iter()
            .fold(db.kernel_on(clock.clone(), man), |k, (key, v)| {
                k.with_platform_setting(key, v).unwrap()
            }),
    );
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
    let other_manager = s.auth.issue(other, ActorId(om), 3600).unwrap();
    let coordinator = s.auth.issue(tenant, ActorId(co), 3600).unwrap();
    Some(W {
        s,
        site,
        site_b,
        manager,
        other_manager,
        coordinator,
        db,
    })
}

impl W {
    async fn call(&self, method: &str, path: &str, tok: &str, body: Option<J>) -> (StatusCode, J) {
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {tok}"));
        if body.is_some() {
            req = req.header("content-type", "application/json");
        }
        let req = req
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
            .unwrap();
        let res = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }
    /// A reference item with `body` over its kind and code; its id.
    async fn item(&self, tok: &str, kind: &str, code: &str, body: J) -> String {
        let mut b = json!({ "kind": kind, "code": code, "label": code });
        b.as_object_mut()
            .unwrap()
            .extend(body.as_object().unwrap().clone());
        let (st, j) = self
            .call("POST", "/v1/records/ref_item", tok, Some(b))
            .await;
        assert_eq!(st, StatusCode::CREATED, "{kind} {code}: {j}");
        j["id"].as_str().unwrap().to_string()
    }
    /// Creates a person of `site` with `body`, as the manager.
    async fn person(&self, site: Uuid, body: J) -> (StatusCode, J) {
        let mut b =
            json!({ "site_id": site, "first_name": "Tia", "last_name": "Dep", "kind": "tutor" });
        b.as_object_mut()
            .unwrap()
            .extend(body.as_object().unwrap().clone());
        self.call("POST", "/v1/records/individual", &self.manager, Some(b))
            .await
    }
    /// Changes `person` (its newest version) with `body`.
    async fn change(&self, tok: &str, person: &J, mut body: J) -> (StatusCode, J) {
        let path = format!("/v1/records/individual/{}", person["id"].as_str().unwrap());
        let (_, cur) = self.call("GET", &path, tok, None).await;
        body["version"] = cur["version"].clone();
        self.call("PATCH", &path, tok, Some(body)).await
    }
}

/// `(status, code, params)` of a refusal.
fn refusal((st, j): &(StatusCode, J)) -> (u16, &str, &J) {
    (
        st.as_u16(),
        j["code"].as_str().unwrap_or("none"),
        &j["params"],
    )
}

#[tokio::test]
async fn a_choice_outside_its_parent_answers_like_an_id_nobody_holds() {
    let Some(w) = world().await else { return };
    let m = &w.manager;
    let sport = w.item(m, "activity_type", "sport", json!({})).await;
    let art = w.item(m, "activity_type", "art", json!({})).await;
    let judo = w
        .item(m, "activity", "judo", json!({ "link_id": sport }))
        .await;
    let clay = w
        .item(m, "activity", "clay", json!({ "link_id": art }))
        .await;
    let theirs = w
        .item(&w.other_manager, "activity", "judo", json!({}))
        .await;

    let ok = w
        .person(
            w.site,
            json!({ "act_type_id": sport, "act_id": judo, "act_ids": [judo] }),
        )
        .await;
    assert_eq!(ok.0, StatusCode::CREATED, "{}", ok.1);
    let unknown = w
        .person(
            w.site,
            json!({ "act_type_id": sport, "act_id": Uuid::new_v4() }),
        )
        .await;
    let field = json!({ "field": "act_id" });
    assert_eq!(refusal(&unknown), (404, "field.ref_not_found", &field));
    // The check runs on the stored row, so the rollback must take the trail and the events with it.
    let written = "SELECT (SELECT count(*) FROM trail) + (SELECT count(*) FROM jobs)";
    let before = w.db.scalar(written).await;
    let outside = w
        .person(w.site, json!({ "act_type_id": sport, "act_id": clay }))
        .await;
    assert_eq!(outside, unknown, "an activity of another type");
    let foreign = w
        .person(w.site, json!({ "act_type_id": sport, "act_id": theirs }))
        .await;
    assert_eq!(foreign, unknown, "another agency's activity");
    let orphan = w.person(w.site, json!({ "act_id": judo })).await;
    assert_eq!(orphan, unknown, "a choice without its parent");
    let mixed = w
        .person(
            w.site,
            json!({ "act_type_id": sport, "act_ids": [judo, clay] }),
        )
        .await;
    assert_eq!(
        refusal(&mixed),
        (404, "field.ref_not_found", &json!({ "field": "act_ids" })),
        "one item of a list outside its parent"
    );
    assert_eq!(
        w.db.scalar(written).await,
        before,
        "a refused choice leaves no trail and fires nothing"
    );
}

#[tokio::test]
async fn a_parent_changed_under_a_kept_choice_is_refused_until_it_is_cleared() {
    let Some(w) = world().await else { return };
    let m = &w.manager;
    let sport = w.item(m, "activity_type", "sport", json!({})).await;
    let art = w.item(m, "activity_type", "art", json!({})).await;
    let judo = w
        .item(m, "activity", "judo", json!({ "link_id": sport }))
        .await;
    let clay = w
        .item(m, "activity", "clay", json!({ "link_id": art }))
        .await;
    let (st, p) = w
        .person(w.site, json!({ "act_type_id": sport, "act_id": judo }))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{p}");
    let outdated = w.change(m, &p, json!({ "act_type_id": art })).await;
    assert_eq!(
        refusal(&outdated),
        (
            422,
            "field.choice_outdated",
            &json!({ "field": "act_id", "on": "act_type_id" })
        ),
        "a kept choice of the old parent"
    );
    // A write that leaves the parent alone does not ask again; the choice moves or clears with its parent.
    let other = w.change(m, &p, json!({ "first_name": "Zoe" })).await;
    assert_eq!(other.0, StatusCode::OK, "{}", other.1);
    let moved = w
        .change(m, &p, json!({ "act_type_id": art, "act_id": clay }))
        .await;
    assert_eq!(moved.0, StatusCode::OK, "{}", moved.1);
    let cleared = w
        .change(m, &p, json!({ "act_type_id": null, "act_id": null }))
        .await;
    assert_eq!(cleared.0, StatusCode::OK, "{}", cleared.1);
}

#[tokio::test]
async fn a_retired_choice_stays_on_its_record_and_is_refused_to_a_new_one() {
    let Some(w) = world().await else { return };
    let m = &w.manager;
    let sport = w.item(m, "activity_type", "sport", json!({})).await;
    let judo = w
        .item(m, "activity", "judo", json!({ "link_id": sport }))
        .await;
    let yoga = w
        .item(m, "activity", "yoga", json!({ "link_id": sport }))
        .await;
    let with = json!({ "act_type_id": sport, "act_id": judo, "act_ids": [judo] });
    let (st, p) = w.person(w.site, with.clone()).await;
    assert_eq!(st, StatusCode::CREATED, "{p}");
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/records/ref_item/{judo}/archive"),
            m,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let fresh = w.person(w.site, with).await;
    assert_eq!(
        refusal(&fresh),
        (404, "field.ref_not_found", &json!({ "field": "act_id" })),
        "a retired choice on a new record"
    );
    let kept = w
        .change(m, &p, json!({ "act_id": judo, "act_ids": [judo, yoga] }))
        .await;
    assert_eq!(
        kept.0,
        StatusCode::OK,
        "a retired choice already held: {}",
        kept.1
    );
}

#[tokio::test]
async fn a_hidden_kept_choice_answers_alike_whether_it_fits_or_not() {
    let Some(w) = world().await else { return };
    let mut answers = vec![];
    for department in ["North", "South"] {
        // A person of the other site, whom the coordinator of `site` cannot see.
        let (st, far) = w
            .person(w.site_b, json!({ "department": department }))
            .await;
        assert_eq!(st, StatusCode::CREATED, "{far}");
        // Set while the record names no department: any person fits.
        let (st, p) = w.person(w.site, json!({ "peer_id": far["id"] })).await;
        assert_eq!(st, StatusCode::CREATED, "{p}");
        let own = w
            .change(&w.manager, &p, json!({ "department": department }))
            .await;
        assert_eq!(own.0, StatusCode::OK, "who sees the person: {}", own.1);
        let (st, p) = w.person(w.site, json!({ "peer_id": far["id"] })).await;
        assert_eq!(st, StatusCode::CREATED, "{p}");
        answers.push(
            w.change(&w.coordinator, &p, json!({ "department": "North" }))
                .await,
        );
    }
    let on = json!({ "field": "peer_id", "on": "department" });
    assert_eq!(
        refusal(&answers[0]),
        (422, "field.choice_outdated", &on),
        "a hidden person who fits"
    );
    assert_eq!(answers[0], answers[1], "a hidden person who does not fit");
}

#[tokio::test]
async fn the_kind_and_the_callers_role_narrow_the_choices() {
    let Some(w) = world().await else { return };
    let m = &w.manager;
    let tag = |code: &'static str, cycle: &'static str, modes: J| {
        let w = &w;
        async move {
            w.item(m, "theme", code, json!({ "cycle": cycle, "modes": modes }))
                .await
        }
    };
    let remote = tag("remote", "pro", json!(["remote"])).await;
    let onsite = tag("onsite", "pro", json!(["in_person"])).await;
    let any = tag("any", "pro", J::Null).await;
    let kid = tag("kid", "kid", J::Null).await;
    let (st, p) = w.person(w.site, json!({ "tag_id": remote })).await;
    assert_eq!(st, StatusCode::CREATED, "{p}");
    let not_found = json!({ "field": "tag_id" });
    for (what, tok, id, ok) in [
        (
            "a mode of the coordinator, by the manager",
            m,
            &onsite,
            false,
        ),
        (
            "a mode of the coordinator, by them",
            &w.coordinator,
            &onsite,
            true,
        ),
        // Held already: the coordinator's role does not undo what the record holds.
        ("an unrelated edit", &w.coordinator, &onsite, true),
        (
            "a mode of the manager, by the coordinator",
            &w.coordinator,
            &remote,
            false,
        ),
        ("no mode set", m, &any, true),
        ("a cycle of another kind of person", m, &kid, false),
    ] {
        let r = w
            .change(tok, &p, json!({ "tag_id": id, "first_name": "Ed" }))
            .await;
        if ok {
            assert_eq!(r.0, StatusCode::OK, "{what}: {}", r.1);
        } else {
            assert_eq!(
                refusal(&r),
                (404, "field.ref_not_found", &not_found),
                "{what} must be refused"
            );
        }
    }
    // A value with no line in the map allows nothing.
    let staff = w
        .person(w.site, json!({ "kind": "staff", "tag_id": any }))
        .await;
    assert_eq!(refusal(&staff), (404, "field.ref_not_found", &not_found));

    // The meta serves the filter, with the caller's own values and never the map by role.
    let read = |tok: String| {
        let w = &w;
        async move {
            let (st, j) = w.call("GET", "/v1/meta/individual", &tok, None).await;
            assert_eq!(st, StatusCode::OK, "{j}");
            let fields = j["fields"].as_array().unwrap().clone();
            let of =
                move |n: &str| fields.iter().find(|f| f["name"] == n).unwrap()["source"].clone();
            (of("tag_id"), of("peer_id"), of("programme_id"))
        }
    };
    let (tag, peer, plain) = read(w.coordinator.clone()).await;
    assert_eq!(
        tag["depends"][1],
        json!({ "match": "modes", "values": ["in_person"], "or_empty": true })
    );
    assert_eq!(tag["depends"][0]["map"]["tutor"], json!(["pro"]));
    assert_eq!(peer["search"]["min_length"], json!(2));
    assert_eq!(peer["depends"][0]["when_empty"], json!("any"));
    assert_eq!(plain, J::Null, "a field without a source");
    assert_eq!(
        read(m.clone()).await.0["depends"][1]["values"],
        json!(["remote"])
    );
}

/// `or_empty` widens what a set parent, or a role with a line in the map, allows. It opens nothing where the parent is
/// empty or the role has no line: a target that names no value of its own is then refused like any other.
#[tokio::test]
async fn an_empty_parent_or_a_role_with_no_line_allows_nothing() {
    let Some(w) = world().await else { return };
    let m = &w.manager;
    let open = w.item(m, "theme", "open", json!({})).await; // no mode, no cycle
    let set = json!({ "department": "North", "kit_id": open, "badge_id": open });
    let (st, p) = w.person(w.site, set).await;
    assert_eq!(
        st,
        StatusCode::CREATED,
        "a set parent and a mapped role: {p}"
    );

    let r = w.person(w.site, json!({ "kit_id": open })).await;
    assert_eq!(
        refusal(&r),
        (404, "field.ref_not_found", &json!({ "field": "kit_id" })),
        "an empty parent allows no choice"
    );
    let (st, p) = w.person(w.site, json!({})).await;
    assert_eq!(st, StatusCode::CREATED, "{p}");
    let r = w
        .change(&w.coordinator, &p, json!({ "badge_id": open }))
        .await;
    assert_eq!(
        refusal(&r),
        (404, "field.ref_not_found", &json!({ "field": "badge_id" })),
        "a role with no line allows nothing"
    );
}
