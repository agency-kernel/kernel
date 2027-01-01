//! Memberships on the generic records edge (`packs/tutoring/blueprints/membership.yaml`, D4) over HTTP on a real
//! database: role pills and admin tabs read them, and adding a collaborator is a membership (the role) and then an
//! invitation for the same person. Probes: a member reads their own memberships only, a coordinator those of their
//! scope, a manager staff and family ones (no learner's), another agency none; a writer grants only a role at or below one of
//! theirs, in units they manage (kernel `reach`), a tutor grants nothing, a manager never a family role; nobody
//! changes a membership through the edge. Every refusal follows the positive case on the same data, and leaves no row.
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

/// `coord_a` manages site A, `coord_b` site B, `manager` runs the agency; `tutor`, `parent` (guardian of `child`) and
/// `child` are at site A; `other` manages another agency. `new1` to `new3` are people with no membership yet.
const PEOPLE: [&str; 13] = [
    "manager", "coord_a", "coord_b", "tutor", "parent", "child", "other", "new1", "new2", "new3",
    "admin", "new4", "new5",
];

struct W {
    s: Shared,
    db: TestDb,
    tenant: TenantId,
    net: Uuid,
    site_a: Uuid,
    site_b: Uuid,
    tok: BTreeMap<&'static str, String>,
    id: BTreeMap<&'static str, Uuid>,
}

async fn world() -> Option<W> {
    world_on(manifest::tutoring()).await
}

/// [`world`] on the pack `man`.
async fn world_on(man: &'static manifest::Manifest) -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site_a, site_b) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_org(
        tenant,
        &[(net, None), (site_a, Some(net)), (site_b, Some(net))],
    )
    .await;
    let id: BTreeMap<&'static str, Uuid> = PEOPLE.iter().map(|k| (*k, Uuid::new_v4())).collect();
    let members: [(&str, Uuid, &str, Vec<Uuid>); 6] = [
        ("manager", net, "manager", vec![net]),
        ("coord_a", site_a, "coordinator", vec![site_a]),
        ("coord_b", site_b, "coordinator", vec![site_b]),
        ("tutor", site_a, "tutor", vec![]),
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
        net,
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

    /// The key of the person `id`, or the id itself.
    fn key(&self, id: &str) -> String {
        let of = self.id.iter().find(|(_, v)| v.to_string() == id);
        of.map_or(id, |(k, _)| *k).to_string()
    }

    /// Whose memberships `who` exports with `query`, sorted, named by their key.
    async fn exported(&self, who: &str, query: &str) -> Vec<String> {
        let req = Request::builder()
            .uri(format!(
                "/v1/records/membership/export.csv?fields=actor_id{query}"
            ))
            .header("authorization", format!("Bearer {}", self.tok[who]))
            .body(Body::empty())
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "{who} exports {query}");
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let text = String::from_utf8(bytes.to_vec()).unwrap();
        let ids = text.lines().skip(1).map(|l| self.key(l.trim_matches('"')));
        let mut out: Vec<String> = ids.collect();
        out.sort();
        out
    }

    /// Whose memberships `who` lists with `query`, sorted, named by their key.
    async fn found(&self, who: &str, query: &str) -> Vec<String> {
        let path = format!("/v1/records/membership?limit=100{query}");
        let (st, j) = self.call("GET", &path, who, None).await;
        assert_eq!(st, StatusCode::OK, "{who}: {j}");
        let key = |r: &J| self.key(r["actor_id"].as_str().unwrap());
        let mut out: Vec<String> = j["items"].as_array().unwrap().iter().map(key).collect();
        out.sort();
        out
    }

    /// `(actor, role)` of every membership `who` lists, sorted, with people named by their key.
    async fn listed(&self, who: &str) -> Vec<(String, String)> {
        let (st, j) = self
            .call("GET", "/v1/records/membership?limit=100", who, None)
            .await;
        assert_eq!(st, StatusCode::OK, "{who}: {j}");
        let name = |u: &str| {
            self.id
                .iter()
                .find(|(_, v)| v.to_string() == u)
                .map_or_else(|| u.to_string(), |(k, _)| (*k).to_string())
        };
        let mut out: Vec<(String, String)> = j["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                (
                    name(r["actor_id"].as_str().unwrap()),
                    r["role"].as_str().unwrap().to_string(),
                )
            })
            .collect();
        out.sort();
        out
    }

    /// The id of `who`'s (first) membership, as they read it themselves.
    /// `who`'s own membership (a guardian also lists their children's).
    async fn membership_of(&self, who: &str) -> String {
        let (st, j) = self.call("GET", "/v1/records/membership", who, None).await;
        assert_eq!(st, StatusCode::OK, "{who}: {j}");
        let me = self.id[who].to_string();
        j["items"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|m| m["actor_id"] == J::String(me.clone()))
            .and_then(|m| m["id"].as_str())
            .unwrap_or_else(|| panic!("{who} has no membership: {j}"))
            .to_string()
    }

    async fn grant(
        &self,
        who: &str,
        person: &str,
        unit: Uuid,
        role: &str,
        scope: &[Uuid],
    ) -> (StatusCode, J) {
        self.call(
            "POST",
            "/v1/records/membership",
            who,
            Some(json!({ "actor_id": self.id[person], "org_unit_id": unit, "role": role, "scope": scope })),
        )
        .await
    }

    async fn invite(&self, who: &str, person: &str, unit: Uuid) -> (StatusCode, J) {
        self.call(
            "POST",
            "/v1/records/invitation",
            who,
            Some(json!({ "actor_id": self.id[person], "org_unit_id": unit, "email": format!("{person}@example.test") })),
        )
        .await
    }

    async fn rows(&self, table: &str) -> i64 {
        self.db.count(self.tenant, table).await
    }
}

/// A grant: writer, person, unit, role, scope and what it attempts.
type Grant = (
    &'static str,
    &'static str,
    Uuid,
    &'static str,
    Vec<Uuid>,
    &'static str,
);

fn pairs(v: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = v
        .iter()
        .map(|(a, r)| ((*a).to_string(), (*r).to_string()))
        .collect();
    out.sort();
    out
}

