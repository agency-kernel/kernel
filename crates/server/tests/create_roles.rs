//! Which roles create which kind of person (blueprint `create.by_role`, kernel `creators`), over HTTP on a real
//! database: managers only until the agency lists others; a listed role creates only where its own policies reach, and
//! nothing they do not permit; a change of kind and an import are held to the same lists; and the list's answer says
//! which kinds the caller creates.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

const PEOPLE: &str = "/v1/records/individual";
const KINDS: [(&str, &str); 4] = [
    ("tutor", "people.create_teaching_roles"),
    ("learner", "people.create_pupil_roles"),
    ("guardian", "people.create_family_roles"),
    ("staff", "people.create_staff_roles"),
];

struct W {
    _db: TestDb,
    s: Shared,
    /// The coordinator manages `site` only.
    site: Uuid,
    site_b: Uuid,
    manager: String,
    coordinator: String,
    tutor: String,
    /// Coordinator of `site` and manager of the agency.
    both: String,
    admin: RequestCtx,
    runner: String,
}

async fn world() -> Option<W> {
    let man = manifest::tutoring();
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    let [net, site, site_b] = [(); 3].map(|()| Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    db.add_org(
        tenant,
        &[(net, None), (site, Some(net)), (site_b, Some(net))],
    )
    .await;
    let [m, c, t, both, admin, runner] = [(); 6].map(|()| Uuid::new_v4());
    for (id, unit, role, scope) in [
        (m, net, "manager", vec![net]),
        (c, site, "coordinator", vec![site]),
        (t, site, "tutor", vec![]),
        (both, site, "coordinator", vec![site]),
        (both, net, "manager", vec![net]),
        (admin, net, "coordinator", vec![net]),
        (runner, net, "test_admin", vec![]),
    ] {
        db.bootstrap_member(tenant, ActorId(id), unit, role, &scope)
            .await;
    }
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let s = Arc::new(AppState {
        kernel: Arc::new(db.kernel(clock.clone())),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    let token = |a| s.auth.issue(tenant, ActorId(a), 3600).unwrap();
    let (manager, coordinator, tutor) = (token(m), token(c), token(t));
    let (both, runner) = (token(both), token(runner));
    Some(W {
        _db: db,
        s,
        site,
        site_b,
        manager,
        coordinator,
        tutor,
        both,
        admin: RequestCtx::user(tenant, ActorId(admin)),
        runner,
    })
}

impl W {
    async fn call(&self, method: &str, path: &str, tok: &str, body: Option<J>) -> (StatusCode, J) {
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {tok}"))
            .header("content-type", "application/json")
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
            .unwrap();
        let res = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }
    fn person(&self, kind: &str, site: Uuid) -> J {
        json!({ "site_id": site, "first_name": "Tia", "last_name": "Stone", "kind": kind })
    }
    async fn create(&self, tok: &str, kind: &str, site: Uuid) -> (StatusCode, J) {
        let body = self.person(kind, site);
        self.call("POST", PEOPLE, tok, Some(body)).await
    }
    async fn list(&self, key: &str, roles: J) {
        let k = &self.s.kernel;
        k.set_tenant_setting(&self.admin, key, roles).await.unwrap();
    }
    /// What the list tells `tok`: may they create, and which kinds.
    async fn offered(&self, tok: &str) -> (bool, J) {
        let (st, j) = self.call("GET", PEOPLE, tok, None).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        (
            j["can"]["create"].as_bool().unwrap(),
            j["creates"]["kind"].clone(),
        )
    }
}

/// Until an agency lists another role, managers create every kind and nobody else creates any.
#[tokio::test]
async fn only_managers_create_people_at_first() {
    let Some(w) = world().await else { return };
    for (kind, _) in KINDS {
        let (st, j) = w.create(&w.manager, kind, w.site).await;
        assert_eq!(st, StatusCode::CREATED, "{kind}: {j}");
        let (st, j) = w.create(&w.coordinator, kind, w.site).await;
        assert_eq!(st, StatusCode::FORBIDDEN, "AT FIRST {kind}: {j}");
    }
    let all = json!(["guardian", "learner", "staff", "tutor"]);
    assert_eq!(w.offered(&w.manager).await, (true, all));
    assert_eq!(w.offered(&w.coordinator).await, (false, json!([])));
}

/// A listed role creates its kind and no other, and a role taken off the list creates it no more.
#[tokio::test]
async fn each_kind_has_its_own_roles() {
    let Some(w) = world().await else { return };
    for (listed, key) in KINDS {
        w.list(key, json!(["coordinator"])).await;
        for (kind, _) in KINDS {
            let want = if kind == listed {
                StatusCode::CREATED
            } else {
                StatusCode::FORBIDDEN
            };
            let (st, j) = w.create(&w.coordinator, kind, w.site).await;
            assert_eq!(st, want, "ITS OWN LIST {kind}, {listed} listed: {j}");
        }
        let (st, j) = w.create(&w.manager, listed, w.site).await;
        assert_eq!(st, StatusCode::FORBIDDEN, "OFF THE LIST {listed}: {j}");
        assert_eq!(w.offered(&w.coordinator).await, (true, json!([listed])));
        w.list(key, json!(["manager"])).await;
    }
}

/// A list opens nothing: a listed role creates only at its own sites, whatever another role of the same person
/// reaches, and a role whose policies permit no create gains none.
#[tokio::test]
async fn a_list_never_goes_past_the_policies() {
    let Some(w) = world().await else { return };
    let key = "people.create_pupil_roles";
    w.list(key, json!(["coordinator", "tutor"])).await;
    for tok in [&w.coordinator, &w.both] {
        let (st, j) = w.create(tok, "learner", w.site).await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
    }
    // They see the other site as a manager, but managers are not listed.
    let (st, j) = w.create(&w.both, "learner", w.site_b).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "ITS OWN REACH: {j}");
    let (st, j) = w.create(&w.tutor, "learner", w.site).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "THE CEILING: {j}");
}

/// A person changes kind only by someone who could create the new one.
#[tokio::test]
async fn a_change_of_kind_is_a_create_of_the_new_one() {
    let Some(w) = world().await else { return };
    w.list("people.create_teaching_roles", json!(["coordinator"]))
        .await;
    let (_, made) = w.create(&w.manager, "learner", w.site).await;
    let path = format!("{PEOPLE}/{}", made["id"].as_str().unwrap());
    let mut version = made["version"].clone();
    for (body, want) in [
        (json!({ "kind": "staff" }), StatusCode::FORBIDDEN),
        (json!({ "kind": "tutor" }), StatusCode::OK),
        (json!({ "kind": "learner" }), StatusCode::FORBIDDEN),
        (json!({ "kind": "tutor", "city": "Leeds" }), StatusCode::OK),
    ] {
        let mut body = body;
        body["version"] = version.clone();
        let (st, j) = w
            .call("PATCH", &path, &w.coordinator, Some(body.clone()))
            .await;
        assert_eq!(st, want, "CHANGE OF KIND {body}: {j}");
        if st == StatusCode::OK {
            version = j["version"].clone();
        }
    }
}

/// An import is refused to someone who creates no kind, and judges each row by its own kind.
#[tokio::test]
async fn an_import_follows_the_lists() {
    let Some(w) = world().await else { return };
    let path = "/v1/bulk/individual/create";
    let rows = ["learner", "staff"].map(|k| json!({ "fields": w.person(k, w.site) }));
    let body = json!({ "items": rows });
    let (st, j) = w
        .call("POST", path, &w.coordinator, Some(body.clone()))
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "IMPORT: {j}");
    w.list("people.create_pupil_roles", json!(["coordinator"]))
        .await;
    let (st, job) = w.call("POST", path, &w.coordinator, Some(body)).await;
    assert_eq!(st, StatusCode::ACCEPTED, "{job}");
    let (st, j) = w.call("POST", "/test/timers/run", &w.runner, None).await;
    assert!(st.is_success(), "{j}");
    let path = format!("/v1/bulk/individual/jobs/{}", job["id"].as_str().unwrap());
    let (_, job) = w.call("GET", &path, &w.coordinator, None).await;
    let (_, people) = w.call("GET", PEOPLE, &w.manager, None).await;
    let made: Vec<&J> = people["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["kind"])
        .collect();
    assert_eq!(made, vec![&json!("learner")], "IMPORT ROWS: {job}");
}

/// The policies' `forbid` on one role of a person holds whichever of their roles are listed: a list opens nothing.
#[tokio::test]
async fn a_published_forbid_holds_for_an_unlisted_role() {
    let Some(w) = world().await else { return };
    let set = format!(
        "{}\n@id(\"probe-no-create\")\nforbid (principal in Role::\"coordinator\", action == Action::\"create\", resource is Individual);\n",
        w.s.manifest.policies
    );
    w.s.kernel.publish_policies(&w.admin, &set).await.unwrap();
    let (_, made) = w.create(&w.manager, "tutor", w.site).await;
    for listed in [json!(["manager"]), json!(["manager", "coordinator"])] {
        w.list("people.create_pupil_roles", listed.clone()).await;
        let (st, j) = w.create(&w.both, "learner", w.site).await;
        assert_eq!(st, StatusCode::FORBIDDEN, "A FORBID, {listed} listed: {j}");
        let path = format!("{PEOPLE}/{}", made["id"].as_str().unwrap());
        let body = json!({ "kind": "learner", "version": made["version"] });
        let (st, j) = w.call("PATCH", &path, &w.both, Some(body)).await;
        assert_eq!(st, StatusCode::FORBIDDEN, "A FORBID, change of kind: {j}");
        assert_eq!(w.offered(&w.both).await, (false, json!([])));
    }
    let (st, j) = w.create(&w.manager, "learner", w.site).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
}

/// A change of kind reaches no further than the listed role does itself.
#[tokio::test]
async fn a_change_of_kind_stays_in_the_listed_roles_reach() {
    let Some(w) = world().await else { return };
    w.list("people.create_teaching_roles", json!(["coordinator"]))
        .await;
    for (site, want) in [(w.site, StatusCode::OK), (w.site_b, StatusCode::FORBIDDEN)] {
        let (_, made) = w.create(&w.manager, "learner", site).await;
        let path = format!("{PEOPLE}/{}", made["id"].as_str().unwrap());
        let body = json!({ "kind": "tutor", "version": made["version"] });
        let (st, j) = w.call("PATCH", &path, &w.both, Some(body)).await;
        assert_eq!(st, want, "KIND CHANGED OUT OF REACH: {j}");
    }
}

/// The page of what each role may do says what the create does, lists included; and a misspelt role is refused.
#[tokio::test]
async fn the_access_page_counts_the_lists_in() {
    let Some(w) = world().await else { return };
    let boss = w.s.auth.issue(w.admin.tenant, w.admin.actor, 3600).unwrap();
    let page = |role: &'static str| {
        let path = format!("/v1/settings/access?role={role}&entity=Individual&action=create");
        let (w, boss) = (&w, boss.clone());
        async move {
            let (st, j) = w.call("GET", &path, &boss, None).await;
            assert_eq!(st, StatusCode::OK, "{j}");
            j["items"][0].clone()
        }
    };
    let x = page("coordinator").await;
    assert_eq!(
        x["decision"], "never",
        "THE PAGE names a role not listed: {x}"
    );
    assert_ne!(page("manager").await["decision"], "never");
    w.list("people.create_pupil_roles", json!(["coordinator"]))
        .await;
    let x = page("coordinator").await;
    assert_eq!(x["decision"], "when", "{x}");
    let t = x.to_string();
    assert!(t.contains("learner") && !t.contains("staff"), "{t}");
    assert!(page("manager").await.to_string().contains("staff"));
    let bad =
        w.s.kernel
            .set_tenant_setting(&w.admin, "people.create_pupil_roles", json!(["managr"]))
            .await;
    assert!(bad.is_err(), "a misspelt role");
}

/// A `forbid` that holds for one kind only, on a role that is not listed, holds beside the listed role's own condition.
#[tokio::test]
async fn a_forbid_on_one_kind_holds_for_that_kind() {
    let Some(w) = world().await else { return };
    let set = format!(
        "{}\n@id(\"probe-no-staff\")\nforbid (principal in Role::\"coordinator\", action == Action::\"create\", resource is Individual)\nwhen {{ resource.kind == \"staff\" }};\n",
        w.s.manifest.policies
    );
    w.s.kernel.publish_policies(&w.admin, &set).await.unwrap();
    let (st, j) = w.create(&w.both, "learner", w.site).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let (st, j) = w.create(&w.both, "staff", w.site).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "A FORBID WITH A CONDITION: {j}");
}
