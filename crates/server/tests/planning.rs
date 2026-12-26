//! Planning pack part (docs/planning-module.md step 1) over HTTP on a real database: service types, classrooms,
//! pairs (engagements) and availability through the generic records edge, the pair's end command, and the scope
//! of the seven role families (manager, coordinator, remote coordinator, referent, tutor, parent, learner).
//! Hand-listed scope probes (§6.2); every refusal is asserted after the positive case on the same data (GQ1).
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
    db: TestDb,
    tenant: TenantId,
    net: Uuid,
    site_a: Uuid,
    site_b: Uuid,
    tok: std::collections::BTreeMap<&'static str, String>,
    id: std::collections::BTreeMap<&'static str, Uuid>,
}

impl W {
    fn t(&self, who: &str) -> String {
        self.tok[who].clone()
    }
    /// A request; a record PATCH sent without a `version` goes with the version the caller reads first (these
    /// tests are about scope; `records.rs` tests the version rule). A record the caller cannot read gets version 0,
    /// which no row has: the kernel answers 404 before comparing it.
    async fn call(&self, method: &str, path: &str, who: &str, body: Option<J>) -> (StatusCode, J) {
        let body = match (method, body) {
            ("PATCH", Some(J::Object(mut o))) if !o.contains_key("version") => {
                let (st, cur) = Box::pin(self.exact("GET", path, who, None)).await;
                let v = if st == StatusCode::OK {
                    cur["version"].clone()
                } else {
                    json!(0)
                };
                o.insert("version".into(), v);
                Some(J::Object(o))
            }
            (_, other) => other,
        };
        self.exact(method, path, who, body).await
    }
    /// A request exactly as given.
    async fn exact(&self, method: &str, path: &str, who: &str, body: Option<J>) -> (StatusCode, J) {
        let b = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {}", self.t(who)));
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
    async fn create(&self, who: &str, entity: &str, body: J) -> String {
        let (st, j) = self
            .call("POST", &format!("/v1/records/{entity}"), who, Some(body))
            .await;
        assert_eq!(st, StatusCode::CREATED, "{who} creates {entity}: {j}");
        j["id"].as_str().unwrap().to_string()
    }
    /// Ids of the records `who` lists.
    async fn ids(&self, who: &str, entity: &str) -> Vec<String> {
        let (st, j) = self
            .call("GET", &format!("/v1/records/{entity}?limit=200"), who, None)
            .await;
        assert_eq!(st, StatusCode::OK, "{who} lists {entity}: {j}");
        let mut v: Vec<String> = j["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].as_str().unwrap().to_string())
            .collect();
        v.sort();
        v
    }
}

fn sorted(v: &[&String]) -> Vec<String> {
    let mut v: Vec<String> = v.iter().map(|s| s.to_string()).collect();
    v.sort();
    v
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
    let mut id = std::collections::BTreeMap::new();
    for k in [
        "manager", "coord_a", "remote", "referent", "tutor", "tutor_b", "parent", "child",
        "child_b", "other",
    ] {
        id.insert(k, Uuid::new_v4());
    }
    let members: [(&str, Uuid, &str, Vec<Uuid>); 8] = [
        ("manager", net, "manager", vec![]),
        ("coord_a", site_a, "coordinator", vec![site_a]),
        ("remote", net, "remote_coordinator", vec![]),
        ("referent", site_a, "referent", vec![]),
        ("tutor", site_a, "tutor", vec![]),
        ("tutor_b", site_b, "tutor", vec![]),
        ("parent", site_a, "parent", vec![]),
        ("child", site_a, "learner", vec![]),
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
    // Another tenant's manager: everything of this tenant is "not found" for them.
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
        kernel: Arc::new(db.kernel(clock.clone()).with_manifest(man)),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        test_clock,
        edge: Default::default(),
    });
    let mut tok = std::collections::BTreeMap::new();
    for (who, ..) in &members {
        tok.insert(*who, s.auth.issue(tenant, ActorId(id[who]), 3600).unwrap());
    }
    tok.insert(
        "other",
        s.auth
            .issue(other_tenant, ActorId(id["other"]), 3600)
            .unwrap(),
    );
    Some(W {
        s,
        db,
        tenant,
        net,
        site_a,
        site_b,
        tok,
        id,
    })
}

/// Pairs, classrooms, availability and service types are scoped per role family; anything outside a caller's
/// view is 404 on read and on every command, exactly like a record that does not exist.
#[tokio::test]
async fn planning_records_follow_the_role_families() {
    let Some(w) = world().await else { return };
    let st_in = w
        .create(
            "manager",
            "service_type",
            json!({ "name": "Homework help", "delivery_mode": "in_person" }),
        )
        .await;
    let st_remote = w
        .create(
            "manager",
            "service_type",
            json!({ "name": "Remote mentoring", "delivery_mode": "remote", "needs_report": false }),
        )
        .await;
    // Behaviour flags are data on the row (GD8): the declared defaults apply, a create can set them.
    let (_, t) = w
        .call(
            "GET",
            &format!("/v1/records/service_type/{st_remote}"),
            "manager",
            None,
        )
        .await;
    assert_eq!(
        (t["needs_report"].clone(), t["sends_reminders"].clone()),
        (json!(false), json!(true)),
        "{t}"
    );

    let room_a = w
        .create(
            "coord_a",
            "classroom",
            json!({ "site_id": w.site_a, "name": "Room 1", "capacity": 6 }),
        )
        .await;
    let room_b = w
        .create(
            "manager",
            "classroom",
            json!({ "site_id": w.site_b, "name": "Room 9" }),
        )
        .await;
    let pair_a = w
        .create(
            "coord_a",
            "engagement",
            json!({
                "site_id": w.site_a, "title": "Maths with Ada", "service_type_id": st_in,
                "provider_id": w.id["tutor"], "beneficiary_id": w.id["child"], "referent_id": w.id["referent"],
                "starts_on": "2026-09-01", "commitment_ends_on": "2027-06-30"
            }),
        )
        .await;
    let pair_b = w
        .create(
            "remote",
            "engagement",
            json!({
                "site_id": w.site_b, "title": "Remote mentoring", "service_type_id": st_remote,
                "delivery_mode": "remote", "provider_id": w.id["tutor_b"], "beneficiary_id": w.id["child_b"],
                "starts_on": "2026-09-01"
            }),
        )
        .await;
    let avail_a = w
        .create(
            "coord_a",
            "availability",
            json!({
                "site_id": w.site_a, "party_id": w.id["tutor"], "weekday": "wed",
                "start_minute": 840, "end_minute": 1080, "valid_from": "2026-09-01"
            }),
        )
        .await;
    let avail_b = w
        .create(
            "manager",
            "availability",
            json!({
                "site_id": w.site_b, "party_id": w.id["tutor_b"], "weekday": "mon",
                "start_minute": 600, "end_minute": 720, "valid_from": "2026-09-01"
            }),
        )
        .await;

    // Who sees which pair: the positive case of every role first.
    let expect: [(&str, Vec<&String>); 8] = [
        ("manager", vec![&pair_a, &pair_b]),
        ("coord_a", vec![&pair_a]),
        ("remote", vec![&pair_b]),
        ("referent", vec![&pair_a]),
        ("tutor", vec![&pair_a]),
        ("tutor_b", vec![&pair_b]),
        ("parent", vec![&pair_a]),
        ("child", vec![&pair_a]),
    ];
    for (who, want) in &expect {
        assert_eq!(
            w.ids(who, "engagement").await,
            sorted(want),
            "{who} lists pairs"
        );
    }
    assert_eq!(w.ids("coord_a", "classroom").await, sorted(&[&room_a]));
    assert_eq!(
        w.ids("manager", "classroom").await,
        sorted(&[&room_a, &room_b])
    );
    assert_eq!(w.ids("tutor", "availability").await, sorted(&[&avail_a]));
    assert_eq!(w.ids("coord_a", "availability").await, sorted(&[&avail_a]));
    assert_eq!(
        w.ids("remote", "availability").await,
        sorted(&[&avail_a, &avail_b])
    );
    // Service types are reference data every member reads.
    for who in ["tutor", "parent", "child", "referent"] {
        assert_eq!(
            w.ids(who, "service_type").await,
            sorted(&[&st_in, &st_remote]),
            "{who}"
        );
    }

    // Outside the view: 404 on get and on every command, for each role family (pair_b is remote, at site B).
    let foreign: [(&str, &str, &String); 9] = [
        ("coord_a", "engagement", &pair_b),
        ("remote", "engagement", &pair_a),
        ("referent", "engagement", &pair_b),
        ("tutor", "engagement", &pair_b),
        ("parent", "engagement", &pair_b),
        ("child", "engagement", &pair_b),
        ("coord_a", "classroom", &room_b),
        ("coord_a", "availability", &avail_b),
        ("tutor", "availability", &avail_b),
    ];
    for (who, entity, rec) in &foreign {
        let (st, j) = w
            .call("GET", &format!("/v1/records/{entity}/{rec}"), who, None)
            .await;
        assert_eq!(
            st,
            StatusCode::NOT_FOUND,
            "{who} reads a foreign {entity}: {j}"
        );
    }
    for (who, path, body) in [
        (
            "coord_a",
            format!("/v1/records/engagement/{pair_b}/pause"),
            json!({}),
        ),
        (
            "coord_a",
            format!("/v1/records/engagement/{pair_b}/end_pair"),
            json!({ "inputs": { "end_kind": "completed" } }),
        ),
        (
            "remote",
            format!("/v1/records/engagement/{pair_a}/pause"),
            json!({}),
        ),
        (
            "coord_a",
            format!("/v1/records/engagement/{pair_b}/change_referent"),
            json!({ "inputs": { "referent_id": w.id["coord_a"], "end_kind": "reassigned" } }),
        ),
        (
            "coord_a",
            format!("/v1/records/classroom/{room_b}/archive"),
            json!({}),
        ),
        (
            "tutor",
            format!("/v1/records/availability/{avail_b}/archive"),
            json!({}),
        ),
    ] {
        let (st, j) = w.call("POST", &path, who, Some(body)).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{who} POST {path}: {j}");
    }
    for (who, path, body) in [
        (
            "coord_a",
            format!("/v1/records/engagement/{pair_b}"),
            json!({ "notes": "x" }),
        ),
        (
            "coord_a",
            format!("/v1/records/classroom/{room_b}"),
            json!({ "name": "x" }),
        ),
    ] {
        let (st, j) = w.call("PATCH", &path, who, Some(body)).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{who} PATCH {path}: {j}");
    }
    // Another tenant sees nothing, even by id.
    assert!(w.ids("other", "engagement").await.is_empty());
    let (st, _) = w
        .call(
            "GET",
            &format!("/v1/records/engagement/{pair_a}"),
            "other",
            None,
        )
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // Visible but not permitted: readers do not write. The same caller's permitted write passes first.
    let (st, j) = w
        .call(
            "PATCH",
            &format!("/v1/records/availability/{avail_a}"),
            "coord_a",
            Some(json!({ "note": "after school" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    for (who, path, body) in [
        (
            "tutor",
            format!("/v1/records/engagement/{pair_a}"),
            json!({ "notes": "x" }),
        ),
        (
            "parent",
            format!("/v1/records/engagement/{pair_a}"),
            json!({ "notes": "x" }),
        ),
        (
            "referent",
            format!("/v1/records/engagement/{pair_a}"),
            json!({ "notes": "x" }),
        ),
        (
            "tutor",
            format!("/v1/records/service_type/{st_in}"),
            json!({ "name": "Renamed" }),
        ),
    ] {
        let (st, j) = w.call("PATCH", &path, who, Some(body)).await;
        assert_eq!(st, StatusCode::FORBIDDEN, "{who} PATCH {path}: {j}");
    }
    // Deny by default on create (the creates above on the same data passed): the policy's 403, checked before
    // any reference.
    for (who, entity, body, want) in [
        (
            "tutor",
            "engagement",
            json!({ "site_id": w.site_a, "title": "Self-made", "service_type_id": st_in, "provider_id": w.id["tutor"], "beneficiary_id": w.id["child"], "starts_on": "2026-09-01" }),
            StatusCode::FORBIDDEN,
        ),
        (
            "parent",
            "engagement",
            json!({ "site_id": w.site_a, "title": "Self-made", "service_type_id": st_in, "provider_id": w.id["tutor"], "beneficiary_id": w.id["child"], "starts_on": "2026-09-01" }),
            StatusCode::FORBIDDEN,
        ),
        (
            "coord_a",
            "service_type",
            json!({ "name": "Coordinator type" }),
            StatusCode::FORBIDDEN,
        ),
        (
            "tutor",
            "classroom",
            json!({ "site_id": w.site_a, "name": "Room 2" }),
            StatusCode::FORBIDDEN,
        ),
        (
            "tutor",
            "availability",
            json!({ "site_id": w.site_a, "party_id": w.id["tutor_b"], "start_minute": 600, "end_minute": 700, "valid_from": "2026-09-01" }),
            StatusCode::FORBIDDEN,
        ),
        (
            "remote",
            "engagement",
            json!({ "site_id": w.site_a, "title": "In person", "service_type_id": st_in, "provider_id": w.id["tutor"], "beneficiary_id": w.id["child"], "starts_on": "2026-09-01" }),
            StatusCode::FORBIDDEN,
        ),
    ] {
        let (st, j) = w
            .call("POST", &format!("/v1/records/{entity}"), who, Some(body))
            .await;
        assert_eq!(st, want, "{who} creates {entity}: {j}");
    }
    // A reference to a service type that does not exist is "not found", like any record outside the view.
    let (st, j) = w
        .call(
            "POST",
            "/v1/records/engagement",
            "coord_a",
            Some(json!({ "site_id": w.site_a, "title": "Ghost type", "service_type_id": Uuid::new_v4(), "provider_id": w.id["tutor"], "beneficiary_id": w.id["child"], "starts_on": "2026-09-01" })),
        )
        .await;
    assert_eq!(
        (st, j["code"].clone()),
        (StatusCode::NOT_FOUND, json!("field.ref_not_found")),
        "{j}"
    );
}

/// Ending a pair records how it ended; "other" needs a detail; an ended pair is read-only.
#[tokio::test]
async fn ending_a_pair_records_how_it_ended() {
    let Some(w) = world().await else { return };
    let st = w
        .create(
            "manager",
            "service_type",
            json!({ "name": "Homework help" }),
        )
        .await;
    let pair = w
        .create(
            "coord_a",
            "engagement",
            json!({
                "site_id": w.site_a, "title": "Maths", "service_type_id": st,
                "provider_id": w.id["tutor"], "beneficiary_id": w.id["child"], "starts_on": "2026-09-01"
            }),
        )
        .await;
    let end = format!("/v1/records/engagement/{pair}/end_pair");
    let (s, j) = w.call("POST", &end, "coord_a", Some(json!({}))).await;
    assert_eq!(
        (s, j["code"].clone()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!("command.input_required")
        ),
        "{j}"
    );
    let (s, j) = w
        .call(
            "POST",
            &end,
            "coord_a",
            Some(json!({ "inputs": { "end_kind": "other" } })),
        )
        .await;
    assert_eq!(
        (s, j["code"].clone()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!("command.input_required")
        ),
        "{j}"
    );
    let (s, j) = w
        .call(
            "POST",
            &end,
            "coord_a",
            Some(json!({ "inputs": { "end_kind": "fired" } })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{j}");
    // Pause and resume, then end with a kind from the list.
    for c in ["pause", "resume"] {
        let (s, j) = w
            .call(
                "POST",
                &format!("/v1/records/engagement/{pair}/{c}"),
                "coord_a",
                Some(json!({})),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{c}: {j}");
    }
    let (s, j) = w
        .call(
            "POST",
            &end,
            "coord_a",
            Some(json!({ "inputs": { "end_kind": "provider_left" } })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (_, r) = w
        .call(
            "GET",
            &format!("/v1/records/engagement/{pair}"),
            "coord_a",
            None,
        )
        .await;
    assert_eq!(
        (r["status"].clone(), r["end_kind"].clone()),
        (json!("ended"), json!("provider_left")),
        "{r}"
    );
    assert!(r["ended_at"].is_string(), "{r}");
    // The end kind is written by the command only, and an ended pair is read-only.
    let (s, j) = w
        .call(
            "PATCH",
            &format!("/v1/records/engagement/{pair}"),
            "coord_a",
            Some(json!({ "notes": "late note" })),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{j}");
    let (s, j) = w
        .call(
            "POST",
            &end,
            "coord_a",
            Some(json!({ "inputs": { "end_kind": "completed" } })),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{j}");
}

/// Remote coordinators act on remote sessions only (probe P3), learners see only their own sessions. The
/// sessions are written as the database owner: the planning fields are not on the session routes yet.
#[tokio::test]
async fn remote_coordinators_and_learners_see_their_sessions_only() {
    let Some(w) = world().await else { return };
    let (remote_occ, local_occ) = (Uuid::new_v4(), Uuid::new_v4());
    let starts = "now() + interval '2 days'";
    for (id, site, mode, beneficiary) in [
        (remote_occ, w.site_b, "remote", w.id["child_b"]),
        (local_occ, w.site_a, "in_person", w.id["child"]),
    ] {
        w.db.exec(&format!(
            "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, status, title, starts_at, \
             ends_at, delivery_mode) VALUES ('{}', '{id}', '{site}', '{}', '{beneficiary}', 'planned', 'Session', \
             {starts}, {starts} + interval '1 hour', '{mode}')",
            w.tenant.0, w.id["tutor"]
        ))
        .await;
    }
    let get = |id: Uuid| format!("/v1/occurrences/{id}");
    let cancel = |id: Uuid| format!("/v1/commands/occurrences/{id}/cancel");
    let reason = json!({ "inputs": { "reason": "site_closed" } });
    // Positive first: each sees its own session.
    let (s, j) = w.call("GET", &get(remote_occ), "remote", None).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (s, j) = w.call("GET", &get(local_occ), "child", None).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    // Then the other one is not found, for reading and for cancelling.
    let (s, j) = w.call("GET", &get(local_occ), "remote", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{j}");
    let (s, j) = w
        .call("POST", &cancel(local_occ), "remote", Some(reason.clone()))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{j}");
    let (s, j) = w.call("GET", &get(remote_occ), "child", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{j}");
    // A learner reads but never cancels their own session; the remote coordinator cancels a remote one.
    let (s, j) = w
        .call("POST", &cancel(local_occ), "child", Some(reason.clone()))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{j}");
    let (s, j) = w
        .call("POST", &cancel(remote_occ), "remote", Some(reason))
        .await;
    assert_eq!(s, StatusCode::OK, "{j}");
}

/// Planning step 10 (B23, P5): who may take part in a pair. The provider must hold the tutor role and the referent
/// a staff role (record rules over memberships, for every writer and every role that plans pairs); the referent
/// changes through `change_referent` only, with why the previous one stops, never to the same person.
#[tokio::test]
async fn pair_participants_are_eligible_and_the_referent_changes_by_command() {
    let Some(w) = world().await else { return };
    let st = w
        .create(
            "manager",
            "service_type",
            json!({ "name": "Homework help" }),
        )
        .await;
    let pair = |provider: Uuid, referent: Option<Uuid>| {
        json!({
            "site_id": w.site_a, "title": "Maths", "service_type_id": st, "provider_id": provider,
            "beneficiary_id": w.id["child"], "referent_id": referent, "starts_on": "2026-09-01"
        })
    };
    // Each role that plans pairs creates one with eligible people (the rule reads staff memberships for them).
    for who in ["manager", "coord_a"] {
        w.create(
            who,
            "engagement",
            pair(w.id["tutor"], Some(w.id["referent"])),
        )
        .await;
    }
    let remote = json!({
        "site_id": w.site_b, "title": "Remote", "service_type_id": st, "delivery_mode": "remote",
        "provider_id": w.id["tutor_b"], "beneficiary_id": w.id["child_b"], "referent_id": w.id["coord_a"],
        "starts_on": "2026-09-01"
    });
    w.create("remote", "engagement", remote.clone()).await;
    // A parent, a learner or a stranger as the provider, a tutor or a parent as the referent: refused for every
    // planner. A membership the planner may not see (a learner's, for the manager) refuses with 403, never a code
    // decided by a hidden row; the coordinator sees the site's memberships and gets the rule's code, and so does the
    // manager for a family's membership, which they read (owner decision, 4 Dec, G24).
    let (p422, f403) = (
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "engagement.provider_not_eligible",
        ),
        (StatusCode::FORBIDDEN, "access.forbidden"),
    );
    let r422 = (
        StatusCode::UNPROCESSABLE_ENTITY,
        "engagement.referent_not_eligible",
    );
    for (who, body, want) in [
        ("manager", pair(w.id["parent"], None), p422),
        ("coord_a", pair(w.id["parent"], None), p422),
        ("manager", pair(w.id["child"], None), f403),
        ("coord_a", pair(w.id["child"], None), p422),
        ("manager", pair(Uuid::new_v4(), None), p422),
        ("coord_a", pair(Uuid::new_v4(), None), p422),
        ("manager", pair(w.id["tutor"], Some(w.id["tutor_b"])), r422),
        ("coord_a", pair(w.id["tutor"], Some(w.id["tutor"])), r422),
        ("manager", pair(w.id["tutor"], Some(w.id["parent"])), r422),
        ("manager", pair(w.id["tutor"], Some(w.id["child"])), f403),
        ("coord_a", pair(w.id["tutor"], Some(w.id["parent"])), r422),
    ] {
        let (s, j) = w
            .call("POST", "/v1/records/engagement", who, Some(body.clone()))
            .await;
        assert_eq!(
            (s, j["code"].as_str()),
            (want.0, Some(want.1)),
            "{who} {body}: {j}"
        );
    }
    let mut bad = remote.clone();
    bad["provider_id"] = json!(Uuid::new_v4());
    let (s, j) = w
        .call("POST", "/v1/records/engagement", "remote", Some(bad))
        .await;
    assert_eq!(
        (s, j["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("engagement.provider_not_eligible")
        ),
        "{j}"
    );

    // The referent changes by command only, with a reason; to a staff member who is not the current referent.
    let id = w
        .create(
            "coord_a",
            "engagement",
            pair(w.id["tutor"], Some(w.id["referent"])),
        )
        .await;
    let path = format!("/v1/records/engagement/{id}");
    let (s, j) = w
        .call(
            "PATCH",
            &path,
            "coord_a",
            Some(json!({ "referent_id": w.id["coord_a"] })),
        )
        .await;
    assert_eq!(
        (s, j["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("field.not_updatable")
        ),
        "{j}"
    );
    let change = format!("{path}/change_referent");
    let body = |to: Uuid, kind: &str| json!({ "inputs": { "referent_id": to, "end_kind": kind } });
    for (b, st, code) in [
        (
            json!({ "inputs": { "referent_id": w.id["coord_a"] } }),
            422,
            "command.input_required",
        ),
        (
            body(w.id["coord_a"], "other"),
            422,
            "command.input_required",
        ),
        (
            body(w.id["referent"], "reassigned"),
            409,
            "engagement.same_referent",
        ),
        (
            body(w.id["tutor"], "reassigned"),
            422,
            "engagement.referent_not_eligible",
        ),
    ] {
        let (s, j) = w.call("POST", &change, "coord_a", Some(b.clone())).await;
        assert_eq!(
            (s.as_u16(), j["code"].as_str()),
            (st, Some(code)),
            "{b}: {j}"
        );
    }
    let (s, j) = w
        .call(
            "POST",
            &change,
            "coord_a",
            Some(body(w.id["coord_a"], "workload")),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (_, now) = w.call("GET", &path, "coord_a", None).await;
    assert_eq!(
        (now["referent_id"].clone(), now["status"].clone()),
        (json!(w.id["coord_a"]), json!("active"))
    );
    let trail: Vec<String> =
        w.db.trail(w.tenant, uuid_of(&id))
            .await
            .into_iter()
            .map(|t| t.0)
            .collect();
    assert!(trail.contains(&"change_referent".to_string()), "{trail:?}");
}

fn uuid_of(s: &str) -> Uuid {
    Uuid::parse_str(s).unwrap()
}

/// Review F1: eligibility is checked when the person is set, not on every later write. Once the pair's tutor
/// has lost the tutor role (their membership changes: allowed, no pair is re-checked), the pair is still paused,
/// edited and ended with `provider_left`; a new pair with that person is refused.
#[tokio::test]
async fn a_pair_outlives_its_tutors_role() {
    let Some(w) = world().await else { return };
    let st = w
        .create(
            "manager",
            "service_type",
            json!({ "name": "Homework help" }),
        )
        .await;
    let body = json!({
        "site_id": w.site_a, "title": "Maths", "service_type_id": st, "provider_id": w.id["tutor"],
        "beneficiary_id": w.id["child"], "referent_id": w.id["referent"], "starts_on": "2026-09-01"
    });
    let pair = w.create("coord_a", "engagement", body.clone()).await;
    // The tutor's and the referent's memberships change role, through the kernel as the coordinator.
    let coord = kernel_api::RequestCtx::user(w.tenant, kernel_api::ActorId(w.id["coord_a"]));
    for who in ["tutor", "referent"] {
        let q = kernel_api::ListQuery::default().filter(
            "actor_id",
            kernel_api::Op::Eq,
            kernel_api::Value::Uuid(w.id[who]),
        );
        let rows = kernel_api::Records::list(&*w.s.kernel, &coord, "memberships", q)
            .await
            .unwrap();
        assert_eq!(rows.len(), 1, "{who}: {rows:?}");
        let id = match rows[0].get("id") {
            Some(kernel_api::Value::Uuid(u)) => *u,
            other => panic!("{other:?}"),
        };
        let patch = kernel_api::Record::from([
            (
                "role".to_string(),
                kernel_api::Value::Text("learner".into()),
            ),
            ("version".to_string(), rows[0]["version"].clone()),
        ]);
        kernel_api::Records::update(
            &*w.s.kernel,
            &coord,
            "memberships",
            kernel_api::RecordId(id),
            patch,
        )
        .await
        .unwrap_or_else(|e| panic!("{who}'s membership changes role: {e:?}"));
    }
    let path = format!("/v1/records/engagement/{pair}");
    let (s, j) = w
        .call(
            "PATCH",
            &path,
            "coord_a",
            Some(json!({ "notes": "the tutor has left" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "notes after the tutor left: {j}");
    for (cmd, b) in [
        ("pause", json!({})),
        ("resume", json!({})),
        (
            "end_pair",
            json!({ "inputs": { "end_kind": "provider_left" } }),
        ),
    ] {
        let (s, j) = w
            .call("POST", &format!("{path}/{cmd}"), "coord_a", Some(b))
            .await;
        assert_eq!(s, StatusCode::OK, "{cmd} after the tutor left: {j}");
    }
    // A new pair names a person who no longer holds the role: refused when the person is set.
    let (s, j) = w
        .call("POST", "/v1/records/engagement", "coord_a", Some(body))
        .await;
    assert_eq!(
        (s, j["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("engagement.provider_not_eligible")
        ),
        "{j}"
    );
}

/// A session of a pair, `at` from now, written as the database owner (a past or running one has no route).
async fn session(w: &W, pair: &str, at: &str, status: &str, kind: &str) -> Uuid {
    let id = Uuid::new_v4();
    w.db.exec(&format!(
        "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, engagement_id, status, title, \
         starts_at, ends_at, kind) SELECT tenant_id, '{id}', site_id, provider_id, beneficiary_id, id, '{status}', \
         'Session', now() + interval '{at}', now() + interval '{at}' + interval '1 hour', '{kind}' \
         FROM engagements WHERE id = '{pair}'"
    ))
    .await;
    id
}

/// One field of one record, as the manager reads it.
async fn cell(w: &W, entity: &str, field: &str, id: &str) -> J {
    let (s, j) = w
        .call(
            "GET",
            &format!("/v1/records/{entity}/{id}"),
            "manager",
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{entity} {id}: {j}");
    j[field].clone()
}

async fn pair_of(w: &W, provider: &str, beneficiary: Uuid) -> String {
    let st = w
        .create(
            "manager",
            "service_type",
            json!({ "name": format!("Help {}", Uuid::new_v4()) }),
        )
        .await;
    w.create(
        "manager",
        "engagement",
        json!({
            "site_id": w.site_a, "title": "Maths", "service_type_id": st, "provider_id": w.id[provider],
            "beneficiary_id": beneficiary, "starts_on": "2026-09-01"
        }),
    )
    .await
}

async fn places(w: &W, site: Uuid, provider: &str, slots: i64, remaining: i64) -> String {
    w.create(
        "manager",
        "capacity",
        json!({ "site_id": site, "party_id": w.id[provider], "slots": slots, "remaining": remaining }),
    )
    .await
}

async fn end(w: &W, who: &str, pair: &str) -> (StatusCode, J) {
    let path = format!("/v1/records/engagement/{pair}/end_pair");
    let body = json!({ "inputs": { "end_kind": "completed" } });
    w.call("POST", &path, who, Some(body)).await
}

/// Planning T7: ending a pair finishes the job in one unit of work. The manager who ends it may change no session
/// (`manager-sees-occurrences` is read-only) and the provider's places are kept at another site: the pack's
/// principal does what follows, not the caller.
#[tokio::test]
async fn ending_a_pair_finishes_the_job_once() {
    let Some(w) = world().await else { return };
    let (tenant, manager) = (w.tenant, ActorId(w.id["manager"]));
    w.db.bootstrap_member(tenant, manager, w.site_a, "test_admin", &[])
        .await;
    let pair = pair_of(&w, "tutor", w.id["child"]).await;
    let kept_pair = pair_of(&w, "tutor", w.id["child_b"]).await;
    let ledger = places(&w, w.site_b, "tutor", 3, 1).await;
    // The follow-up manager of the tutor, of the pupil and of someone outside the pair.
    let (staff, t_ind, c_ind, o_ind) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    for (id, kind, actor, by) in [
        (staff, "staff", w.id["coord_a"], None),
        (t_ind, "tutor", w.id["tutor"], Some(staff)),
        (c_ind, "learner", w.id["child"], Some(staff)),
        (o_ind, "learner", w.id["child_b"], Some(staff)),
    ] {
        let by = by.map_or("NULL".to_string(), |b| format!("'{b}'"));
        w.db.exec(&format!(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id, managed_by) \
             VALUES ('{}', '{id}', '{}', 'Ada', 'Example', '{kind}', '{actor}', {by})",
            w.tenant.0, w.site_a
        ))
        .await;
    }
    let past = session(&w, &pair, "-7 days", "done", "tutorial").await;
    // Its stored state lags the clock: over, and under way, both still `planned`.
    let lagging = session(&w, &pair, "-2 days", "planned", "tutorial").await;
    let current = session(&w, &pair, "-10 minutes", "planned", "tutorial").await;
    let running = session(&w, &pair, "-20 minutes", "in_progress", "tutorial").await;
    let mut future = vec![];
    for at in ["3 days", "10 days", "17 days"] {
        future.push(session(&w, &pair, at, "planned", "tutorial").await);
    }
    let shared = session(&w, &pair, "4 days", "planned", "joint").await;
    let other_pairs = session(&w, &kept_pair, "5 days", "planned", "tutorial").await;

    // Nobody without the right to end it starts any of this.
    for (who, want) in [
        ("tutor", StatusCode::FORBIDDEN),
        ("parent", StatusCode::FORBIDDEN),
        ("other", StatusCode::NOT_FOUND),
    ] {
        let (s, j) = end(&w, who, &pair).await;
        assert_eq!(s, want, "{who} ends the pair: {j}");
    }
    let state = |id: Uuid| {
        let w = &w;
        async move { cell(w, "occurrence", "status", &id.to_string()).await }
    };
    assert_eq!(
        state(future[0]).await,
        "planned",
        "a refused end cancels nothing"
    );

    let (s, j) = end(&w, "manager", &pair).await;
    assert_eq!(s, StatusCode::OK, "the manager ends the pair: {j}");
    for id in &future {
        assert_eq!(
            state(*id).await,
            "cancelled",
            "a session to come outlives its pair"
        );
    }
    for (id, want, what) in [
        (past, "done", "the past session"),
        (lagging, "planned", "a past session not settled yet"),
        (current, "planned", "the session under way"),
        (running, "in_progress", "the running session"),
        (shared, "planned", "a joint session other pairs share"),
        (other_pairs, "planned", "another pair's session"),
    ] {
        assert_eq!(state(id).await, want, "the end of a pair changed {what}");
    }
    let (_, h) = w
        .call(
            "GET",
            &format!("/v1/history/occurrence/{}", future[0]),
            "coord_a",
            None,
        )
        .await;
    assert!(
        h.to_string().contains("pair_ended"),
        "the reason is on the trail: {h}"
    );
    let left = || async { cell(&w, "capacity", "remaining", &ledger).await };
    assert_eq!(left().await, 2, "the pair's place is given back");
    for (id, want, what) in [
        (t_ind, None, "the tutor"),
        (c_ind, None, "the pupil"),
        (o_ind, Some(staff.to_string()), "someone outside the pair"),
    ] {
        assert_eq!(
            cell(&w, "individual", "managed_by", &id.to_string()).await,
            json!(want),
            "the follow-up manager of {what}"
        );
    }

    // One message to each party, about the pair, none per session.
    let (s, j) = w
        .call("POST", "/test/timers/run", "manager", Some(json!({})))
        .await;
    assert_eq!((s, &j["jobs"]["dead"]), (StatusCode::OK, &json!(0)), "{j}");
    let (_, j) = w.call("GET", "/test/messages", "manager", None).await;
    let mut told: Vec<(String, String)> = j["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            (
                m["to"].as_str().unwrap().into(),
                m["template"].as_str().unwrap().into(),
            )
        })
        .collect();
    told.sort();
    let mut want: Vec<(String, String)> = ["child", "tutor"]
        .iter()
        .map(|p| (w.id[p].to_string(), "message.engagement.ended".into()))
        .collect();
    want.sort();
    assert_eq!(told, want, "each party is told once that the pair ended");

    // A second end is refused and gives nothing back twice.
    let (s, j) = end(&w, "manager", &pair).await;
    assert_eq!(s, StatusCode::CONFLICT, "{j}");
    assert_eq!(left().await, 2, "a second end freed a place again");
}

/// The places a pair's end gives back never exceed the commitment less the pairs still live: a pair made without a
/// proposal took none, so its end frees none that another pair holds. Nobody gives places back by hand, and a long
/// pair ends however many sessions it still has.
#[tokio::test]
async fn an_ended_pair_frees_no_place_another_pair_holds() {
    let Some(w) = world().await else { return };
    let matched = pair_of(&w, "tutor", w.id["child"]).await;
    let ledger = places(&w, w.site_a, "tutor", 2, 1).await;
    let direct = pair_of(&w, "tutor", w.id["child_b"]).await;
    w.db.exec(&format!(
        "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, engagement_id, status, title, \
         starts_at, ends_at) SELECT e.tenant_id, gen_random_uuid(), e.site_id, e.provider_id, e.beneficiary_id, e.id, \
         'planned', 'Session', now() + n * interval '1 day', now() + n * interval '1 day' + interval '1 hour' \
         FROM engagements e, generate_series(1, 60) n WHERE e.id = '{direct}'"
    ))
    .await;
    let release = format!("/v1/records/capacity/{ledger}/release_places");
    for who in ["manager", "coord_a", "tutor"] {
        let (s, j) = w
            .call(
                "POST",
                &release,
                who,
                Some(json!({ "inputs": { "count": 1 } })),
            )
            .await;
        assert!(
            s.is_client_error(),
            "{who} gives places back by hand: {s} {j}"
        );
    }
    let left = || async { cell(&w, "capacity", "remaining", &ledger).await };
    assert_eq!(left().await, 1, "a refused release changed the ledger");
    let (s, j) = end(&w, "coord_a", &direct).await;
    assert_eq!(s, StatusCode::OK, "a pair with sixty sessions ends: {j}");
    let open = w
        .db
        .scalar(&format!(
            "SELECT count(*) FROM occurrences WHERE engagement_id = '{direct}' AND status <> 'cancelled'"
        ))
        .await;
    assert_eq!(open, 0, "sessions left on an ended pair");
    assert_eq!(
        left().await,
        1,
        "the end of one pair freed the place another holds"
    );
    let (s, j) = end(&w, "coord_a", &matched).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(left().await, 2, "the last pair gives its place back");
}

/// An agency without matching has no ledger: its pairs still end, and the ledger it kept is left alone.
#[tokio::test]
async fn a_pair_ends_without_the_matching_module() {
    let Some(w) = world().await else { return };
    let pair = pair_of(&w, "tutor", w.id["child"]).await;
    let ledger = places(&w, w.site_a, "tutor", 2, 1).await;
    let to_come = session(&w, &pair, "3 days", "planned", "tutorial").await;
    // Module switches are a tenant-wide administrator's.
    let admin = ActorId(Uuid::new_v4());
    w.db.bootstrap_member(w.tenant, admin, w.net, "coordinator", &[w.net])
        .await;
    let admin = kernel_api::RequestCtx::user(w.tenant, admin);
    w.s.kernel
        .set_tenant_setting(&admin, "modules.enabled", json!(["scheduling"]))
        .await
        .unwrap();
    let (s, j) = end(&w, "manager", &pair).await;
    assert_eq!(s, StatusCode::OK, "a pair ends with matching off: {j}");
    assert_eq!(
        cell(&w, "occurrence", "status", &to_come.to_string()).await,
        "cancelled"
    );
    // The ledger is not served while its module is off: read as the database owner.
    let left =
        w.db.scalar(&format!(
            "SELECT remaining FROM capacities WHERE id = '{ledger}'"
        ))
        .await;
    assert_eq!(left, 1, "the ledger of a module that is off was written");
}

/// k-access-end: a pair's eligibility reads live memberships only. Once the tutor's role has ended they are no
/// tutor for a new pair.
#[tokio::test]
async fn a_tutor_whose_role_ended_is_not_eligible_for_a_pair() {
    let Some(w) = world().await else { return };
    let st = w
        .create("manager", "service_type", json!({ "name": "Reading" }))
        .await;
    let pair = |provider: Uuid| {
        json!({
            "site_id": w.site_a, "title": "French", "service_type_id": st, "provider_id": provider,
            "beneficiary_id": w.id["child"], "starts_on": "2026-09-01"
        })
    };
    w.db.exec(&format!(
        "UPDATE memberships SET ends_at = '2000-01-01T00:00:00Z' WHERE tenant_id = '{}' AND actor_id = '{}'",
        w.tenant.0, w.id["tutor"]
    ))
    .await;
    let (s, j) = w
        .call(
            "POST",
            "/v1/records/engagement",
            "coord_a",
            Some(pair(w.id["tutor"])),
        )
        .await;
    assert_eq!(
        (s, j["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("engagement.provider_not_eligible")
        ),
        "a tutor whose role ended is not eligible: {j}"
    );
}

/// k-pair-lifecycle: naming a pair's referent makes them the follow-up manager of its two people, in the same unit of
/// work, whoever may name one; nobody else's manager changes, and a later edit of the pair keeps one staff chose.
#[tokio::test]
async fn a_pairs_referent_becomes_the_manager_of_its_two_people() {
    let Some(w) = world().await else { return };
    let st = w
        .create(
            "manager",
            "service_type",
            json!({ "name": "Homework help" }),
        )
        .await;
    let person = async |kind: &str, who: &str, status: &str| {
        let id = Uuid::now_v7();
        w.db.exec(&format!(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id, status) \
             VALUES ('{}', '{id}', '{}', 'Ada', 'Example', '{kind}', '{}', '{status}')",
            w.tenant.0, w.site_a, w.id[who]
        ))
        .await;
        id
    };
    let (tutor, child) = (
        person("tutor", "tutor", "active").await,
        person("learner", "child", "active").await,
    );
    let gone = person("learner", "child", "archived").await;
    let outside = person("learner", "child_b", "active").await;
    // The referent's other records come first: only the staff one follows people.
    person("guardian", "referent", "active").await;
    person("staff", "referent", "archived").await;
    let referent = person("staff", "referent", "active").await;
    let coord = person("staff", "coord_a", "active").await;
    let managers = async |want: Option<Uuid>, what: &str| {
        let left = cell(&w, "individual", "managed_by", &gone.to_string()).await;
        assert_eq!(left, json!(null), "an archived record is given a manager");
        for (id, want) in [(tutor, want), (child, want), (outside, None)] {
            assert_eq!(
                cell(&w, "individual", "managed_by", &id.to_string()).await,
                json!(want),
                "{what}"
            );
        }
    };
    let pair = |referent: Option<&str>| {
        json!({
            "title": "Maths", "service_type_id": st, "delivery_mode": "remote", "provider_id": w.id["tutor"],
            "beneficiary_id": w.id["child"], "referent_id": referent.map(|r| w.id[r]), "starts_on": "2026-09-01"
        })
    };
    w.create("remote", "engagement", pair(None)).await;
    managers(None, "a pair with no referent names a manager").await;

    // A remote coordinator plans pairs and changes no person's record.
    let id = w
        .create("remote", "engagement", pair(Some("referent")))
        .await;
    managers(Some(referent), "the referent follows the two people").await;

    let path = format!("/v1/records/engagement/{id}");
    let change =
        |to: &str| json!({ "inputs": { "referent_id": w.id[to], "end_kind": "reassigned" } });
    let (s, j) = w
        .call(
            "POST",
            &format!("{path}/change_referent"),
            "remote",
            Some(change("coord_a")),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    managers(Some(coord), "the new referent follows the two people").await;

    // Staff name another manager by hand: an edit that leaves the referent alone leaves them.
    w.db.exec(&format!(
        "UPDATE individuals SET managed_by = '{referent}' WHERE id IN ('{tutor}', '{child}')"
    ))
    .await;
    let (_, now) = w.call("GET", &path, "remote", None).await;
    let edit = json!({ "notes": "x", "version": now["version"] });
    let (s, j) = w.call("PATCH", &path, "remote", Some(edit)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    managers(Some(referent), "an edit of the notes names a manager").await;

    // A referent with no staff record: the pair is planned all the same.
    let (s, j) = w
        .call(
            "POST",
            "/v1/records/engagement",
            "remote",
            Some(pair(Some("manager"))),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{j}");
    managers(
        Some(referent),
        "a referent with no record takes the manager away",
    )
    .await;
}

/// k-pair-lifecycle: which pairs a coordinator reads is the agency's: every pair of their sites (as before), or those they
/// are the referent of; and none of a service type it keeps from them. The same pairs on every path, and the others change
/// under nobody's hand; managers read them all, and coordinators still plan any pair of their sites.
#[tokio::test]
async fn a_coordinator_reads_the_pairs_the_agency_leaves_them() {
    let Some(w) = world().await else { return };
    let set = async |key: &str, v: J| {
        w.db.exec(&format!(
            "DELETE FROM config_values WHERE tenant_id = '{t}' AND key = '{key}';
             INSERT INTO config_values (tenant_id, id, key, value) VALUES ('{t}', '{}', '{key}', '{v}')",
            Uuid::now_v7(),
            t = w.tenant.0
        ))
        .await;
    };
    let mut types = vec![];
    for name in ["Homework help", "Mentoring"] {
        types.push(
            w.create("manager", "service_type", json!({ "name": name }))
                .await,
        );
    }
    let pair = |st: usize, referent: Option<&str>| {
        json!({
            "site_id": w.site_a, "title": "Maths", "service_type_id": types[st], "provider_id": w.id["tutor"],
            "beneficiary_id": w.id["child"], "referent_id": referent.map(|r| w.id[r]), "starts_on": "2026-09-01"
        })
    };
    let mine = w
        .create("manager", "engagement", pair(0, Some("coord_a")))
        .await;
    let others = w
        .create("manager", "engagement", pair(0, Some("referent")))
        .await;
    let nobodys = w.create("manager", "engagement", pair(0, None)).await;
    let mentoring = w
        .create("manager", "engagement", pair(1, Some("coord_a")))
        .await;
    let all = [&mine, &others, &nobodys, &mentoring];
    let reads = async |who: &str, want: &[&String], why: &str| {
        let base = "/v1/records/engagement";
        let filter = format!("f.provider_id={}", w.id["tutor"]);
        let (s, j) = w
            .call("GET", &format!("{base}?{filter}&limit=100"), who, None)
            .await;
        assert_eq!(s, StatusCode::OK, "{j}");
        let listed = j["items"].as_array().unwrap();
        for id in all {
            let seen = listed.iter().any(|x| x["id"] == json!(id));
            assert_eq!(seen, want.contains(&id), "THE LIST: {why}");
        }
        let (_, j) = w
            .call("GET", &format!("{base}/count?{filter}"), who, None)
            .await;
        assert_eq!(j["total"], json!(want.len()), "THE COUNT: {why}: {j}");
        for id in all {
            let ok = if want.contains(&id) {
                StatusCode::OK
            } else {
                StatusCode::NOT_FOUND
            };
            for path in [
                format!("{base}/{id}"),
                format!("/v1/history/engagement/{id}"),
            ] {
                let (s, j) = w.call("GET", &path, who, None).await;
                assert_eq!(s, ok, "THE RECORD: {why}: {path}: {j}");
            }
            if ok == StatusCode::NOT_FOUND {
                for command in ["pause", "end_pair"] {
                    let body = json!({ "inputs": if command == "pause" { json!({}) } else { json!({ "end_kind": "completed" }) } });
                    let (s, j) = w
                        .call("POST", &format!("{base}/{id}/{command}"), who, Some(body))
                        .await;
                    assert_eq!(s, ok, "A CHANGE: {why}: {command}: {j}");
                }
            }
        }
    };
    reads("coord_a", &all, "before the agency says otherwise").await;

    set("access.read_scopes", json!([])).await;
    reads(
        "coord_a",
        &[&mine, &mentoring],
        "only those they are the referent of",
    )
    .await;
    reads("manager", &all, "a manager").await;
    let (s, j) = w
        .call(
            "POST",
            "/v1/records/engagement",
            "coord_a",
            Some(pair(0, Some("coord_a"))),
        )
        .await;
    assert_eq!(
        s,
        StatusCode::CREATED,
        "a coordinator plans a pair of their site: {j}"
    );
    let own = j["id"].as_str().unwrap().to_string();
    // Handing that pair to somebody else would take it out of their reach: the manager's, and the row says so.
    let path = format!("/v1/records/engagement/{own}");
    let offered = async |who: &str| {
        let (_, j) = w.call("GET", &path, who, None).await;
        assert_eq!(j["_can"]["pause"], json!(true), "{j}");
        j["_can"]["change_referent"].clone()
    };
    let hand = async |who: &str, to: &str| {
        let body = json!({ "inputs": { "referent_id": w.id[to], "end_kind": "reassigned" } });
        let change = format!("{path}/change_referent");
        w.call("POST", &change, who, Some(body)).await
    };
    assert_eq!(
        offered("coord_a").await,
        json!(false),
        "A BUTTON THAT FAILS"
    );
    let (s, j) = hand("coord_a", "referent").await;
    assert_eq!(s, StatusCode::FORBIDDEN, "OUT OF THEIR OWN REACH: {j}");
    assert_eq!(offered("manager").await, json!(true), "a manager");
    set("access.read_scopes", json!(["coordinator:site_pairs"])).await;
    assert_eq!(offered("coord_a").await, json!(true), "every pair read");
    let (s, j) = hand("coord_a", "referent").await;
    assert_eq!(s, StatusCode::OK, "handed over: {j}");
    set("access.read_scopes", json!([])).await;
    w.db.exec(&format!("DELETE FROM engagements WHERE id = '{own}'"))
        .await;

    set(
        "access.hidden_types",
        json!([format!("coordinator:{}", types[1])]),
    )
    .await;
    reads("coord_a", &[&mine], "a type kept from them").await;
    // The list that lets them read the pairs they follow at any site opens no type kept from them.
    let followed = json!(["coordinator:site", "coordinator:managed"]);
    set("people.read_scopes", followed).await;
    reads("coord_a", &[&mine], "a type kept from who follows it").await;
    set("access.read_scopes", json!(["coordinator:site_pairs"])).await;
    reads(
        "coord_a",
        &[&mine, &others, &nobodys],
        "a type kept from them, every other pair read",
    )
    .await;
    reads("manager", &all, "a manager").await;
}