/// Who reads which memberships: a member their own (role pills), a guardian their children's too (f-guardian-child,
/// which the record rule `individual.actor_not_member` reads), a coordinator every membership of the sites they
/// manage, a manager staff and family memberships of the whole agency (a family's since the owner's decision of 4 Dec,
/// G24) and no learner's, another agency none. A membership outside the caller's view reads like an unknown id.
#[tokio::test]
async fn who_reads_which_memberships() {
    let Some(w) = world().await else { return };
    assert_eq!(
        w.listed("tutor").await,
        pairs(&[("tutor", "tutor")]),
        "the tutor lists memberships beyond their own"
    );
    assert_eq!(
        w.listed("parent").await,
        pairs(&[("child", "learner"), ("parent", "parent")]),
        "a parent lists their own membership and their children's (f-guardian-child)"
    );
    assert_eq!(w.listed("child").await, pairs(&[("child", "learner")]));
    assert_eq!(
        w.listed("coord_a").await,
        pairs(&[
            ("coord_a", "coordinator"),
            ("tutor", "tutor"),
            ("parent", "parent"),
            ("child", "learner"),
        ])
    );
    assert_eq!(
        w.listed("coord_b").await,
        pairs(&[("coord_b", "coordinator")])
    );
    let manager = w.listed("manager").await;
    assert!(
        manager.contains(&("parent".to_string(), "parent".to_string())),
        "the manager does not list a family's membership: {manager:?}"
    );
    assert_eq!(
        manager,
        pairs(&[
            ("manager", "manager"),
            ("coord_a", "coordinator"),
            ("coord_b", "coordinator"),
            ("tutor", "tutor"),
            ("parent", "parent"),
        ]),
        "the manager lists a membership beyond staff and families"
    );
    assert_eq!(w.listed("other").await, pairs(&[("other", "manager")]));

    let coord_b = w.membership_of("coord_b").await;
    let (st, j) = w
        .call(
            "GET",
            &format!("/v1/records/membership/{coord_b}"),
            "coord_b",
            None,
        )
        .await;
    assert_eq!(
        (st, &j["role"]),
        (StatusCode::OK, &json!("coordinator")),
        "{j}"
    );
    let unknown = Uuid::new_v4();
    for who in ["tutor", "coord_a", "parent", "other"] {
        let h = w
            .call(
                "GET",
                &format!("/v1/records/membership/{coord_b}"),
                who,
                None,
            )
            .await;
        let u = w
            .call(
                "GET",
                &format!("/v1/records/membership/{unknown}"),
                who,
                None,
            )
            .await;
        assert_eq!(
            h.0,
            StatusCode::NOT_FOUND,
            "{who} reads coord_b's membership: {}",
            h.1
        );
        assert_eq!(
            h, u,
            "{who}: a hidden membership reads unlike an unknown id"
        );
    }
    // The manager reads a family's membership (its children list); a learner's stays hidden, like an unknown id.
    let parent = w.membership_of("parent").await;
    let (st, j) = w
        .call(
            "GET",
            &format!("/v1/records/membership/{parent}"),
            "manager",
            None,
        )
        .await;
    assert_eq!(
        (st, &j["role"]),
        (StatusCode::OK, &json!("parent")),
        "the manager does not read a family's membership: {j}"
    );
    let child = w.membership_of("child").await;
    let h = w
        .call(
            "GET",
            &format!("/v1/records/membership/{child}"),
            "manager",
            None,
        )
        .await;
    let u = w
        .call(
            "GET",
            &format!("/v1/records/membership/{unknown}"),
            "manager",
            None,
        )
        .await;
    assert_eq!(
        h.0,
        StatusCode::NOT_FOUND,
        "the manager reads a learner's membership: {}",
        h.1
    );
    assert_eq!(
        h, u,
        "manager: a hidden membership reads unlike an unknown id"
    );
}

/// Adding a collaborator: a role, then an invitation for the same person. A coordinator adds a tutor at their own
/// site, a manager a coordinator anywhere; neither grants above their own rank or outside the units they manage, a
/// tutor grants nothing, a manager no family role, another agency nothing. Refusals write nothing.
#[tokio::test]
async fn a_collaborator_gets_only_a_role_the_writer_may_grant() {
    let Some(w) = world().await else { return };
    let (a, b) = (w.site_a, w.site_b);
    // Before the role, the person cannot be invited (kernel identity: the invitee holds a membership in the unit).
    let (st, j) = w.invite("coord_a", "new1", a).await;
    assert!(st.is_client_error(), "invited before any role: {st} {j}");
    let (st, j) = w.grant("coord_a", "new1", a, "tutor", &[]).await;
    assert_eq!(
        (st, &j["role"]),
        (StatusCode::CREATED, &json!("tutor")),
        "{j}"
    );
    let (st, j) = w.invite("coord_a", "new1", a).await;
    assert_eq!(
        (st, &j["status"]),
        (StatusCode::CREATED, &json!("draft")),
        "{j}"
    );
    // The new tutor reads their role.
    assert_eq!(w.listed("new1").await, pairs(&[("new1", "tutor")]));
    // The manager adds a coordinator of site B and invites them.
    let (st, j) = w.grant("manager", "new2", b, "coordinator", &[b]).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let (st, j) = w.invite("manager", "new2", b).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");

    let (m0, i0) = (w.rows("memberships").await, w.rows("invitations").await);
    let refused: [Grant; 7] = [
        (
            "coord_a",
            "new3",
            a,
            "manager",
            vec![],
            "a coordinator grants a manager role",
        ),
        (
            "coord_a",
            "new3",
            a,
            "coordinator",
            vec![b],
            "a coordinator grants a scope they do not manage",
        ),
        (
            "coord_a",
            "new3",
            b,
            "tutor",
            vec![],
            "a coordinator grants a role at another site",
        ),
        ("tutor", "new3", a, "tutor", vec![], "a tutor grants a role"),
        (
            "parent",
            "child",
            a,
            "learner",
            vec![],
            "a parent grants a role",
        ),
        (
            "manager",
            "new3",
            a,
            "parent",
            vec![],
            "a manager grants a family role",
        ),
        (
            "manager",
            "new3",
            a,
            "system_flow",
            vec![],
            "a manager grants a role outside the declared order",
        ),
    ];
    for (who, person, unit, role, scope, what) in refused {
        let (st, j) = w.grant(who, person, unit, role, &scope).await;
        assert!(
            st == StatusCode::FORBIDDEN || st == StatusCode::NOT_FOUND,
            "{what}: {st} {j}"
        );
    }
    let (st, j) = w
        .call(
            "POST",
            "/v1/records/membership",
            "other",
            Some(json!({ "actor_id": w.id["new3"], "org_unit_id": a, "role": "tutor" })),
        )
        .await;
    assert!(
        st.is_client_error(),
        "another agency grants a role here: {st} {j}"
    );
    // Inviting someone the inviter could not have granted: coord_b invites the tutor of site A.
    let (st, j) = w.invite("coord_b", "new1", a).await;
    assert!(st.is_client_error(), "coord_b invites at site A: {st} {j}");
    assert_eq!(
        (w.rows("memberships").await, w.rows("invitations").await),
        (m0, i0),
        "a refused grant or invitation wrote a row"
    );
    let new3 =
        w.db.scalar(&format!(
            "SELECT count(*) FROM memberships WHERE actor_id = '{}'",
            w.id["new3"]
        ))
        .await;
    assert_eq!(new3, 0, "a refused grant left new3 a membership");
}

