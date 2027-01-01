//! Gap 4: modules are switched on per tenant through config. Two tenants on the same build and the same app state,
//! one module on for one and off for the other: routes, commands and records differ with no code. Publishing a
//! module set resolves its dependency graph and refuses every broken set with its reason code; a refused set leaves
//! the current one in place; switching a module off keeps its data, switching it back on shows it again.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, ListQuery, PortError, Records, RequestCtx, TenantId, Uuid};
use manifest::{Manifest, Module, Needs, Provides};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

const KEY: &str = "modules.enabled";

/// One tenant: its manager's token, its settings admin, a site.
struct T {
    id: TenantId,
    manager: String,
    manager_ctx: RequestCtx,
    admin: RequestCtx,
    /// A token of the tenant's test admin (the test API).
    tester: String,
    site: Uuid,
}

struct W {
    s: Shared,
    db: TestDb,
    a: T,
    b: T,
}

/// A fixture module that provides nothing and needs `needs` (module, range) and `caps` (capability, range).
fn fixture(id: &str, needs: &[(&str, &str)], caps: &[(&str, &str)]) -> Module {
    Module {
        format: "module/1".into(),
        id: id.into(),
        version: "1.0.0".into(),
        label: "module.roster".into(),
        provides: Provides::default(),
        needs: Needs {
            modules: needs
                .iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect(),
            capabilities: caps
                .iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect(),
        },
        bindings: Default::default(),
    }
}

/// The tutoring pack plus fixture modules for the refusal cases (none of them is on by default).
fn pack_with_fixtures() -> &'static Manifest {
    let mut m = manifest::tutoring().clone();
    m.modules.extend([
        fixture("needs_roster", &[("roster", "^1")], &[]),
        fixture("needs_roster_2", &[("roster", "^2")], &[]),
        fixture("future_kernel", &[], &[("records", ">=9")]),
        fixture("teleport", &[], &[("teleport", "^1")]),
        fixture("loop_a", &[("loop_b", "^1")], &[]),
        fixture("loop_b", &[("loop_a", "^1")], &[]),
    ]);
    Box::leak(Box::new(m))
}

async fn tenant(db: &TestDb, auth: &DevAuth) -> T {
    let id = TenantId(Uuid::new_v4());
    db.add_tenant(id, true).await;
    let site = Uuid::new_v4();
    db.add_org(id, &[(site, None)]).await;
    let (m, c) = (Uuid::new_v4(), Uuid::new_v4());
    db.bootstrap_member(id, ActorId(m), site, "manager", &[])
        .await;
    // The admin (`admin.roles` is the manager) coordinates the agency too.
    db.bootstrap_admin(id, ActorId(c), site, &[site]).await;
    let tester = Uuid::new_v4();
    db.bootstrap_member(id, ActorId(tester), site, "test_admin", &[])
        .await;
    T {
        tester: auth.issue(id, ActorId(tester), 3600).unwrap(),
        id,
        manager: auth.issue(id, ActorId(m), 3600).unwrap(),
        manager_ctx: RequestCtx::user(id, ActorId(m)),
        admin: RequestCtx::user(id, ActorId(c)),
        site,
    }
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let auth = DevAuth::generate();
    let (a, b) = (tenant(&db, &auth).await, tenant(&db, &auth).await);
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let man = pack_with_fixtures();
    let s = Arc::new(AppState {
        kernel: Arc::new(db.kernel(clock.clone()).with_manifest(man)),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: auth.into(),
        edge: Default::default(),
        test_clock,
    });
    Some(W { s, db, a, b })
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
    async fn set(&self, t: &T, modules: &[&str]) -> Result<(), PortError> {
        self.s
            .kernel
            .set_tenant_setting(&t.admin, KEY, json!(modules))
            .await
    }
}

