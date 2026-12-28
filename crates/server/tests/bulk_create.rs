//! Bulk create on the bulk route (lane KD4, D18: CSV import) over HTTP on a real database: `POST
//! /v1/bulk/{entity}/create` plans one job whose items are new records, each through the single create's checks
//! (fields, rules, refs, the caller's create access), with one outcome per row. Probes: a file with good and bad rows
//! makes the good ones only, each bad row with its own reasons; a caller who may create none of the table is refused
//! before any job; more rows than the declared ceiling, an item naming an id or inputs, and a module's create are
//! refused; a row naming another agency's site is that row's refusal; the job's status is the sender's only; a
//! replay key answers the same job and makes nothing twice. Refusals follow the positive case on the same data.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, Record, Records, RequestCtx, TenantId, Uuid, Value};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

const IMPORT: &str = "/v1/bulk/learner/create";

struct W {
    db: TestDb,
    s: Shared,
    tenant: TenantId,
    net: Uuid,
    site: Uuid,
    /// A second site of the network, which the coordinator does not manage.
    site_b: Uuid,
    other_site: Uuid,
    coord_id: Uuid,
    /// Tokens: a manager (creates learners), a second manager, a coordinator of the site (edits, never creates
    /// learners), a manager of another agency, and the test admin who runs jobs.
    manager: String,
    manager2: String,
    coord: String,
    other: String,
    admin: String,
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site, site_b) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_org(
        tenant,
        &[(net, None), (site, Some(net)), (site_b, Some(net))],
    )
    .await;
    let ids: Vec<Uuid> = (0..5).map(|_| Uuid::new_v4()).collect();
    db.bootstrap_member(tenant, ActorId(ids[0]), net, "manager", &[net])
        .await;
    db.bootstrap_member(tenant, ActorId(ids[1]), net, "manager", &[net])
        .await;
    db.bootstrap_member(tenant, ActorId(ids[2]), site, "coordinator", &[site])
        .await;
    db.bootstrap_member(tenant, ActorId(ids[4]), net, "test_admin", &[])
        .await;
    let other_tenant = TenantId(Uuid::new_v4());
    db.add_tenant(other_tenant, true).await;
    let other_site = Uuid::new_v4();
    db.add_org(other_tenant, &[(other_site, None)]).await;
    db.bootstrap_member(
        other_tenant,
        ActorId(ids[3]),
        other_site,
        "manager",
        &[other_site],
    )
    .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let m = manifest::tutoring();
    let s = Arc::new(AppState {
        // the widest rates: the off-edge probes are one person's writes, four per such entity, and they grow with the
        // pack (this file does not measure the limits)
        kernel: Arc::new(
            server::edge::widest_rates(m)
                .into_iter()
                .fold(db.kernel(clock.clone()), |k, (key, v)| {
                    k.with_platform_setting(key, v).unwrap()
                }),
        ),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: m,
        occurrence_blueprint: Arc::new(m.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    let tok = |t: TenantId, i: usize| s.auth.issue(t, ActorId(ids[i]), 3600).unwrap();
    let (manager, manager2, coord, other, admin) = (
        tok(tenant, 0),
        tok(tenant, 1),
        tok(tenant, 2),
        tok(other_tenant, 3),
        tok(tenant, 4),
    );
    Some(W {
        db,
        s,
        tenant,
        net,
        site,
        site_b,
        other_site,
        coord_id: ids[2],
        manager,
        manager2,
        coord,
        other,
        admin,
    })
}

impl W {
    async fn call(
        &self,
        method: &str,
        path: &str,
        tok: &str,
        key: Option<&str>,
        body: Option<J>,
    ) -> (StatusCode, J) {
        self.call_for(method, path, tok, None, key, body).await
    }

    /// `call`, with `X-Acting-For: for_whom` when given.
    async fn call_for(
        &self,
        method: &str,
        path: &str,
        tok: &str,
        for_whom: Option<Uuid>,
        key: Option<&str>,
        body: Option<J>,
    ) -> (StatusCode, J) {
        let mut b = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {tok}"));
        if let Some(k) = key {
            b = b.header("idempotency-key", k);
        }
        if let Some(a) = for_whom {
            b = b.header("x-acting-for", a.to_string());
        }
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

    async fn run_jobs(&self) {
        let (st, j) = self
            .call("POST", "/test/timers/run", &self.admin, None, None)
            .await;
        assert!(st.is_success(), "{st} {j}");
        assert_eq!(
            (&j["jobs"]["dead"], &j["jobs"]["retried"]),
            (&json!(0), &json!(0)),
            "job failures: {j}"
        );
    }

    async fn learners(&self) -> i64 {
        self.db.count(self.tenant, "learners").await
    }

    fn row(&self, first: &str, last: &str, level: &str) -> J {
        json!({ "fields": { "first_name": first, "last_name": last, "site_id": self.site, "level": level } })
    }
}

fn items(rows: Vec<J>) -> J {
    json!({ "items": rows })
}

/// A file of good and bad rows: the good rows are made (each outcome names its new record, readable as the caller),
/// each bad row is refused with every reason the single create would answer, and makes nothing.
#[tokio::test]
async fn an_import_makes_the_good_rows_and_explains_each_bad_one() {
    let Some(w) = world().await else { return };
    let before = w.learners().await;
    let rows = vec![
        w.row("Ada", "Lovelace", "middle"),
        // Too short a first name and a level that is not an option: both reasons, one row.
        w.row("A", "Turing", "college"),
        w.row("Grace", "Hopper", "high"),
        // An empty optional cell (CSV) is no value, as on the records edge.
        json!({ "fields": { "first_name": "Ada", "last_name": "Byron", "site_id": w.site, "level": "adult",
                            "email": "" } }),
        // Another agency's site: a reference the caller cannot see.
        json!({ "fields": { "first_name": "Alan", "last_name": "Kay", "site_id": w.other_site, "level": "adult" } }),
        // A field the create does not take.
        json!({ "fields": { "first_name": "Edsger", "last_name": "Dijkstra", "site_id": w.site, "level": "adult",
                            "status": "archived" } }),
        // An id of the caller's choosing.
        json!({ "fields": { "id": Uuid::new_v4(), "first_name": "Barbara", "last_name": "Liskov",
                            "site_id": w.site, "level": "adult" } }),
    ];
    let (st, job) = w
        .call("POST", IMPORT, &w.manager, None, Some(items(rows)))
        .await;
    assert_eq!(st, StatusCode::ACCEPTED, "{job}");
    assert_eq!(
        (&job["command"], &job["total"], &job["processed"]),
        (&json!("create"), &json!(7), &json!(0)),
        "{job}"
    );
    assert_eq!(
        w.learners().await,
        before,
        "a row was made before the job ran"
    );
    w.run_jobs().await;
    let (st, job) = w
        .call(
            "GET",
            &format!("/v1/bulk/learner/jobs/{}", job["id"].as_str().unwrap()),
            &w.manager,
            None,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{job}");
    assert_eq!(
        (&job["state"], &job["processed"]),
        (&json!("done"), &json!(7)),
        "{job}"
    );
    let r = job["results"].as_array().unwrap();
    let outcome = |i: usize| r[i]["outcome"].as_str().unwrap().to_string();
    let codes = |i: usize| -> Vec<String> {
        let mut c: Vec<String> = r[i]["errors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["code"].as_str().unwrap().to_string())
            .collect();
        c.sort();
        c
    };
    // Row 6 (an id of the caller's choosing) first: its mutation fails here, on this message alone.
    assert_eq!(
        (outcome(6), r[6]["errors"][0]["code"].as_str()),
        ("refused".to_string(), Some("field.not_creatable")),
        "the row with its own id was taken: {job}"
    );
    assert_eq!(
        (0..7).map(outcome).collect::<Vec<_>>(),
        ["ok", "refused", "ok", "ok", "refused", "refused", "refused"],
        "each row's outcome: {job}"
    );
    assert_eq!(codes(1).len(), 2, "both reasons of row 1: {job}");
    assert!(
        codes(1).iter().all(|c| c.starts_with("field.")),
        "row 1: {job}"
    );
    assert_eq!(codes(4), ["field.ref_not_found"], "row 4: {job}");
    assert_eq!(codes(5), ["field.not_creatable"], "row 5: {job}");
    assert_eq!(codes(6), ["field.not_creatable"], "row 6: {job}");
    assert_eq!(
        w.learners().await,
        before + 3,
        "only the good rows were made"
    );
    for (i, name) in [(0, "Lovelace"), (2, "Hopper"), (3, "Byron")] {
        let id = r[i]["id"].as_str().unwrap();
        let (st, j) = w
            .call(
                "GET",
                &format!("/v1/records/learner/{id}"),
                &w.manager,
                None,
                None,
            )
            .await;
        assert_eq!((st, &j["last_name"]), (StatusCode::OK, &json!(name)), "{j}");
        if name == "Byron" {
            assert_eq!(j["email"], J::Null, "an empty cell is no value: {j}");
        }
    }
}

/// Who may import, and how much: a caller who may create no learner (a coordinator, another agency) is refused before
/// any job; the ceiling is `bulk.create_max_items`; items carry fields only; the job is the sender's alone; a replay
/// key answers the same job and makes nothing twice.
#[tokio::test]
async fn who_imports_how_much_and_replay() {
    let Some(w) = world().await else { return };
    let rows = || items(vec![w.row("Ada", "Lovelace", "middle")]);
    let (st, job) = w
        .call("POST", IMPORT, &w.manager, Some("import-1"), Some(rows()))
        .await;
    assert_eq!(st, StatusCode::ACCEPTED, "{job}");
    let n = w.db.jobs(w.tenant).await.len();
    // The coordinator edits learners but creates none: refused before any job.
    let (st, j) = w.call("POST", IMPORT, &w.coord, None, Some(rows())).await;
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::FORBIDDEN, &json!("access.forbidden")),
        "coordinator imports learners: {j}"
    );
    assert_eq!(
        w.db.jobs(w.tenant).await.len(),
        n,
        "a refused import planned a job"
    );
    // Another agency's manager imports into their own agency only: the job is theirs (unseen here), and its rows,
    // naming this agency's site, make nothing here.
    let (st, theirs) = w.call("POST", IMPORT, &w.other, None, Some(rows())).await;
    assert_eq!(st, StatusCode::ACCEPTED, "{theirs}");
    assert_eq!(
        w.db.jobs(w.tenant).await.len(),
        n,
        "another agency's import planned a job here"
    );
    let theirs = format!("/v1/bulk/learner/jobs/{}", theirs["id"].as_str().unwrap());
    let (st, j) = w.call("GET", &theirs, &w.manager, None, None).await;
    assert_eq!(
        st,
        StatusCode::NOT_FOUND,
        "another agency's import read here: {j}"
    );
    // The ceiling (500 by default) and the shape of an item.
    let many: Vec<J> = (0..501)
        .map(|i| w.row(&format!("Pupil{i}"), "Many", "high"))
        .collect();
    let (st, j) = w
        .call("POST", IMPORT, &w.manager, None, Some(items(many)))
        .await;
    assert_eq!(
        (st, &j["code"], &j["params"]["max"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("bulk.item_count"),
            &json!(500)
        ),
        "an import over the ceiling: {j}"
    );
    let fifty: Vec<J> = (0..50)
        .map(|i| w.row(&format!("Pupil{i}"), "Many", "high"))
        .collect();
    let (st, j) = w
        .call("POST", IMPORT, &w.manager, None, Some(items(fifty)))
        .await;
    assert_eq!(st, StatusCode::ACCEPTED, "fifty rows: {j}");
    for bad in [
        json!({ "id": Uuid::new_v4(), "fields": {} }),
        json!({ "inputs": { "reason": "x" }, "fields": {} }),
        json!("Ada,Lovelace"),
    ] {
        let (st, j) = w
            .call(
                "POST",
                IMPORT,
                &w.manager,
                None,
                Some(items(vec![bad.clone()])),
            )
            .await;
        assert_eq!(
            (st, &j["code"]),
            (StatusCode::UNPROCESSABLE_ENTITY, &json!("field.wrong_type")),
            "{bad}: {j}"
        );
    }
    // The status is the sender's only.
    let path = format!("/v1/bulk/learner/jobs/{}", job["id"].as_str().unwrap());
    let (st, _) = w.call("GET", &path, &w.manager, None, None).await;
    assert_eq!(st, StatusCode::OK);
    for tok in [&w.manager2, &w.coord, &w.other] {
        let (st, j) = w.call("GET", &path, tok, None, None).await;
        assert_eq!(
            st,
            StatusCode::NOT_FOUND,
            "another caller reads the import: {j}"
        );
    }
    // Replay: the same key and rows answer the same job; other rows under that key are refused.
    let (st, again) = w
        .call("POST", IMPORT, &w.manager, Some("import-1"), Some(rows()))
        .await;
    assert_eq!(
        (st, &again["id"]),
        (StatusCode::ACCEPTED, &job["id"]),
        "{again}"
    );
    let (st, j) = w
        .call(
            "POST",
            IMPORT,
            &w.manager,
            Some("import-1"),
            Some(items(vec![w.row("Grace", "Hopper", "high")])),
        )
        .await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("command.replay_mismatch")
        ),
        "other rows under a used key: {j}"
    );
    let before = w.learners().await;
    w.run_jobs().await;
    assert_eq!(
        w.learners().await,
        before + 51,
        "the replayed import made its row twice"
    );
}

/// ADR 048 decision 3: a file of people is not kept once its job has ended. The status still reads, and the key still
/// tells the same file from another.
#[tokio::test]
async fn an_ended_import_keeps_nobody() {
    let Some(w) = world().await else { return };
    let file = |last: &str| {
        items(vec![
            w.row("Ada", last, "middle"),
            w.row("", "Quillfeather", "x"),
        ])
    };
    let send = async |last: &str| {
        w.call("POST", IMPORT, &w.manager, Some("k"), Some(file(last)))
            .await
    };
    let (_, job) = send("Featherquill").await;
    let kept = async |word: &str| w.db.holding(w.tenant, "jobs", word).await;
    let k = &w.s.kernel;
    // Before it runs, nothing is let go.
    k.purge_copies(w.tenant).await.unwrap();
    assert_eq!(
        kept("Featherquill").await,
        1,
        "AN IMPORT LOST ITS ROWS BEFORE IT RAN"
    );
    w.run_jobs().await;
    let path = format!("/v1/bulk/learner/jobs/{}", job["id"].as_str().unwrap());
    let status = async || w.call("GET", &path, &w.manager, None, None).await;
    let before = status().await;
    assert_eq!(before.1["state"], "done", "{before:?}");
    let other = w.db.jobs(w.tenant).await.len();
    k.purge_copies(w.tenant).await.unwrap();
    for name in ["Featherquill", "Quillfeather"] {
        assert_eq!(kept(name).await, 0, "AN ENDED IMPORT KEEPS ITS PEOPLE");
    }
    assert_eq!(status().await, before);
    assert_eq!(k.purge_copies(w.tenant).await.unwrap(), 0, "emptied twice");
    let (st, again) = send("Featherquill").await;
    assert_eq!((st, &again["id"]), (StatusCode::ACCEPTED, &job["id"]));
    let (_, j) = send("Other").await;
    assert_eq!(
        j["code"], "command.replay_mismatch",
        "ANOTHER FILE GOT THE ANSWER OF THE FIRST"
    );
    assert_eq!(w.db.jobs(w.tenant).await.len(), other);
}

/// Review of the memberships edge (D18 note): an import of memberships runs every row through the single write's
/// membership checks, as the sender: reach, no self-grant, children only on a guardian role. A coordinator's file
/// with one good row and four bad ones makes the good one only, each bad row with the single write's reason.
#[tokio::test]
async fn an_import_of_memberships_meets_every_membership_check() {
    let Some(w) = world().await else { return };
    let (new1, new2) = (Uuid::new_v4(), Uuid::new_v4());
    let row = |actor: Uuid, unit: Uuid, role: &str, scope: Vec<Uuid>, children: Vec<Uuid>| {
        json!({ "fields": { "actor_id": actor, "org_unit_id": unit, "role": role, "scope": scope,
                            "children": children } })
    };
    let rows = vec![
        row(new1, w.site, "tutor", vec![], vec![]),
        // Their own membership.
        row(w.coord_id, w.site, "tutor", vec![], vec![]),
        // Children on a role that carries no guardian authority.
        row(new2, w.site, "tutor", vec![], vec![new1]),
        // Beyond the coordinator's reach: a role above their own, at their own site. (Scoped to the whole network it
        // would now be refused by `ref: org_unit` on scope first, G-PCA-9, as the next row is on org_unit_id.)
        row(new2, w.site, "manager", vec![], vec![]),
        // At the network unit, outside their org reach (G-PCA2-9b): `ref: org_unit` answers first, as for a unit
        // nobody holds (hidden = unknown). Before the ref this row was membership.beyond_reach.
        row(new2, w.net, "coordinator", vec![w.net], vec![]),
    ];
    let before = w.db.count(w.tenant, "memberships").await;
    let (st, job) = w
        .call(
            "POST",
            "/v1/bulk/membership/create",
            &w.coord,
            None,
            Some(items(rows)),
        )
        .await;
    assert_eq!(st, StatusCode::ACCEPTED, "{job}");
    w.run_jobs().await;
    let (st, job) = w
        .call(
            "GET",
            &format!("/v1/bulk/membership/jobs/{}", job["id"].as_str().unwrap()),
            &w.coord,
            None,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{job}");
    let r = job["results"].as_array().unwrap();
    let code = |i: usize| r[i]["code"].as_str().unwrap_or("ok").to_string();
    assert_eq!(
        (0..5).map(code).collect::<Vec<_>>(),
        [
            "ok",
            "membership.self_grant",
            "membership.children_role",
            "membership.beyond_reach",
            "field.ref_not_found"
        ],
        "each imported membership meets the single write's checks: {job}"
    );
    assert_eq!(
        w.db.count(w.tenant, "memberships").await,
        before + 1,
        "only the good row was made"
    );
}

/// Review of the bulk create (MUST 1 and 2): the bulk route serves the entities of the records edge only, and writes
/// nothing a module owns. A delegation (off the edge: a coordinator would create one for themselves to act as an
/// admin) answers like an unknown entity, and so does every blueprint the manifest keeps off the edge, by entity and
/// by table, on create and on a command; a module's create (occurrences) is `record.module_only`. Nothing is planned
/// for any of them. The off-edge list is read from the manifest, not named here, so a blueprint that moves onto the
/// edge (period, D7/D8) leaves the probe and one that leaves the edge joins it.
#[tokio::test]
async fn the_bulk_route_writes_only_what_the_records_edge_serves() {
    let Some(w) = world().await else { return };
    let jobs = w.db.jobs(w.tenant).await.len();
    let off_edge: Vec<&manifest::Blueprint> =
        w.s.manifest
            .blueprints
            .iter()
            .filter(|b| !b.generic_api)
            .collect();
    assert!(
        off_edge.iter().any(|b| b.entity == "delegation"),
        "the probe needs the delegation off the edge"
    );
    let mut probes = vec![(
        "/v1/bulk/delegation/create".to_string(),
        json!({ "items": [ { "fields": { "actor_id": w.coord_id, "subject_id": Uuid::new_v4(),
                                          "org_unit_id": w.site } } ] }),
    )];
    for b in &off_edge {
        // A command the blueprint declares, else any name: without the filter an undeclared one answers
        // `command.unknown`, a different answer, so the command path is probed either way.
        let command = b.commands.keys().next().map_or("archive", String::as_str);
        for name in [b.entity.as_str(), b.table.as_str()] {
            probes.push((
                format!("/v1/bulk/{name}/create"),
                json!({ "items": [ { "fields": { "actor_id": w.coord_id } } ] }),
            ));
            probes.push((
                format!("/v1/bulk/{name}/{command}"),
                json!({ "items": [ { "id": Uuid::new_v4() } ] }),
            ));
        }
    }
    for (path, body) in probes {
        let path = path.as_str();
        let (st, j) = w.call("POST", path, &w.coord, None, Some(body)).await;
        assert_eq!(
            (st, &j["code"]),
            (StatusCode::UNPROCESSABLE_ENTITY, &json!("entity.unknown")),
            "the bulk route serves an entity off the records edge: {path} {j}"
        );
    }
    let (st, j) = w
        .call(
            "POST",
            "/v1/bulk/occurrence/create",
            &w.manager,
            None,
            Some(json!({ "items": [ { "fields": { "site_id": w.site } } ] })),
        )
        .await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("record.module_only")
        ),
        "a module's create in bulk: {j}"
    );
    assert_eq!(
        w.db.jobs(w.tenant).await.len(),
        jobs,
        "a refused bulk planned a job"
    );
}

/// Review of the bulk create (decided, defence in depth; kd4 #12): a delegation lends its subject's roles, so a user
/// writes one only over a subject within their reach, to an actor who is themselves or within their reach, never a
/// person to themselves, and nobody (an admin neither) delegates a tenant-wide admin. A coordinator probing an admin's
/// id gets the answer an unknown id gets. Acting for a subject who became a tenant-wide admin after the delegation was
/// written is refused at the door.
#[tokio::test]
async fn a_delegation_lends_no_more_than_the_writer_may_grant() {
    let Some(w) = world().await else { return };
    let (admin, admin2, tutor_here, tutor_there, there) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        w.site_b,
    );
    for a in [admin, admin2] {
        w.db.bootstrap_member(w.tenant, ActorId(a), w.net, "coordinator", &[w.net])
            .await;
    }
    w.db.bootstrap_member(w.tenant, ActorId(tutor_here), w.site, "tutor", &[])
        .await;
    w.db.bootstrap_member(w.tenant, ActorId(tutor_there), there, "tutor", &[])
        .await;
    let coord = RequestCtx::user(w.tenant, ActorId(w.coord_id));
    let admin_ctx = RequestCtx::user(w.tenant, ActorId(admin));
    let delegate = |actor: Uuid, subject: Uuid| {
        Record::from([
            ("actor_id".into(), Value::Uuid(actor)),
            ("subject_id".into(), Value::Uuid(subject)),
            ("org_unit_id".into(), Value::Uuid(w.site)),
        ])
    };
    let code = |r: Result<Record, kernel_api::PortError>| match r {
        Ok(_) => "ok".to_string(),
        Err(e) => e.reason().code,
    };
    // The whole refusal (variant, so status, and code, params, also): an oracle in any part of it shows here.
    let whole = |r: Result<Record, kernel_api::PortError>| match r {
        Ok(_) => "ok".to_string(),
        Err(e) => format!("{e:?}"),
    };
    let k = &w.s.kernel;
    let me = w.coord_id;
    assert_eq!(
        code(
            k.create(&coord, "delegations", delegate(me, tutor_here))
                .await
        ),
        "ok",
        "a coordinator acts for a tutor of their site"
    );
    // A row every delegation check refuses (an admin, beyond reach, delegated to themselves): refused whichever
    // single check is lost, so only losing the whole delegation check lets it through.
    assert_ne!(
        code(
            k.create(&coord, "delegations", delegate(admin, admin))
                .await
        ),
        "ok",
        "a delegation every check refuses was written"
    );
    assert_eq!(
        code(
            k.create(&coord, "delegations", delegate(me, tutor_there))
                .await
        ),
        "membership.beyond_reach",
        "a coordinator acts for a tutor of another site"
    );
    let unknown = whole(
        k.create(&coord, "delegations", delegate(me, Uuid::new_v4()))
            .await,
    );
    assert!(
        unknown.contains("membership.beyond_reach"),
        "a coordinator acts for a person of no membership: {unknown}"
    );
    assert_eq!(
        code(
            k.create(&coord, "delegations", delegate(tutor_there, tutor_here))
                .await
        ),
        "membership.beyond_reach",
        "a coordinator lends a tutor of their site to a tutor of another site"
    );
    assert_eq!(
        code(
            k.create(&coord, "delegations", delegate(tutor_here, tutor_here))
                .await
        ),
        "delegation.same_person",
        "a coordinator delegates a tutor to themselves"
    );
    assert_eq!(
        code(
            k.create(&admin_ctx, "delegations", delegate(me, tutor_there))
                .await
        ),
        "ok",
        "an admin lends any tutor to a coordinator"
    );
    assert_eq!(
        code(
            k.create(&admin_ctx, "delegations", delegate(me, admin2))
                .await
        ),
        "delegation.admin_subject",
        "an admin delegates a tenant-wide admin"
    );
    // The admin probe, last: an outsider learns nothing from an admin's id.
    assert_eq!(
        whole(k.create(&coord, "delegations", delegate(me, admin)).await),
        unknown,
        "a coordinator probing an admin's id gets the unknown id's answer"
    );

    // At the door: the delegation written above lets the coordinator act for the tutor until the tutor becomes a
    // tenant-wide admin; from then on it lends nothing.
    let for_tutor = RequestCtx::on_behalf(w.tenant, ActorId(me), ActorId(tutor_here));
    let acting = |r: Result<Vec<Record>, kernel_api::PortError>| match r {
        Ok(_) => "ok".to_string(),
        Err(e) => e.reason().code,
    };
    assert_eq!(
        acting(k.list(&for_tutor, "learners", Default::default()).await),
        "ok",
        "a coordinator acts for a tutor through a delegation"
    );
    w.db.bootstrap_member(
        w.tenant,
        ActorId(tutor_here),
        w.net,
        "coordinator",
        &[w.net],
    )
    .await;
    assert_eq!(
        acting(k.list(&for_tutor, "learners", Default::default()).await),
        "auth.acting_for_not_allowed",
        "a delegation lends nothing once its subject is a tenant-wide admin"
    );
}