/// Nobody changes what a membership gives through the edge, not even a writer who may create it (a promotion through
/// PATCH would otherwise be a second way to grant a role).
#[tokio::test]
async fn nobody_changes_a_membership_through_the_edge() {
    let Some(w) = world().await else { return };
    let tutor = w.membership_of("tutor").await;
    let (st, j) = w
        .call(
            "GET",
            &format!("/v1/records/membership/{tutor}"),
            "coord_a",
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    for who in ["coord_a", "manager", "tutor"] {
        let (st, j) = w
            .call(
                "PATCH",
                &format!("/v1/records/membership/{tutor}"),
                who,
                Some(json!({ "version": j["version"], "role": "coordinator" })),
            )
            .await;
        assert_eq!(
            (st, &j["code"]),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                &json!("field.not_updatable")
            ),
            "{who} changes a membership through the edge: {j}"
        );
    }
    assert_eq!(w.listed("tutor").await, pairs(&[("tutor", "tutor")]));
}

/// The goal of a person for a school year (k-metrics-domain): set by whoever may grant the membership, never by its
/// holder; beside it, the sites of the membership's own units first won in the agency's school year, as the reader
/// sees them.
#[tokio::test]
async fn a_person_has_a_goal_for_the_year_and_sees_how_far_they_are() {
    let Some(w) = world().await else { return };
    let (north, below) = (w.membership_of("coord_a").await, Uuid::new_v4());
    for above in [below, w.site_a, w.net] {
        w.db.exec(&format!(
            "INSERT INTO org_closure (tenant_id, ancestor, descendant) VALUES ('{}', '{above}', '{below}')",
            w.tenant.0
        ))
        .await;
    }
    let path = format!("/v1/records/membership/{north}");
    let read = async |who: &str| w.call("GET", &path, who, None).await.1;
    let set = async |who: &str, goal: J| {
        let version = read("manager").await["version"].clone();
        let body = json!({ "version": version, "annual_goal": goal });
        w.call("PATCH", &path, who, Some(body)).await
    };
    let (st, j) = set("manager", json!(5)).await;
    assert_eq!(st, StatusCode::OK, "THE GOAL IS SET BY WHO GRANTS: {j}");
    for (who, wanted) in [
        ("coord_a", "membership.self_grant"),
        ("coord_b", "record.not_found"),
        ("tutor", "record.not_found"),
    ] {
        let (_, j) = set(who, json!(1)).await;
        assert_eq!(j["code"], json!(wanted), "{who} SETS A GOAL: {j}");
    }
    assert_eq!(read("coord_a").await["annual_goal"], json!(5));
    for bad in [json!(-1), json!(1.5), json!(1_000_001)] {
        let (st, j) = set("manager", bad.clone()).await;
        assert_eq!(st.as_u16(), 422, "A GOAL OF {bad}: {j}");
    }
    for good in [json!(0), J::Null, json!(1_000_000), json!(5)] {
        let (st, j) = set("manager", good.clone()).await;
        assert_eq!((st, &j["annual_goal"]), (StatusCode::OK, &good), "{j}");
    }

    // A school year that began thirty days ago, in the agency's own time zone.
    let t = w.tenant.0;
    w.db.exec(&format!(
        "INSERT INTO config_values (tenant_id, id, key, value)
         VALUES ('{t}', gen_random_uuid(), 'tenant.time_zone', '\"Europe/Paris\"');
         INSERT INTO site_profiles (tenant_id, id, org_unit_id, prospection_status) VALUES
           ('{t}', gen_random_uuid(), '{}', 'partner'), ('{t}', gen_random_uuid(), '{below}', 'partner'),
           ('{t}', gen_random_uuid(), '{}', 'partner');",
        w.site_a, w.site_b
    ))
    .await;
    let won = async |unit: Uuid, at: &str| {
        let at = format!(
            "(((now() AT TIME ZONE 'Europe/Paris')::date {at}) AT TIME ZONE 'Europe/Paris')"
        );
        let sql = "UPDATE site_profiles SET partner_at =";
        let one = format!("{sql} {at} WHERE org_unit_id = '{unit}'");
        w.db.exec(&one).await;
    };
    won(w.site_a, "- 30 + time '00:00:00'").await;
    won(below, "+ time '00:00:01'").await;
    won(w.site_b, "+ time '00:00:01'").await;
    let count = async |who: &str| read(who).await["partners_this_year"].clone();
    assert_eq!(count("manager").await, json!(0), "NO SCHOOL YEAR, NO COUNT");
    w.db.exec(&format!(
        "INSERT INTO periods (tenant_id, id, org_unit_id, kind, name, starts_on, ends_on, time_zone, status)
         SELECT '{t}', gen_random_uuid(), '{}', 'school_year', 'This year', d - 30, d + 300, 'Europe/Paris', 'open'
         FROM (SELECT (now() AT TIME ZONE 'Europe/Paris')::date AS d) AS x",
        w.net
    ))
    .await;
    assert_eq!(
        count("manager").await,
        json!(2),
        "ITS OWN UNITS, AND THOSE BELOW, FROM THE FIRST INSTANT OF THE YEAR"
    );
    assert_eq!(count("coord_a").await, json!(2), "their own");
    // Another person's units reach past what one reader sees: each counts the sites of their own view.
    let tutor = w.membership_of("tutor").await;
    let both = json!([w.site_a, w.site_a, w.site_b]);
    w.db.exec(&format!(
        "UPDATE memberships SET scope = '{both}' WHERE id = '{tutor}'"
    ))
    .await;
    for (who, sites) in [("manager", 3), ("coord_a", 2), ("tutor", 0)] {
        let path = format!("/v1/records/membership/{tutor}");
        let (_, j) = w.call("GET", &path, who, None).await;
        assert_eq!(
            j["partners_this_year"],
            json!(sites),
            "{who} COUNTS THE SITES THEY SEE: {j}"
        );
    }
    // The list sorts and filters by both, and says the same.
    let sorted = async |by: &str| -> Vec<J> {
        let list = format!("/v1/records/membership?sort=-{by}");
        let (st, j) = w.call("GET", &list, "manager", None).await;
        assert_eq!(st, StatusCode::OK, "SORTED BY {by}: {j}");
        let rows = j["items"].as_array().unwrap().iter();
        rows.map(|r| r[by].clone())
            .filter(|x| !x.is_null())
            .collect()
    };
    assert_eq!(sorted("partners_this_year").await, [3, 3, 2, 1, 0]);
    assert_eq!(sorted("annual_goal").await, [5]);
    let asked = async |term: J| {
        let term = term.to_string().replace('"', "%22").replace('{', "%7B");
        w.found("manager", &format!("&filter={}", term.replace('}', "%7D")))
            .await
    };
    let some = json!({ "field": "partners_this_year", "op": "range", "from": 3 });
    assert_eq!(asked(some).await, ["manager", "tutor"], "BY THE SITES WON");
    let has = json!({ "field": "annual_goal", "op": "is_not_empty" });
    assert_eq!(asked(has).await, ["coord_a"], "BY THE GOAL");
    won(w.site_a, "- 31 + time '23:59:59'").await;
    assert_eq!(count("manager").await, json!(1), "WON THE YEAR BEFORE");
    // The year ends today: its last second counts, the first of the next day does not.
    w.db.exec(&format!(
        "UPDATE periods SET ends_on = (now() AT TIME ZONE 'Europe/Paris')::date WHERE tenant_id = '{t}'"
    ))
    .await;
    won(w.site_a, "+ time '23:59:59'").await;
    assert_eq!(count("manager").await, json!(2), "THE LAST SECOND");
    won(w.site_a, "+ 1 + time '00:00:00'").await;
    assert_eq!(count("manager").await, json!(1), "WON THE YEAR AFTER");
    // The agency's own figure: the sites won, one never won left out.
    w.db.exec(&format!(
        "UPDATE site_profiles SET partner_at = NULL WHERE org_unit_id = '{}'",
        w.site_b
    ))
    .await;
    let figure = "/v1/metrics/site_profile/new_partners";
    let (_, j) = w.call("GET", figure, "manager", None).await;
    assert_eq!(j["value"], json!(2), "SITES NEVER WON: {j}");
}