/// Everything the roster module provides through the edge, for a learner `id`: (method, path, body).
fn roster_surface(id: &str) -> Vec<(&'static str, String, Option<J>)> {
    vec![
        ("GET", "/v1/meta/learner".into(), None),
        ("GET", "/v1/records/learner".into(), None),
        ("GET", "/v1/records/learner/count".into(), None),
        ("GET", "/v1/records/learner/export.csv".into(), None),
        ("GET", format!("/v1/records/learner/{id}"), None),
        (
            "PATCH",
            format!("/v1/records/learner/{id}"),
            Some(json!({ "notes": "x" })),
        ),
        (
            "POST",
            format!("/v1/records/learner/{id}/archive"),
            Some(json!({})),
        ),
        (
            "POST",
            "/v1/records/learner".into(),
            Some(json!({ "first_name": "A" })),
        ),
        ("GET", "/v1/records/cohort".into(), None),
        // The server-built screen of the module's entity (ADR 030): refused like its list when the module is off.
        (
            "GET",
            "/v1/screens/learner?route=route.learners".into(),
            None,
        ),
    ]
}

const NOT_FOUND: (StatusCode, &str) = (StatusCode::NOT_FOUND, "route.not_found");

#[tokio::test]
async fn two_tenants_one_build_module_on_and_off() {
    let Some(w) = world().await else { return };
    // Both start with the pack's set: a learner in each.
    let mut ids = vec![];
    for t in [&w.a, &w.b] {
        let (st, j) = w
            .call(
                "POST",
                "/v1/records/learner",
                &t.manager,
                Some(json!({ "site_id": t.site, "first_name": "Ada", "last_name": "Brook", "level": "high" })),
            )
            .await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        ids.push(j["id"].as_str().unwrap().to_string());
    }
    // Tenant b switches the roster off: config only, same app.
    w.set(&w.b, &["scheduling"]).await.expect("publish");

    // Every roster route is gone for b, and answers exactly like a route that does not exist.
    let (st, unknown) = w.call("GET", "/v1/nowhere", &w.b.manager, None).await;
    assert_eq!((st, unknown["code"].as_str().unwrap()), NOT_FOUND);
    for (m, p, body) in roster_surface(&ids[1]) {
        let (st, j) = w.call(m, &p, &w.b.manager, body).await;
        assert_eq!(
            (st, &j),
            (StatusCode::NOT_FOUND, &unknown),
            "{m} {p} for the tenant without the roster"
        );
    }
    // Tenant a still has all of it.
    for (m, p, _) in roster_surface(&ids[0])
        .into_iter()
        .filter(|(m, _, _)| *m == "GET")
    {
        let (st, j) = w.call(m, &p, &w.a.manager, None).await;
        assert_eq!(
            st,
            StatusCode::OK,
            "{m} {p} for the tenant with the roster: {j}"
        );
    }
    // The kernel refuses the module's records on its own (whatever route or module asks).
    let by_kernel =
        w.s.kernel
            .list(&w.b.admin, "learners", ListQuery::default())
            .await
            .expect_err("kernel wall");
    // The kernel's answer is the unknown-route answer too: the module is not named.
    assert_eq!(by_kernel.reason().code, "route.not_found");
    assert!(
        by_kernel.reason().params.is_empty(),
        "{:?}",
        by_kernel.reason()
    );
    assert!(
        w.s.kernel
            .list(&w.a.admin, "learners", ListQuery::default())
            .await
            .is_ok()
    );
    // And the server-built screen of the module's entity (ADR 030), whatever route asks for it.
    let targets = kernel_api::targets::Targets::default();
    let screen = |c| {
        w.s.kernel
            .screen_for(c, w.s.manifest, "route.learners", &targets, None)
    };
    let refused = screen(&w.b.admin)
        .await
        .expect_err("the kernel refuses the screen of an off module");
    assert_eq!(
        refused.reason().code,
        "route.not_found",
        "the kernel refuses the screen of an off module"
    );
    assert!(
        screen(&w.a.admin).await.is_ok(),
        "the screen of an on module is served"
    );
    // Its data stays in place, and is back when the module is.
    assert_eq!(w.db.count(w.b.id, "learners").await, 1);
    w.set(&w.b, &["scheduling", "roster"])
        .await
        .expect("publish");
    let (st, j) = w
        .call(
            "GET",
            &format!("/v1/records/learner/{}", ids[1]),
            &w.b.manager,
            None,
        )
        .await;
    assert_eq!(
        (st, j["first_name"].as_str()),
        (StatusCode::OK, Some("Ada")),
        "{j}"
    );

    // The scheduling module (module code, its own routes) the same way.
    w.set(&w.b, &["roster"]).await.expect("publish");
    let rid = Uuid::new_v4();
    for (m, p) in [
        ("GET", "/v1/occurrences".to_string()),
        ("GET", "/v1/periods".to_string()),
        ("GET", "/v1/series".to_string()),
        ("POST", format!("/v1/reports/{rid}/sign")),
        ("GET", format!("/v1/occurrences/{rid}/report")),
        // The generic command route names the table (review F2), with and without the dry run.
        ("POST", format!("/v1/commands/occurrences/{rid}/cancel")),
        (
            "POST",
            format!("/v1/commands/occurrences/{rid}/cancel?dry_run=true"),
        ),
        ("POST", format!("/v1/commands/reports/{rid}/sign")),
        ("POST", format!("/v1/commands/occurrence/{rid}/cancel")),
        // Review R2: a malformed id on the route that names the table is hidden before it is parsed.
        (
            "POST",
            "/v1/commands/occurrences/not-a-uuid/cancel".to_string(),
        ),
    ] {
        let (st, j) = w.call(m, &p, &w.b.manager, Some(json!({}))).await;
        assert_eq!(
            (st, &j),
            (StatusCode::NOT_FOUND, &unknown),
            "{m} {p} without scheduling"
        );
    }
    let (st, j) = w.call("GET", "/v1/occurrences", &w.a.manager, None).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/reports/{rid}/sign"),
            &w.a.manager,
            Some(json!({})),
        )
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::NOT_FOUND, Some("record.not_found")),
        "with scheduling: {j}"
    );
    // Platform contracts are not modules: they stay on (the principal still resolves without any module).
    w.set(&w.b, &[]).await.expect("publish");
    let (st, _) = w
        .call("GET", "/v1/records/learner", &w.b.manager, None)
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