/// Review of the bulk create (SHOULD, kd4 #12): a bulk job sent acting for someone carries the acting-for check to
/// every chunk it runs, with the sender's own access (the principal is the sender; the subject is whom they act for).
/// A coordinator who acts for a tutor of their site, through a delegation with an end, imports a membership: it is
/// made. A job sent while the delegation holds and run after its end writes nothing.
#[tokio::test]
async fn an_import_sent_acting_for_someone_holds_only_while_the_delegation_lasts() {
    let Some(w) = world().await else { return };
    let tutor = Uuid::new_v4();
    w.db.bootstrap_member(w.tenant, ActorId(tutor), w.site, "tutor", &[])
        .await;
    let until = w.s.clock.now(w.tenant) + chrono::TimeDelta::hours(1);
    w.s.kernel
        .create(
            &RequestCtx::user(w.tenant, ActorId(w.coord_id)),
            "delegations",
            Record::from([
                ("actor_id".into(), Value::Uuid(w.coord_id)),
                ("subject_id".into(), Value::Uuid(tutor)),
                ("org_unit_id".into(), Value::Uuid(w.site)),
                ("until".into(), Value::Time(until)),
            ]),
        )
        .await
        .unwrap();
    let import = |person: Uuid| {
        items(vec![
            json!({ "fields": { "actor_id": person, "org_unit_id": w.site,
                                         "role": "tutor", "scope": [], "children": [] } }),
        ])
    };
    let path = "/v1/bulk/membership/create";
    let before = w.db.count(w.tenant, "memberships").await;
    let (st, job) = w
        .call_for(
            "POST",
            path,
            &w.coord,
            Some(tutor),
            None,
            Some(import(Uuid::new_v4())),
        )
        .await;
    assert_eq!(
        st,
        StatusCode::ACCEPTED,
        "a coordinator imports while acting for a tutor: {job}"
    );
    w.run_jobs().await;
    assert_eq!(
        w.db.count(w.tenant, "memberships").await,
        before + 1,
        "an import sent acting for a tutor made its row"
    );
    // Sent while the delegation holds, run after it ended: judged again at run time, it writes nothing.
    let (st, job) = w
        .call_for(
            "POST",
            path,
            &w.coord,
            Some(tutor),
            None,
            Some(import(Uuid::new_v4())),
        )
        .await;
    assert_eq!(st, StatusCode::ACCEPTED, "{job}");
    w.s.test_clock
        .advance(w.tenant, chrono::TimeDelta::hours(2));
    let (st, j) = w
        .call("POST", "/test/timers/run", &w.admin, None, None)
        .await;
    assert!(st.is_success(), "{st} {j}");
    assert_eq!(
        w.db.count(w.tenant, "memberships").await,
        before + 1,
        "a job sent acting for someone wrote after the delegation ended"
    );
    let job = format!("/v1/bulk/membership/jobs/{}", job["id"].as_str().unwrap());
    let (st, j) = w.call("GET", &job, &w.coord, None, None).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        (&j["state"], &j["processed"]),
        (&json!("dead"), &json!(0)),
        "a job whose delegation ended ran an item: {j}"
    );
}