/// Review of the memberships edge (M1, S1, S2): nobody grants themselves a role, whatever its rank; only a tenant-wide
/// admin makes one (a manager over the whole network may not make a network coordinator, an admin by `admin.roles`,
/// but still makes a site coordinator); children only on a guardian role; a manager grants `manager`; a member of two
/// agencies reads their own memberships in the agency they signed in to only.
#[tokio::test]
async fn escalations_through_a_grant_are_refused() {
    // The wall is met where the admin role is the coordinator, as the pack's was until 30 Dec: under the pack's own
    // value (the manager) whoever reaches a network manager's row is already a tenant-wide admin.
    let mut m = manifest::tutoring().clone();
    m.pack_config
        .insert("admin.roles".into(), json!(["coordinator"]));
    let Some(w) = world_on(Box::leak(Box::new(m))).await else {
        return;
    };
    let (net, a, b) = (w.net, w.site_a, w.site_b);
    // The tenant-wide admin (a coordinator over the network) and a member of both agencies.
    w.db.bootstrap_member(w.tenant, ActorId(w.id["admin"]), net, "coordinator", &[net])
        .await;
    w.db.bootstrap_member(w.tenant, ActorId(w.id["other"]), a, "tutor", &[])
        .await;
    let (m0, own0) = (w.rows("memberships").await, w.listed("manager").await);
    // Self-grants, within reach or not: refused, and the caller's roles are unchanged.
    for (who, unit, role, scope) in [
        ("manager", net, "coordinator", vec![net]),
        ("manager", b, "tutor", vec![]),
        ("coord_a", a, "tutor", vec![]),
        ("coord_a", a, "coordinator", vec![a]),
        ("admin", a, "tutor", vec![]),
    ] {
        let (st, j) = w.grant(who, who, unit, role, &scope).await;
        assert_eq!(
            (st, &j["code"]),
            (StatusCode::FORBIDDEN, &json!("membership.self_grant")),
            "{who} grants themselves {role}: {j}"
        );
    }
    // A unit this agency does not have (another agency's, or made up): G-PCA2-9b, `ref: org_unit` answers it as any
    // reference to a record nobody here holds (404 field.ref_not_found, hidden = unknown); it was 403
    // membership.beyond_reach. Nothing is written.
    let foreign = Uuid::new_v4();
    let (st, j) = w.grant("manager", "new4", foreign, "tutor", &[]).await;
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::NOT_FOUND, &json!("field.ref_not_found")),
        "a grant at a unit of no agency here: {j}"
    );
    let at_foreign =
        w.db.scalar(&format!(
            "SELECT count(*) FROM memberships WHERE org_unit_id = '{foreign}'"
        ))
        .await;
    assert_eq!(
        at_foreign, 0,
        "a refused grant at a unit of no agency wrote a row"
    );
    // A network coordinator is an admin: not the manager's to make, the admin's.
    let (st, j) = w.grant("manager", "new4", net, "coordinator", &[net]).await;
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::FORBIDDEN, &json!("membership.admin_grant")),
        "a manager makes a tenant-wide admin: {j}"
    );
    assert_eq!(
        w.rows("memberships").await,
        m0,
        "a refused grant wrote a row"
    );
    assert_eq!(w.listed("manager").await, own0);
    let (st, j) = w.grant("admin", "new4", net, "coordinator", &[net]).await;
    assert_eq!(
        st,
        StatusCode::CREATED,
        "the admin makes a tenant-wide admin: {j}"
    );
    // The new network admin is not linked yet: the manager cannot invite them (an address the manager controls
    // would sign in as a network admin); the admin can.
    let i0 = w.rows("invitations").await;
    let (st, j) = w.invite("manager", "new4", net).await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::FORBIDDEN,
            &json!("identity.invitee_out_of_scope")
        ),
        "a manager invites a network admin: {j}"
    );
    assert_eq!(w.rows("invitations").await, i0);
    let (st, j) = w.invite("admin", "new4", net).await;
    assert_eq!(
        st,
        StatusCode::CREATED,
        "the admin invites a network admin: {j}"
    );
    // A site coordinator stays the manager's to make (the collaborator flow), and so does a manager.
    let (st, j) = w.grant("manager", "new5", b, "coordinator", &[b]).await;
    assert_eq!(
        st,
        StatusCode::CREATED,
        "a manager makes a site coordinator: {j}"
    );
    // Redeem time: the manager invites that site coordinator (allowed), an admin then makes them a network
    // coordinator, and the redemption is refused: the invitee is judged again against its creator when redeemed.
    let (st, inv) = w.invite("manager", "new5", b).await;
    assert_eq!(
        st,
        StatusCode::CREATED,
        "a manager invites a site coordinator: {inv}"
    );
    let inv = Uuid::parse_str(inv["id"].as_str().unwrap()).unwrap();
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/records/invitation/{inv}/invite"),
            "manager",
            Some(json!({ "inputs": { "valid_hours": 24 } })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "the invitation is sent: {j}");
    let (st, j) = w.grant("admin", "new5", net, "coordinator", &[net]).await;
    assert_eq!(
        st,
        StatusCode::CREATED,
        "the admin makes them a network admin: {j}"
    );
    let redeemed =
        w.s.kernel
            .accept_invitation(
                w.tenant,
                inv,
                "https://id.example.test",
                "sub-new5",
                Some("new5@example.test"),
            )
            .await
            .map_err(|e| format!("{:?}", kernel_api::PortError::from(e)));
    assert!(
        redeemed
            .as_ref()
            .is_err_and(|e| e.contains("identity.invitee_out_of_scope")),
        "a manager's invitation redeems as a network admin: {redeemed:?}"
    );
    let (st, j) = w.grant("manager", "new3", net, "manager", &[net]).await;
    assert_eq!(st, StatusCode::CREATED, "a manager grants manager: {j}");
    // Children only on a guardian role: a tutor membership naming a child is refused, a parent one is not.
    let with_child = |role: &str| json!({ "actor_id": w.id["new1"], "org_unit_id": a, "role": role, "children": [w.id["child"]] });
    let (st, j) = w
        .call(
            "POST",
            "/v1/records/membership",
            "coord_a",
            Some(with_child("tutor")),
        )
        .await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("membership.children_role")
        ),
        "a tutor membership with children: {j}"
    );
    let (st, j) = w
        .call(
            "POST",
            "/v1/records/membership",
            "coord_a",
            Some(with_child("parent")),
        )
        .await;
    assert_eq!(
        st,
        StatusCode::CREATED,
        "a parent membership with children: {j}"
    );
    // A member of two agencies, signed in to the other one, reads only their membership there.
    assert_eq!(
        w.listed("other").await,
        pairs(&[("other", "manager")]),
        "a member reads their memberships of another agency"
    );
}