/// A module set, the reason code it is refused with, and the reason's parameters.
type Case<'a> = (&'a [&'a str], &'a str, &'a [(&'a str, &'a str)]);

#[tokio::test]
async fn publishing_a_module_set_refuses_every_broken_graph() {
    let Some(w) = world().await else { return };
    w.set(&w.a, &["scheduling"]).await.expect("a valid set");
    let cases: &[Case] = &[
        (
            &["scheduling", "ghost"],
            "module.unknown",
            &[("module", "ghost")],
        ),
        (
            &["needs_roster"],
            "module.missing_dependency",
            &[("module", "needs_roster"), ("needs", "roster")],
        ),
        (
            &["teleport"],
            "module.missing_dependency",
            &[("module", "teleport"), ("needs", "teleport")],
        ),
        (
            &["roster", "needs_roster_2"],
            "module.version_conflict",
            &[
                ("module", "needs_roster_2"),
                ("needs", "roster"),
                ("range", "^2"),
                ("found", "1.0.0"),
            ],
        ),
        (
            &["future_kernel"],
            "module.version_conflict",
            &[
                ("module", "future_kernel"),
                ("needs", "records"),
                ("range", ">=9"),
                ("found", "1.1.0"),
            ],
        ),
        (
            &["loop_a", "loop_b"],
            "module.cycle",
            &[("cycle", "loop_a > loop_b > loop_a")],
        ),
        (&["roster", "roster"], "config.bad_value", &[("key", KEY)]),
    ];
    for (set, code, params) in cases {
        let e = w.set(&w.a, set).await.expect_err(code);
        let r = e.reason();
        assert_eq!(r.code, *code, "{set:?}");
        for (k, v) in *params {
            assert_eq!(r.params[*k], *v, "{set:?}: {k}");
        }
        // Each is a declared code with a client status (422), never an internal error.
        let declared = w.s.manifest.reason(code).expect("declared");
        assert_eq!(declared.status, 422);
    }
    // The refused sets changed nothing: the roster is still off for a, on for b.
    assert_eq!(
        w.s.kernel
            .enabled_modules(&w.a.admin)
            .await
            .unwrap()
            .into_iter()
            .collect::<Vec<_>>(),
        ["scheduling"]
    );
    let (st, _) = w
        .call("GET", "/v1/records/learner", &w.a.manager, None)
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = w
        .call("GET", "/v1/records/learner", &w.b.manager, None)
        .await;
    assert_eq!(st, StatusCode::OK);
    // A valid graph with a dependency is accepted.
    w.set(&w.a, &["needs_roster", "roster"])
        .await
        .expect("dependency on");
    // Only the tenant-wide admins publish a set: this manager holds the admin role (`admin.roles`) over no unit, so
    // it is no tenant-wide admin.
    let e =
        w.s.kernel
            .set_tenant_setting(&w.a.manager_ctx, KEY, json!(["roster"]))
            .await
            .expect_err("not an admin");
    assert_eq!(e.reason().code, "access.not_admin");
}

/// A session with the given start, created by the tenant's coordinator; its derived-status and alert timers are
/// planned by the kernel in the create's transaction (durable jobs). Returns its id.
async fn session(w: &W, t: &T, start: chrono::DateTime<chrono::Utc>) -> String {
    let coord = w.s.auth.issue(t.id, t.admin.actor, 3600).unwrap();
    let (st, j) = w
        .call(
            "POST",
            "/v1/occurrences",
            &coord,
            Some(json!({
                "site_id": t.site, "provider_id": Uuid::new_v4(), "beneficiary_id": Uuid::new_v4(),
                "title": "Algebra", "starts_at": start, "ends_at": start + kernel_api::TimeDelta::hours(1),
            })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    j["id"].as_str().unwrap().to_string()
}

async fn status(w: &W, t: &T, id: &str) -> J {
    let coord = w.s.auth.issue(t.id, t.admin.actor, 3600).unwrap();
    let (st, j) = w
        .call("GET", &format!("/v1/occurrences/{id}"), &coord, None)
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    j["status"].clone()
}

/// Review F3, on durable jobs: a due timer job of a module that is off for its tenant is not run and not lost (it
/// is deferred, its attempt given back); it runs once the module is back on. Another tenant's jobs run as usual.
#[tokio::test]
async fn due_jobs_of_an_off_module_are_kept_until_it_is_on() {
    let Some(w) = world().await else { return };
    let start = w.s.clock.now(w.a.id) + kernel_api::TimeDelta::hours(1);
    let (sa, sb) = (
        session(&w, &w.a, start).await,
        session(&w, &w.b, start).await,
    );
    for t in [&w.a, &w.b] {
        w.s.test_clock
            .set(t.id, start + kernel_api::TimeDelta::minutes(1));
    }
    w.set(&w.b, &["roster"]).await.expect("publish");
    let ra = w.s.drain_jobs(w.a.id).await.unwrap();
    let rb = w.s.drain_jobs(w.b.id).await.unwrap();
    assert!(ra.done >= 1, "control: a's derive job ran: {ra:?}");
    assert_eq!(status(&w, &w.a, &sa).await, json!("in_progress"));
    // (Its day-before reminder automation is skipped with `automation.module_off`, as before.)
    assert_eq!(
        (rb.done, rb.dead),
        (0, 0),
        "nothing of the off module ran or went dead: {rb:?}"
    );
    assert!(rb.deferred >= 1, "the job is kept, deferred: {rb:?}");
    w.set(&w.b, &["roster", "scheduling"])
        .await
        .expect("publish");
    let rb = w.s.drain_jobs(w.b.id).await.unwrap();
    assert!(rb.done >= 1, "it runs once the module is on: {rb:?}");
    assert_eq!(status(&w, &w.b, &sb).await, json!("in_progress"));
}

/// Review R1 and R3: the test API's timer route uses the same runner, so a due job of an off module is kept there
/// too; which module a job belongs to comes from the manifests (`provides.jobs`), not from the runner's code.
#[tokio::test]
async fn the_test_timer_route_keeps_jobs_of_an_off_module() {
    let Some(w) = world().await else { return };
    let m = w.s.manifest;
    let bp = &w.s.occurrence_blueprint;
    for kind in [
        bp.derive_job(),
        bp.timer_job("provider_late"),
        bp.open_job("session_feedback"),
    ] {
        assert_eq!(
            m.module_of_job(&kind).map(|x| x.id.as_str()),
            Some(mod_occurrences::MODULE),
            "{kind}"
        );
    }
    assert!(
        m.module_of_job("platform.cleanup").is_none(),
        "a job no module declares is a platform job"
    );
    let start = w.s.clock.now(w.b.id) + kernel_api::TimeDelta::hours(1);
    let id = session(&w, &w.b, start).await;
    w.s.test_clock
        .set(w.b.id, start + kernel_api::TimeDelta::minutes(30));
    w.set(&w.b, &["roster"]).await.expect("publish");
    let (st, j) = w
        .call("POST", "/test/timers/run", &w.b.tester, Some(json!({})))
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        (j["jobs"]["done"].as_u64(), j["jobs"]["dead"].as_u64()),
        (Some(0), Some(0)),
        "no job of the off module ran: {j}"
    );
    assert!(
        j["jobs"]["deferred"].as_u64().unwrap_or(0) >= 2,
        "the derive and alert jobs are kept while the module is off: {j}"
    );
    w.set(&w.b, &["roster", "scheduling"])
        .await
        .expect("publish");
    let (st, j) = w
        .call("POST", "/test/timers/run", &w.b.tester, Some(json!({})))
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert!(j["ran"].as_u64().unwrap_or(0) >= 2, "{j}");
    assert_eq!(status(&w, &w.b, &id).await, json!("in_progress"));
}

/// Review D1: the automation runner honours the module wall. A session created while scheduling is on plans its
/// day-before reminder; with scheduling switched off for the tenant, `POST /test/timers/run` runs no part of it (no
/// message, no command): the job is skipped with `automation.module_off`, never dead. Another tenant with the
/// module on gets its reminder job run.
#[tokio::test]
async fn automations_of_an_off_module_do_not_run() {
    let Some(w) = world().await else { return };
    let start = w.s.clock.now(w.a.id) + kernel_api::TimeDelta::days(2);
    for t in [&w.a, &w.b] {
        let coord = w.s.auth.issue(t.id, t.admin.actor, 3600).unwrap();
        let (st, j) = w
            .call(
                "POST",
                "/v1/occurrences",
                &coord,
                Some(json!({
                    "site_id": t.site, "provider_id": Uuid::new_v4(), "beneficiary_id": Uuid::new_v4(),
                    "title": "Algebra", "starts_at": start, "ends_at": start + kernel_api::TimeDelta::hours(1),
                })),
            )
            .await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        // The day before, a minute after the reminder is due.
        w.s.test_clock.set(
            t.id,
            start - kernel_api::TimeDelta::days(1) + kernel_api::TimeDelta::minutes(1),
        );
    }
    w.set(&w.b, &["roster"]).await.expect("publish");
    let (st, off) = w
        .call("POST", "/test/timers/run", &w.b.tester, Some(json!({})))
        .await;
    assert_eq!(st, StatusCode::OK, "{off}");
    let (st, on) = w
        .call("POST", "/test/timers/run", &w.a.tester, Some(json!({})))
        .await;
    assert_eq!(st, StatusCode::OK, "{on}");
    let a = &on["jobs"];
    assert!(
        a["done"].as_u64().unwrap_or(0) + a["dead"].as_u64().unwrap_or(0) >= 1,
        "control: a's reminder ran: {on}"
    );
    let b = &off["jobs"];
    assert_eq!(
        (b["done"].as_u64(), b["dead"].as_u64()),
        (Some(0), Some(0)),
        "nothing of the off module ran or went dead: {off}"
    );
    assert!(
        b["skipped"].as_u64().unwrap_or(0) >= 1,
        "the reminder job was skipped: {off}"
    );
    assert_eq!(
        off["sent"].as_u64(),
        Some(0),
        "no message for the off module: {off}"
    );
    let (_, msgs) = w.call("GET", "/test/messages", &w.b.tester, None).await;
    assert_eq!(
        msgs["items"].as_array().map(Vec::len),
        Some(0),
        "no captured message: {msgs}"
    );
}
