//! A scope belongs to its role (the role-scoped principal) over HTTP on a real database. A user who is coordinator
//! of one site and holds a wider membership of another role (manager, remote coordinator, referent, tutor, parent,
//! each seated at the network with the network as its scope) must see and write exactly what the two memberships
//! give on their own, side by side: the coordinator's powers stay inside the coordinator's own scope. Single
//! memberships behave as before: a site coordinator sees their site, a network coordinator the whole network.
//! Every refusal is asserted after the positive case on the same data (GQ1).
#![cfg(feature = "testkit")]

use std::collections::{BTreeMap, BTreeSet};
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

/// The other roles a narrow coordinator may also hold, each seated at the network with the network as its scope.
const OTHER_ROLES: [&str; 5] = [
    "manager",
    "remote_coordinator",
    "referent",
    "tutor",
    "parent",
];

/// Entities with a coordinator policy that pairs the role with its scope, plus org units (the org reach), listed by
/// every caller. Memberships are not on the records edge; the kernel probes cover them.
const LISTED: [&str; 6] = [
    "learner",
    "cohort",
    "classroom",
    "availability",
    "engagement",
    "org_unit",
];

struct W {
    s: Shared,
    _db: TestDb,
    net: Uuid,
    site_a: Uuid,
    site_b: Uuid,
    tok: BTreeMap<String, String>,
    id: BTreeMap<String, Uuid>,
}