/// Review of the acting_for follow-up: an inviter acting for someone else (a delegation) never vouches for a
/// tenant-wide admin, at create and at redeem (where the creator is judged as they acted at create: the trail's
/// subject). The same admin acting for a coordinator still invites a plain staffer.
#[tokio::test]
async fn an_inviter_acting_for_someone_never_invites_a_network_admin() {
    use kernel_api::{Cause, Record, Records, RequestCtx, Value};
    let Some(w) = world().await else { return };
    let (net, a) = (w.net, w.site_a);
    // The tenant-wide admin: a manager (`admin.roles`) and a coordinator of the network.
    w.db.bootstrap_admin(w.tenant, ActorId(w.id["admin"]), net, &[net])
        .await;
    let k = &w.s.kernel;
    let admin = RequestCtx::user(w.tenant, ActorId(w.id["admin"]));
    // The admin may act for coord_a (a delegation the admin writes, within their reach).
    k.create(
        &admin,
        "delegations",
        Record::from([
            ("actor_id".into(), Value::Uuid(w.id["admin"])),
            ("subject_id".into(), Value::Uuid(w.id["coord_a"])),
            ("org_unit_id".into(), Value::Uuid(a)),
        ]),
    )
    .await
    .expect("a delegation");
    let acting = RequestCtx {
        tenant: w.tenant,
        actor: ActorId(w.id["admin"]),
        subject: ActorId(w.id["coord_a"]),
        cause: Cause::User,
    };
    // A network admin to invite (made by the admin as themselves), and a plain staffer.
    for role in ["coordinator", "manager"] {
        let (st, j) = w.grant("admin", "new4", net, role, &[net]).await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
    }
    let (st, j) = w.grant("admin", "new1", a, "tutor", &[]).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let invitation = |who: &str, unit: Uuid| {
        Record::from([
            ("actor_id".into(), Value::Uuid(w.id[who])),
            ("org_unit_id".into(), Value::Uuid(unit)),
            ("email".into(), Value::Text(format!("{who}@example.test"))),
        ])
    };
    let r = k
        .create(&acting, "invitations", invitation("new4", net))
        .await;
    assert_eq!(
        r.map(|_| ()).map_err(|e| e.reason().code),
        Err("identity.invitee_out_of_scope".to_string()),
        "an admin acting for a coordinator invites a network admin"
    );
    // A plain staffer: invited acting for the coordinator, then made a network admin before redeeming.
    let inv = k
        .create(&acting, "invitations", invitation("new1", a))
        .await
        .expect("an admin acting for a coordinator invites a tutor");
    let inv = match inv["id"] {
        Value::Uuid(u) => u,
        _ => unreachable!(),
    };
    k.command(
        &acting,
        "invitations",
        kernel_api::RecordId(inv),
        "invite",
        Record::from([("valid_hours".into(), Value::Int(24))]),
        Record::new(),
    )
    .await
    .expect("sent");
    for role in ["coordinator", "manager"] {
        let (st, j) = w.grant("admin", "new1", net, role, &[net]).await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
    }
    let redeemed = k
        .accept_invitation(
            w.tenant,
            inv,
            "https://id.example.test",
            "sub-new1",
            Some("new1@example.test"),
        )
        .await
        .map(|_| ())
        .map_err(|e| kernel_api::PortError::from(e).reason().code);
    assert_eq!(
        redeemed,
        Err("identity.invitee_out_of_scope".to_string()),
        "an invitation made acting for a coordinator redeems as a network admin"
    );
}