/// REV review of lane KD4b's bulk create (M2): whether a person is a tenant-wide admin must read every membership of
/// theirs. A person given as many site memberships as one read takes (`kernel.memberships_read_max`), and then a
/// tenant-wide admin one (sorting last), is delegated by nobody (a coordinator of that site, whose reach count sees the
/// network row; a tenant-wide admin, whom only the refusal of a cut read stops) and acted for by nobody through a
/// delegation planted beforehand (the door reads one row past the limit and fails closed when the read is cut).
#[tokio::test]
async fn a_person_with_more_memberships_than_one_read_is_never_lent() {
    let Some(w) = world().await else { return };
    let max = manifest::core_registry()
        .iter()
        .find(|d| d.key == "kernel.memberships_read_max")
        .and_then(|d| d.default.as_u64())
        .unwrap();
    let p = Uuid::new_v4();
    w.db.exec(&format!(
        "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope) \
         SELECT '{t}', gen_random_uuid(), '{p}', '{site}', 'tutor', '[]' FROM generate_series(1, {max}); \
         INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope) \
         VALUES ('{t}', 'ffffffff-ffff-4fff-bfff-ffffffffffff', '{p}', '{net}', 'coordinator', '[\"{net}\"]'); \
         INSERT INTO delegations (tenant_id, id, actor_id, subject_id, org_unit_id) \
         VALUES ('{t}', gen_random_uuid(), '{c}', '{p}', '{site}');",
        t = w.tenant.0,
        site = w.site,
        net = w.net,
        c = w.coord_id,
    ))
    .await;
    let k = &w.s.kernel;
    let r = k
        .create(
            &RequestCtx::user(w.tenant, ActorId(w.coord_id)),
            "delegations",
            Record::from([
                ("actor_id".into(), Value::Uuid(w.coord_id)),
                ("subject_id".into(), Value::Uuid(p)),
                ("org_unit_id".into(), Value::Uuid(w.site)),
            ]),
        )
        .await;
    assert_eq!(
        r.err().map(|e| e.reason().code).as_deref(),
        Some("membership.beyond_reach"),
        "a coordinator delegates an admin whose admin row is past one read"
    );
    // A tenant-wide admin reaches every membership of the person, so the reach count finds nothing outside their
    // scope: only the refusal of a cut read keeps the admin check from judging a partial list (kd4 #15).
    let admin = Uuid::new_v4();
    w.db.bootstrap_member(w.tenant, ActorId(admin), w.net, "coordinator", &[w.net])
        .await;
    let r = k
        .create(
            &RequestCtx::user(w.tenant, ActorId(admin)),
            "delegations",
            Record::from([
                ("actor_id".into(), Value::Uuid(w.coord_id)),
                ("subject_id".into(), Value::Uuid(p)),
                ("org_unit_id".into(), Value::Uuid(w.site)),
            ]),
        )
        .await;
    assert_eq!(
        r.err().map(|e| e.reason().code).as_deref(),
        Some("membership.beyond_reach"),
        "an admin delegates a person whose admin row is past one read"
    );
    let r = k
        .list(
            &RequestCtx::on_behalf(w.tenant, ActorId(w.coord_id), ActorId(p)),
            "learners",
            Default::default(),
        )
        .await;
    assert_eq!(
        r.err().map(|e| e.reason().code).as_deref(),
        Some("auth.acting_for_not_allowed"),
        "a coordinator acts for an admin whose admin row is past one read"
    );
}