impl W {
    async fn exact(&self, method: &str, path: &str, who: &str, body: Option<J>) -> (StatusCode, J) {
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
    /// A PATCH with the version the caller reads first (0, which no row has, when it cannot read the record).
    async fn patch(
        &self,
        path: &str,
        who: &str,
        mut body: serde_json::Map<String, J>,
    ) -> StatusCode {
        let (st, cur) = self.exact("GET", path, who, None).await;
        let v = if st == StatusCode::OK {
            cur["version"].clone()
        } else {
            json!(0)
        };
        body.insert("version".into(), v);
        self.exact("PATCH", path, who, Some(J::Object(body)))
            .await
            .0
    }
    async fn create(&self, who: &str, entity: &str, body: J) -> String {
        let (st, j) = self
            .exact("POST", &format!("/v1/records/{entity}"), who, Some(body))
            .await;
        assert_eq!(st, StatusCode::CREATED, "{who} creates {entity}: {j}");
        j["id"].as_str().unwrap().to_string()
    }
    /// Ids of the records `who` lists.
    async fn ids(&self, who: &str, entity: &str) -> BTreeSet<String> {
        let (st, j) = self
            .exact("GET", &format!("/v1/records/{entity}?limit=200"), who, None)
            .await;
        assert_eq!(st, StatusCode::OK, "{who} lists {entity}: {j}");
        j["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].as_str().unwrap().to_string())
            .collect()
    }
}

/// One membership: (org unit, role, scope).
type Seat = (Uuid, &'static str, Vec<Uuid>);

fn mixed(role: &str) -> String {
    format!("coord_a+{role}")
}

fn only(role: &str) -> String {
    format!("only_{role}")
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
    // (who, [(unit, role, scope)]): one row per membership.
    let mut seats: Vec<(String, Vec<Seat>)> = vec![
        ("seeder".into(), vec![(net, "manager", vec![])]),
        (
            "coord_a".into(),
            vec![(site_a, "coordinator", vec![site_a])],
        ),
        ("coord_net".into(), vec![(net, "coordinator", vec![net])]),
        ("tutor_a".into(), vec![(site_a, "tutor", vec![])]),
        ("tutor_b".into(), vec![(site_b, "tutor", vec![])]),
        ("child_a".into(), vec![(site_a, "learner", vec![])]),
        ("parent_a".into(), vec![(site_a, "parent", vec![])]),
        ("parent_b".into(), vec![(site_b, "parent", vec![])]),
        (
            "parent_staff".into(),
            vec![(site_a, "parent", vec![]), (site_b, "tutor", vec![])],
        ),
        // Seated as a remote coordinator at site A, to be invited.
        (
            "remote_person".into(),
            vec![(site_a, "remote_coordinator", vec![])],
        ),
    ];
    for role in OTHER_ROLES {
        seats.push((only(role), vec![(net, role, vec![net])]));
        seats.push((
            mixed(role),
            vec![
                (site_a, "coordinator", vec![site_a]),
                (net, role, vec![net]),
            ],
        ));
    }
    let mut id = BTreeMap::new();
    for (who, rows) in &seats {
        let actor = Uuid::new_v4();
        id.insert(who.clone(), actor);
        for (unit, role, scope) in rows {
            db.bootstrap_member(tenant, ActorId(actor), *unit, role, scope)
                .await;
        }
    }
    id.insert("child_b".into(), Uuid::new_v4());
    // Children per membership: each parent's own child; the parent who is also a tutor has the tutor membership
    // list the other child (children belong to their role: that makes them nobody's child as a parent).
    for (who, role, child) in [
        ("parent_a", "parent", "child_a"),
        ("parent_b", "parent", "child_b"),
        ("parent_staff", "parent", "child_a"),
        ("parent_staff", "tutor", "child_b"),
    ] {
        db.exec(&format!(
            "UPDATE memberships SET children = '[\"{}\"]' WHERE tenant_id = '{}' AND actor_id = '{}' AND role = '{role}'",
            id[child], tenant.0, id[who]
        ))
        .await;
    }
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
    let mut tok = BTreeMap::new();
    for (who, _) in &seats {
        tok.insert(
            who.clone(),
            s.auth.issue(tenant, ActorId(id[who]), 3600).unwrap(),
        );
    }
    Some(W {
        s,
        _db: db,
        net,
        site_a,
        site_b,
        tok,
        id,
    })
}

/// One record of each scoped entity at `site`, created by the manager.
async fn records_at(
    w: &W,
    site: Uuid,
    tutor: &str,
    child: &str,
    st: &str,
) -> BTreeMap<&'static str, String> {
    let mut out = BTreeMap::new();
    out.insert(
        "learner",
        w.create(
            "seeder",
            "learner",
            json!({ "site_id": site, "first_name": "Ada", "last_name": "Lovelace", "level": "high" }),
        )
        .await,
    );
    out.insert(
        "cohort",
        w.create(
            "seeder",
            "cohort",
            json!({ "site_id": site, "name": "Group 1" }),
        )
        .await,
    );
    out.insert(
        "classroom",
        w.create(
            "seeder",
            "classroom",
            json!({ "site_id": site, "name": "Room 1" }),
        )
        .await,
    );
    out.insert(
        "availability",
        w.create(
            "seeder",
            "availability",
            json!({
                "site_id": site, "party_id": w.id[tutor], "weekday": "wed",
                "start_minute": 840, "end_minute": 1080, "valid_from": "2026-09-01"
            }),
        )
        .await,
    );
    out.insert(
        "engagement",
        w.create(
            "seeder",
            "engagement",
            json!({
                "site_id": site, "title": "Maths", "service_type_id": st,
                "provider_id": w.id[tutor], "beneficiary_id": w.id[child], "starts_on": "2026-09-01"
            }),
        )
        .await,
    );
    out
}

/// Reading: a narrow coordinator with a wider membership of another role lists, per entity, exactly the union of
/// what the coordinator membership and the other membership list on their own; the site B records stay out unless
/// the other role sees them by itself. The single memberships first: they are the positive cases.
#[tokio::test]
async fn a_narrow_coordinator_with_a_wider_role_reads_only_the_union_of_both() {
    let Some(w) = world().await else { return };
    let st = w
        .create(
            "seeder",
            "service_type",
            json!({ "name": "Homework help", "delivery_mode": "in_person" }),
        )
        .await;
    let a = records_at(&w, w.site_a, "tutor_a", "child_a", &st).await;
    let b = records_at(&w, w.site_b, "tutor_b", "child_b", &st).await;

    // Single memberships as before: the site coordinator sees site A's records, the network coordinator both.
    for (entity, rec_a) in &a {
        let rec_b = &b[entity];
        let site = w.ids("coord_a", entity).await;
        assert!(site.contains(rec_a), "coord_a sees their {entity}");
        assert!(
            !site.contains(rec_b),
            "coord_a does not see site B's {entity}"
        );
        let whole = w.ids("coord_net", entity).await;
        assert!(
            whole.contains(rec_a) && whole.contains(rec_b),
            "coord_net sees both {entity}"
        );
    }
    let units = w.ids("coord_a", "org_unit").await;
    assert_eq!(
        units,
        BTreeSet::from([w.site_a.to_string()]),
        "coord_a's org reach"
    );
    assert_eq!(
        w.ids("coord_net", "org_unit").await,
        BTreeSet::from([w.net, w.site_a, w.site_b].map(|u| u.to_string())),
        "coord_net's org reach"
    );

    let mut checked = 0;
    for role in OTHER_ROLES {
        for entity in LISTED {
            let coord = w.ids("coord_a", entity).await;
            let other = w.ids(&only(role), entity).await;
            let both = w.ids(&mixed(role), entity).await;
            let want: BTreeSet<String> = coord.union(&other).cloned().collect();
            assert_eq!(
                both, want,
                "coordinator of site A + {role} of the network lists {entity}: the union of each membership alone"
            );
            if let Some(rec_b) = b.get(entity)
                && !other.contains(rec_b)
            {
                assert!(!both.contains(rec_b), "{role}: site B's {entity} stays out");
                checked += 1;
            }
        }
    }
    assert!(
        checked >= 15,
        "site B records out of reach were probed ({checked})"
    );
}

/// Writing: where the other role alone cannot read or change a site B record, the narrow coordinator holding it
/// cannot either (404 on read and on update, a create at site B refused), while the same caller writes at site A.
#[tokio::test]
async fn a_narrow_coordinator_with_a_wider_role_writes_only_in_the_coordinator_scope() {
    let Some(w) = world().await else { return };
    let room_b = w
        .create(
            "seeder",
            "classroom",
            json!({ "site_id": w.site_b, "name": "Room 9" }),
        )
        .await;
    let cohort_b = w
        .create(
            "seeder",
            "cohort",
            json!({ "site_id": w.site_b, "name": "Group 9" }),
        )
        .await;
    let mut checked = 0;
    for role in OTHER_ROLES {
        let who = mixed(role);
        // Positive case on the same data: the coordinator membership writes at site A.
        let room_a = w
            .create(
                &who,
                "classroom",
                json!({ "site_id": w.site_a, "name": "Room 1" }),
            )
            .await;
        assert_eq!(
            w.patch(
                &format!("/v1/records/classroom/{room_a}"),
                &who,
                serde_json::Map::from_iter([("name".into(), json!("Room 2"))])
            )
            .await,
            StatusCode::OK,
            "{who} edits a site A classroom"
        );
        for (entity, rec) in [("classroom", &room_b), ("cohort", &cohort_b)] {
            let path = format!("/v1/records/{entity}/{rec}");
            let (alone, _) = w.exact("GET", &path, &only(role), None).await;
            if alone != StatusCode::NOT_FOUND {
                continue;
            }
            let (st, j) = w.exact("GET", &path, &who, None).await;
            assert_eq!(
                st,
                StatusCode::NOT_FOUND,
                "{who} reads site B's {entity}: {j}"
            );
            let st = w
                .patch(
                    &path,
                    &who,
                    serde_json::Map::from_iter([("name".into(), json!("Taken"))]),
                )
                .await;
            assert_eq!(st, StatusCode::NOT_FOUND, "{who} edits site B's {entity}");
            checked += 1;
        }
        // A create at site B: refused whenever the other role alone may not create there.
        let body = json!({ "site_id": w.site_b, "name": "Room 5" });
        let (alone, _) = w
            .exact(
                "POST",
                "/v1/records/classroom",
                &only(role),
                Some(json!({ "site_id": w.site_b, "name": "Room 6" })),
            )
            .await;
        if alone != StatusCode::CREATED {
            let (st, j) = w
                .exact("POST", "/v1/records/classroom", &who, Some(body))
                .await;
            // Site B is in the caller's org reach only through the other role (a remote coordinator reads every
            // unit): then the classroom policy refuses (403); else the reference to site B is not found (404).
            let reach = w.ids(&only(role), "org_unit").await;
            let want = if reach.contains(&w.site_b.to_string()) {
                (StatusCode::FORBIDDEN, Some("access.forbidden"))
            } else {
                (StatusCode::NOT_FOUND, Some("field.ref_not_found"))
            };
            assert_eq!(
                (st, j["code"].as_str()),
                want,
                "{who} creates a classroom at site B: {j}"
            );
            checked += 1;
        }
    }
    assert!(checked >= 10, "out-of-scope writes were probed ({checked})");
}

/// Children belong to their role (rsp-2): a parent who also holds a tutor membership listing another child sees
/// exactly what the parent membership alone gives, never the listed child's pairs. Each child's parent sees their
/// child's pair first.
#[tokio::test]
async fn a_parent_with_a_staff_membership_listing_a_child_reads_only_their_own_child() {
    let Some(w) = world().await else { return };
    let st = w
        .create(
            "seeder",
            "service_type",
            json!({ "name": "Homework help", "delivery_mode": "in_person" }),
        )
        .await;
    let a = records_at(&w, w.site_a, "tutor_a", "child_a", &st).await;
    let b = records_at(&w, w.site_b, "tutor_b", "child_b", &st).await;
    let (pair_a, pair_b) = (&a["engagement"], &b["engagement"]);
    assert_eq!(
        w.ids("parent_a", "engagement").await,
        BTreeSet::from([pair_a.clone()]),
        "child_a's parent"
    );
    assert_eq!(
        w.ids("parent_b", "engagement").await,
        BTreeSet::from([pair_b.clone()]),
        "child_b's parent"
    );
    assert_eq!(
        w.ids("parent_staff", "engagement").await,
        BTreeSet::from([pair_a.clone()]),
        "a parent who is also a tutor listing child_b lists pairs"
    );
    let (st, j) = w
        .exact(
            "GET",
            &format!("/v1/records/engagement/{pair_b}"),
            "parent_staff",
            None,
        )
        .await;
    assert_eq!(
        st,
        StatusCode::NOT_FOUND,
        "parent_staff reads child_b's pair: {j}"
    );
}

/// A role not limited to a unit is handed out tenant-wide only: the network coordinator invites a person seated as
/// remote coordinator at site A; the site A coordinator, though ranked above a remote coordinator, cannot.
#[tokio::test]
async fn a_site_coordinator_cannot_invite_a_remote_coordinator() {
    let Some(w) = world().await else { return };
    let body = || json!({ "org_unit_id": w.site_a, "actor_id": w.id["remote_person"], "email": "remote@example.test" });
    let (st, j) = w
        .exact("POST", "/v1/records/invitation", "coord_net", Some(body()))
        .await;
    assert_eq!(st, StatusCode::CREATED, "coord_net invites: {j}");
    let (st, j) = w
        .exact("POST", "/v1/records/invitation", "coord_a", Some(body()))
        .await;
    assert_eq!(
        j["code"].as_str(),
        Some("identity.invitee_out_of_scope"),
        "coord_a invites a remote coordinator: {st} {j}"
    );
}