/// G-PCW-8: a membership row shows its person's email, phone and status. Status reads under the reader's view of the
/// person; email and phone are internal to individual and show only where the reader may `view_internal` that person.
/// The manager reads all three for the tutor; so does a remote coordinator while the agency gives them the contacts of
/// the people they read (`view_contact`), and without that the status alone; site B's coordinator reads all three by a condition on the row; site
/// A's coordinator, who may not view the tutor's individual (site
/// B), reads none.
#[tokio::test]
async fn a_membership_shows_its_person_s_contact_to_a_reader_of_their_contact_only() {
    let Some(w) = world().await else { return };
    w.db.bootstrap_member(
        w.tenant,
        ActorId(w.id["new1"]),
        w.net,
        "remote_coordinator",
        &[w.net],
    )
    .await;
    let person = |who: &str, first: &str, email: &str, status: &str| {
        format!(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id, email, phone, \
             status) VALUES ('{}', '{}', '{}', '{first}', 'B', 'staff', '{}', '{email}', '+33600000099', '{status}');",
            w.tenant.0,
            Uuid::new_v4(),
            w.site_b,
            w.id[who]
        )
    };
    w.db.exec(
        &[
            person("tutor", "Tom", "tom@example.test", "suspended"),
            // an active person: a suspended one has their access closed
            person("coord_b", "Bea", "bea@example.test", "active"),
        ]
        .concat(),
    )
    .await;
    let row = |who: &'static str, of: &'static str| {
        let w = &w;
        async move {
            let (st, j) = w
                .call("GET", "/v1/records/membership?limit=100", who, None)
                .await;
            assert_eq!(st, StatusCode::OK, "{who}: {j}");
            let of = w.id[of].to_string();
            let r = j["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["actor_id"] == json!(of))
                .unwrap_or_else(|| panic!("{who} lists no membership of {of}: {j}"))
                .clone();
            (
                r["person_email"].clone(),
                r["person_phone"].clone(),
                r["person_status"].clone(),
            )
        }
    };
    assert_eq!(
        row("manager", "tutor").await,
        (
            json!("tom@example.test"),
            json!("+33600000099"),
            json!("suspended")
        ),
        "A READER OF THE CONTACT READS IT NOT"
    );
    // Site B's coordinator reads the contact of site B's people by a condition on each row (their scope): on their own
    // membership, its person at site B.
    assert_eq!(
        row("coord_b", "coord_b").await,
        (
            json!("bea@example.test"),
            json!("+33600000099"),
            json!("active")
        ),
        "A SITE'S COORDINATOR READS NOT THE CONTACT OF ITS PERSON"
    );
    // A remote coordinator reads the contact of the people they read when the agency's read scopes give them
    // `contacts` (the pack's default, `view_contact`), as on the person's own record.
    assert_eq!(
        row("new1", "tutor").await,
        (
            json!("tom@example.test"),
            json!("+33600000099"),
            json!("suspended")
        ),
        "A READER OF THE CONTACT BY THE AGENCY'S READ SCOPES READS IT NOT"
    );
    // An agency that keeps contacts to the site: the remote coordinator still reads the person, not their contact.
    // set by a tenant-wide admin of the agency's settings: a manager (`admin.roles`) and coordinator of the network
    w.db.bootstrap_admin(w.tenant, ActorId(w.id["admin"]), w.net, &[w.net])
        .await;
    let admin = kernel_api::RequestCtx::user(w.tenant, ActorId(w.id["admin"]));
    (w.s.kernel)
        .set_tenant_setting(
            &admin,
            "people.read_scopes",
            json!(["coordinator:site", "remote_coordinator:agency"]),
        )
        .await
        .unwrap();
    assert_eq!(
        row("new1", "tutor").await,
        (J::Null, J::Null, json!("suspended")),
        "A READER OF THE PERSON BUT NOT OF THEIR CONTACT READS IT THROUGH A MEMBERSHIP"
    );
    assert_eq!(
        row("coord_a", "tutor").await,
        (J::Null, J::Null, J::Null),
        "A READER WHO MAY NOT VIEW THE PERSON READS THEM THROUGH A MEMBERSHIP"
    );
}

/// G73: admin lists show each membership's person (the individual linked to its user id) and unit by name, read at
/// list time under the reader's own view of individuals and org units, so nobody reads a name they could not read on
/// the record itself. The tutor's individual lives at site B: the manager reads its name, site A's coordinator (who
/// sees the tutor's membership, not that individual) reads null. A person linked twice (an older individual at
/// site B, first in id order) shows each reader the first one they see. The labels sort and do not filter.
#[tokio::test]
async fn admin_lists_name_each_membership_s_person_and_unit_under_the_reader_s_view() {
    let Some(w) = world().await else { return };
    let individual = |id: &str, site: Uuid, first: &str, last: &str, kind: &str, who: &str| {
        format!(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id) \
             VALUES ('{}', '{id}', '{site}', '{first}', '{last}', '{kind}', '{}');",
            w.tenant.0, w.id[who]
        )
    };
    let fresh = || Uuid::new_v4().to_string();
    w.db.exec(
        &[
            individual(&fresh(), w.site_b, "Tom", "Elsewhere", "tutor", "tutor"),
            // coord_a, linked twice: the older entry (site B) comes first in id order.
            individual(
                "00000000-0000-4000-8000-000000000001",
                w.site_b,
                "Zed",
                "Hidden",
                "staff",
                "coord_a",
            ),
            individual(
                "ffffffff-ffff-4fff-bfff-ffffffffffff",
                w.site_a,
                "Cora",
                "Coord",
                "staff",
                "coord_a",
            ),
            individual(&fresh(), w.site_b, "Bea", "Coord", "staff", "coord_b"),
            individual(&fresh(), w.net, "Max", "Manager", "staff", "manager"),
        ]
        .concat(),
    )
    .await;
    let unit = |u: Uuid| json!(format!("Unit {}", &u.to_string()[..8]));
    // (person key, role) → (person_label, org_unit_label), as `who` lists them.
    let labels = |who: &'static str, query: &'static str| {
        let w = &w;
        async move {
            let (st, j) = w
                .call(
                    "GET",
                    &format!("/v1/records/membership?limit=100{query}"),
                    who,
                    None,
                )
                .await;
            assert_eq!(st, StatusCode::OK, "{who}: {j}");
            let name = |u: &str| {
                w.id.iter()
                    .find(|(_, v)| v.to_string() == u)
                    .map_or_else(|| u.to_string(), |(k, _)| (*k).to_string())
            };
            j["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| {
                    (
                        name(r["actor_id"].as_str().unwrap()),
                        (r["person_label"].clone(), r["org_unit_label"].clone()),
                    )
                })
                .collect::<Vec<_>>()
        }
    };
    // Readers who may view no individual (a tutor, a learner) list their own membership: no person, and the name of
    // their own unit (k-own-school-name). First, so losing the residual (not only its rendering) fails here.
    for (who, what) in [
        ("tutor", "a tutor reads a person through a lookup"),
        ("child", "a learner reads a person through a lookup"),
    ] {
        let rows = labels(who, "").await;
        assert!(
            rows.len() == 1 && rows[0].1.0 == J::Null && rows[0].1.1.is_string(),
            "{what}: {rows:?}"
        );
    }
    // A parent sees the unit of their own parent membership and of their child's (G41: their family's site by name),
    // still no person.
    let rows = labels("parent", "").await;
    assert!(
        rows.len() == 2 && rows.iter().all(|r| r.1.0 == J::Null && r.1.1.is_string()),
        "a parent reads their own unit's name, no person: {rows:?}"
    );
    // Another agency lists its own membership only: no person of ours, its own unit's name.
    let other = labels("other", "").await;
    assert!(
        other.len() == 1 && other[0].0 == "other" && other[0].1.0 == J::Null,
        "another agency reads a name of ours through a lookup: {other:?}"
    );
    // G-PCA2-9b: memberships count by unit (`org_unit_id` a ref to org_unit), as each reader lists them.
    for who in ["manager", "coord_a"] {
        let by_unit = "/v1/records/membership/count?by=org_unit_id";
        let (st, j) = w.call("GET", by_unit, who, None).await;
        let (_, l) = w
            .call("GET", "/v1/records/membership?limit=100", who, None)
            .await;
        let mut want = BTreeMap::new();
        for r in l["items"].as_array().unwrap() {
            *want
                .entry(r["org_unit_id"].as_str().unwrap().to_string())
                .or_insert(0) += 1;
        }
        assert_eq!(
            (st, &j["by"]["org_unit_id"]),
            (StatusCode::OK, &json!(want)),
            "memberships by unit for {who}: {j}"
        );
    }
    let manager: BTreeMap<_, _> = labels("manager", "").await.into_iter().collect();
    assert_eq!(
        manager["tutor"],
        (json!("Tom Elsewhere"), unit(w.site_a)),
        "the manager reads a tutor's name and unit: {manager:?}"
    );
    assert_eq!(
        manager["coord_b"],
        (json!("Bea Coord"), unit(w.site_b)),
        "{manager:?}"
    );
    assert_eq!(
        manager["coord_a"].0,
        json!("Zed Hidden"),
        "the manager reads the first individual of a person linked twice: {manager:?}"
    );
    assert_eq!(
        manager["manager"],
        (json!("Max Manager"), unit(w.net)),
        "{manager:?}"
    );
    let coord: BTreeMap<_, _> = labels("coord_a", "").await.into_iter().collect();
    assert_eq!(
        coord["tutor"],
        (J::Null, unit(w.site_a)),
        "a coordinator reads the name of a person they may not see: {coord:?}"
    );
    assert_eq!(
        coord["coord_a"],
        (json!("Cora Coord"), unit(w.site_a)),
        "a coordinator reads a hidden individual of a person linked twice: {coord:?}"
    );
    // Sorted by name, as each reader reads it: a hidden name sorts as null (last ascending), telling nothing.
    let sorted = labels("coord_a", "&sort=person_label").await;
    assert_eq!(
        sorted.iter().map(|(_, l)| l.0.clone()).collect::<Vec<_>>(),
        [json!("Cora Coord"), J::Null, J::Null, J::Null],
        "sorting by a lookup orders by names the reader may not see: {sorted:?}"
    );
    let sorted = labels("manager", "&sort=-person_label").await;
    assert_eq!(
        sorted.iter().map(|(_, l)| l.0.clone()).collect::<Vec<_>>(),
        [
            J::Null,
            json!("Zed Hidden"),
            json!("Tom Elsewhere"),
            json!("Max Manager"),
            json!("Bea Coord")
        ],
        "the manager sorts by name, descending (the family's membership, no individual named, first): {sorted:?}"
    );
    let (st, j) = w
        .call(
            "GET",
            "/v1/records/membership?f.person_label=Tom",
            "manager",
            None,
        )
        .await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("list.not_filterable")
        ),
        "a lookup filters: {j}"
    );
    // A member is found by their name as each reader reads it, whatever the order of the words; a name the reader may
    // not see finds nothing, in the list, its count and the filter term alike (k-search-sources).
    for (who, text, want) in [
        ("manager", "tom", &["tutor"][..]),
        ("manager", "elsewhere%20TOM", &["tutor"]),
        ("manager", "tom%20coord", &[]),
        ("manager", "zed", &["coord_a"]),
        ("manager", "%25", &[]),
        ("coord_a", "cora", &["coord_a"]),
        ("coord_a", "tom", &[]),
        ("coord_a", "zed", &[]),
        ("tutor", "tom", &[]),
        ("other", "tom", &[]),
        // several searches, one a line: whom any of them finds, and no name the reader may not see (RULE-LST-004)
        ("manager", "elsewhere%20tom%0Azed", &["coord_a", "tutor"]),
        ("coord_a", "tom%0Acora", &["coord_a"]),
        ("coord_a", "cora%0Azed%0A", &["coord_a"]),
    ] {
        let term = json!({ "field": "person_label", "op": "contains", "value": text }).to_string();
        let term = term.replace('"', "%22").replace(' ', "");
        let rows = w.found(who, &format!("&q={text}")).await;
        assert_eq!(rows, want, "SEARCH BY A NAME: {who} asks {text}");
        let path = format!("/v1/records/membership/count?q={text}");
        let (st, j) = w.call("GET", &path, who, None).await;
        assert_eq!(
            (st, &j["total"]),
            (StatusCode::OK, &json!(want.len())),
            "{who} counts {text}: {j}"
        );
        let rows = w.exported(who, &format!("&q={text}")).await;
        assert_eq!(rows, want, "EXPORT BY A NAME: {who} asks {text}");
        if !text.contains("%20") && !text.contains("%0A") {
            let rows = w.found(who, &format!("&filter={term}")).await;
            assert_eq!(rows, want, "a term on a name: {who} asks {text}");
        }
    }
    // With a filter both hold: neither the search nor the filter is left out, whichever way the filter is written.
    for (text, role, want) in [
        ("o", "tutor", &["tutor"][..]),
        ("o", "coordinator", &["coord_b"]),
        ("tom", "coordinator", &[]),
    ] {
        let term = json!({ "field": "role", "op": "eq", "value": role }).to_string();
        for on in [
            format!("f.role={role}"),
            format!("filter={}", term.replace('"', "%22")),
        ] {
            let rows = w.found("manager", &format!("&q={text}&{on}")).await;
            assert_eq!(rows, want, "SEARCH WITH A FILTER: {text} {on}");
            let path = format!("/v1/records/membership/count?q={text}&{on}");
            let (_, j) = w.call("GET", &path, "manager", None).await;
            assert_eq!(j["total"], json!(want.len()), "{text} {on}: {j}");
        }
    }
    // G-PCA-2: the detail read carries the same lookups as the list row, under the same reader's view (a detail
    // drawer names the person and unit). Every reader, every row they list.
    let mut seen = vec![];
    for who in ["manager", "coord_a", "tutor", "other"] {
        let (_, l) = w
            .call("GET", "/v1/records/membership?limit=100", who, None)
            .await;
        for row in l["items"].as_array().unwrap() {
            let id = row["id"].as_str().unwrap();
            let (st, d) = w
                .call("GET", &format!("/v1/records/membership/{id}"), who, None)
                .await;
            assert_eq!(st, StatusCode::OK, "{who} reads {id}: {d}");
            assert_eq!(
                (&d["person_label"], &d["org_unit_label"]),
                (&row["person_label"], &row["org_unit_label"]),
                "the detail read's lookups differ from the list row's for {who}: {d}"
            );
            seen.push((who, row["actor_id"].clone(), d["person_label"].clone()));
        }
    }
    let tutor_id = json!(w.id["tutor"].to_string());
    assert!(
        seen.contains(&("manager", tutor_id.clone(), json!("Tom Elsewhere")))
            && seen.contains(&("coord_a", tutor_id, J::Null)),
        "the detail read names the person under the reader's view (manager: the name, coord_a: null): {seen:?}"
    );
    // A membership outside the reader's view stays not found, lookups or not.
    let (_, l) = w
        .call("GET", "/v1/records/membership?limit=100", "manager", None)
        .await;
    let hidden = l["items"].as_array().unwrap()[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (st, d) = w
        .call(
            "GET",
            &format!("/v1/records/membership/{hidden}"),
            "other",
            None,
        )
        .await;
    assert_eq!(
        (st, d.get("person_label")),
        (StatusCode::NOT_FOUND, None),
        "another agency reads our membership's detail: {d}"
    );
}

/// G106: the admins page shows role names, not codes. Every role the manager's membership list returns has a value
/// label in the entity's meta (English, and French with `locale=fr`). The labels name known values; they close
/// nothing: which role a writer may grant stays reach's answer (a_collaborator_gets_only_a_role_the_writer_may_grant).
#[tokio::test]
async fn every_listed_role_has_a_name() {
    let Some(w) = world().await else { return };
    let roles: Vec<String> = w
        .listed("manager")
        .await
        .into_iter()
        .map(|(_, r)| r)
        .collect();
    assert!(!roles.is_empty());
    for (locale, coordinator) in [("", "Coordinator"), ("?locale=fr", "Coordinateur")] {
        let (st, meta) = w
            .call(
                "GET",
                &format!("/v1/meta/membership{locale}"),
                "manager",
                None,
            )
            .await;
        assert_eq!(st, StatusCode::OK, "{meta}");
        let role = meta["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["name"] == "role")
            .cloned()
            .unwrap_or_default();
        // The blueprint declares the names (an open list: value labels, not options) ...
        assert!(
            role["rules"]["value_labels"]
                .as_array()
                .is_some_and(|v| v.iter().any(|x| x == "coordinator"))
                && role["rules"]["options"].is_null(),
            "the membership blueprint names no role: {role}"
        );
        // ... and meta serves each with its label.
        let options = role["options"].as_array().cloned().unwrap_or_default();
        let name = |r: &str| {
            options
                .iter()
                .find(|o| o["value"] == r)
                .and_then(|o| o["label"].as_str())
                .map(str::to_string)
        };
        for r in &roles {
            let n = name(r);
            assert!(
                n.as_deref().is_some_and(|n| !n.starts_with("option.")),
                "the admins page reads a role code, not its name: {r} ({locale}) {n:?}"
            );
        }
        assert_eq!(
            name("coordinator").as_deref(),
            Some(coordinator),
            "{locale}"
        );
    }
}

/// G106: the CSV export writes a role's name, not its code (the same value labels as meta).
#[tokio::test]
async fn the_membership_export_names_each_role() {
    let Some(w) = world().await else { return };
    let req = Request::builder()
        .uri("/v1/records/membership/export.csv?fields=role")
        .header("authorization", format!("Bearer {}", w.tok["manager"]))
        .body(Body::empty())
        .unwrap();
    let resp = app(w.s.clone()).oneshot(req).await.unwrap();
    let st = resp.status();
    let csv = String::from_utf8(
        resp.into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    assert_eq!(st, StatusCode::OK, "{csv}");
    let cells: Vec<&str> = csv.lines().skip(1).map(|l| l.trim_matches('"')).collect();
    assert!(
        cells.contains(&"Coordinator") && !cells.contains(&"coordinator"),
        "the export writes a role code, not its name: {csv}"
    );
}

/// G-PCA-3: a reference filter bound to an empty value (a table whose route value is not set yet) reads nothing and
/// offers no create: no rows, a 0 total, a count of 0 and an empty export, never every row the reader sees. An empty
/// filter on a text field is still left out, as before.
#[tokio::test]
async fn an_empty_reference_filter_reads_nothing() {
    let Some(w) = world().await else { return };
    let (st, all) = w
        .call("GET", "/v1/records/membership?limit=100", "manager", None)
        .await;
    assert_eq!(st, StatusCode::OK, "{all}");
    let seen = all["total"].as_i64().unwrap();
    assert!(seen > 1 && all["can"]["create"] == json!(true), "{all}");
    for q in ["f.actor_id=", "f.org_unit_id=", "f.actor_id=&f.role=tutor"] {
        let (st, j) = w
            .call(
                "GET",
                &format!("/v1/records/membership?{q}"),
                "manager",
                None,
            )
            .await;
        assert_eq!(
            (st, &j["items"], &j["total"], &j["can"]["create"]),
            (StatusCode::OK, &json!([]), &json!(0), &json!(false)),
            "an empty reference filter reads nothing ({q}): {j}"
        );
        let (st, j) = w
            .call(
                "GET",
                &format!("/v1/records/membership/count?{q}"),
                "manager",
                None,
            )
            .await;
        assert_eq!(
            (st, &j["total"]),
            (StatusCode::OK, &json!(0)),
            "an empty reference filter counts nothing ({q}): {j}"
        );
    }
    let (st, j) = w
        .call(
            "GET",
            "/v1/records/membership?f.role=&limit=100",
            "manager",
            None,
        )
        .await;
    assert_eq!(
        (st, &j["total"]),
        (StatusCode::OK, &json!(seen)),
        "an empty text filter is left out: {j}"
    );
}
