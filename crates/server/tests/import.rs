//! A file of people (k-import-sheet) through the bulk create, over HTTP on a real database: a 500-row file makes its good
//! rows and names each bad one; its preview answers the same and makes nothing; a duplicate is what the agency says it
//! is, and a person the importer does not see is never told of; the row limit is the platform's, lowered by the agency.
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

struct W {
    s: Shared,
    db: TestDb,
    tenant: TenantId,
    /// Sites under one network; the coordinator manages the first only.
    sites: Vec<Uuid>,
    manager: String,
    /// Coordinates the first site only.
    coordinator: String,
    /// The test admin, who runs jobs.
    runner: String,
    /// Sets the agency's settings.
    admin: RequestCtx,
}

async fn world() -> Option<W> {
    let man = manifest::tutoring();
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    let net = Uuid::new_v4();
    let sites: Vec<Uuid> = (0..4).map(|_| Uuid::new_v4()).collect();
    db.add_tenant(tenant, true).await;
    let mut org = vec![(net, None, "Network")];
    for (site, name) in sites.iter().zip(["North", "South", "East", "West"]) {
        org.push((*site, Some(net), name));
    }
    db.add_org_named(tenant, &org).await;
    let [m, c, r, admin] = [(); 4].map(|()| Uuid::new_v4());
    db.bootstrap_member(tenant, ActorId(m), net, "manager", &[net])
        .await;
    db.bootstrap_member(tenant, ActorId(c), sites[0], "coordinator", &[sites[0]])
        .await;
    db.bootstrap_admin(tenant, ActorId(admin), net, &[net])
        .await;
    db.bootstrap_member(tenant, ActorId(r), net, "test_admin", &[])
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
    let token = |t, a| s.auth.issue(t, ActorId(a), 3600).unwrap();
    let manager = token(tenant, m);
    let coordinator = token(tenant, c);
    let runner = token(tenant, r);
    Some(W {
        s,
        db,
        tenant,
        sites,
        manager,
        coordinator,
        runner,
        admin: RequestCtx::user(tenant, ActorId(admin)),
    })
}

impl W {
    async fn call(&self, method: &str, path: &str, tok: &str, body: Option<J>) -> (StatusCode, J) {
        self.keyed(method, path, tok, None, body).await
    }
    async fn keyed(
        &self,
        method: &str,
        path: &str,
        tok: &str,
        key: Option<&str>,
        body: Option<J>,
    ) -> (StatusCode, J) {
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {tok}"))
            .header("content-type", "application/json");
        if let Some(k) = key {
            req = req.header("idempotency-key", k);
        }
        let req = req
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
            .unwrap();
        let res = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }
    async fn set(&self, key: &str, v: J) {
        let k = &self.s.kernel;
        k.set_tenant_setting(&self.admin, key, v).await.unwrap();
    }
    /// Creates a person at `site`; the whole answer.
    async fn make(&self, tok: &str, site: usize, kind: &str, more: J) -> (StatusCode, J) {
        let mut body = json!({ "site_id": self.sites[site], "first_name": "Tia", "last_name": "Field", "kind": kind });
        body.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        self.call("POST", "/v1/records/individual", tok, Some(body))
            .await
    }
    fn row(&self, first: &str, last: &str, more: J) -> J {
        let mut f = json!({ "site_id": self.sites[0], "kind": "learner", "first_name": first, "last_name": last });
        f.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        json!({ "fields": f })
    }
    /// Sends the file, runs its job to the end and reads it.
    async fn import(&self, tok: &str, rows: &[J], preview: bool) -> J {
        self.import_into("individual", tok, rows, preview).await
    }
    async fn import_into(&self, entity: &str, tok: &str, rows: &[J], preview: bool) -> J {
        let path = format!("/v1/bulk/{entity}/create?dry_run={preview}");
        let (st, job) = self
            .call("POST", &path, tok, Some(json!({ "items": rows })))
            .await;
        assert_eq!(st, StatusCode::ACCEPTED, "{job}");
        let path = format!("/v1/bulk/{entity}/jobs/{}", job["id"].as_str().unwrap());
        for _ in 0..40 {
            let (st, j) = self
                .call("POST", "/test/timers/run", &self.runner, None)
                .await;
            assert!(st.is_success(), "{j}");
            let (_, job) = self.call("GET", &path, tok, None).await;
            if job["state"] == "done" {
                return job;
            }
        }
        panic!("the import never ended");
    }
    async fn people(&self) -> i64 {
        self.db.count(self.tenant, "individuals").await
    }
}

/// Each row's refusal code, `ok` for one that passed.
fn codes(job: &J) -> Vec<String> {
    let rows = job["results"].as_array().unwrap();
    rows.iter()
        .map(|r| r["code"].as_str().unwrap_or("ok").to_string())
        .collect()
}

/// Five hundred rows, three in each fifty wrong in their own way; the first sixty (more than one run takes) tried first.
#[tokio::test]
async fn a_large_file_makes_its_good_rows_and_names_the_bad_ones() {
    let Some(w) = world().await else { return };
    let rows: Vec<J> = (0..500)
        .map(|i| match i % 50 {
            7 => w.row(&format!("N{i}"), "Field", json!({ "email": "no address" })),
            8 => w.row(&format!("N{i}"), "Field", json!({ "gender": "unheard of" })),
            9 => w.row("", "Field", json!({})),
            _ => w.row(&format!("N{i}"), "Field", json!({})),
        })
        .collect();
    let before = w.people().await;
    let tried = w.import(&w.manager, &rows[..60], true).await;
    assert_eq!(w.people().await, before, "PREVIEW: it made people");
    assert_eq!(
        (
            &tried["preview"],
            &tried["processed"],
            &tried["results"][0]["id"]
        ),
        (&json!(true), &json!(60), &J::Null),
        "a preview names no record"
    );
    let done = w.import(&w.manager, &rows, false).await;
    assert_eq!(
        codes(&tried),
        codes(&done)[..60],
        "the preview said otherwise"
    );
    assert_eq!(w.people().await, before + 470, "only the good rows");
    for (i, r) in done["results"].as_array().unwrap().iter().enumerate() {
        let field = match i % 50 {
            7 => json!("email"),
            8 => json!("gender"),
            9 => json!("first_name"),
            _ => J::Null,
        };
        assert_eq!(r["params"]["field"], field, "row {i}: {r}");
    }
}

/// A duplicate: equal in every field the agency lists to an earlier row that passed, or to a person the importer sees.
#[tokio::test]
async fn a_duplicate_is_what_the_agency_says_it_is() {
    let Some(w) = world().await else { return };
    w.set(
        "people.create_pupil_roles",
        json!(["manager", "coordinator"]),
    )
    .await;
    let born = |d: &str| json!({ "birth_date": d });
    let seen = json!({ "first_name": "Ola", "last_name": "Known", "birth_date": "2011-02-03" });
    let (st, j) = w.make(&w.manager, 0, "learner", seen).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let hidden = json!({ "first_name": "Uma", "last_name": "Hidden", "birth_date": "2012-02-03" });
    let (st, j) = w.make(&w.manager, 1, "learner", hidden).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let bad = json!({ "birth_date": "2010-01-01", "email": "no address" });
    let rows = [
        w.row("Ada", "Twice", born("2010-05-05")),
        w.row(" ada", "TWICE", born("2010-05-05")),
        w.row("Ada", "Twice", born("2010-05-06")),
        w.row("Ada", "Twice", json!({})),
        w.row("Ada", "Twice", json!({})),
        w.row("ola", "known", born("2011-02-03")),
        w.row("Uma", "Hidden", born("2012-02-03")),
        // A refused row makes nobody: the next one like it is the first.
        w.row("Eva", "Fixed", bad),
        w.row("Eva", "Fixed", born("2010-01-01")),
    ];
    let twice = "individual.import_duplicate";
    for preview in [true, false] {
        let job = w.import(&w.coordinator, &rows, preview).await;
        let got = codes(&job);
        assert_eq!(got[1], twice, "IN THE FILE: {job}");
        assert_eq!(
            job["results"][1]["params"]["like_item"],
            json!(0),
            "IN THE FILE, its first row: {job}"
        );
        assert_eq!(got[5], twice, "ALREADY THERE: {job}");
        assert_eq!(job["results"][5]["params"], json!({}), "{job}");
        assert_eq!(got[6], "ok", "TOLD OF SOMEONE HIDDEN: {job}");
        assert_eq!(
            (got[7] != "ok", got[8].as_str()),
            (true, "ok"),
            "AFTER A REFUSED ROW: {job}"
        );
        assert_eq!(
            (&*got[0], &*got[2], &*got[3], &*got[4]),
            ("ok", "ok", "ok", "ok"),
            "{job}"
        );
    }
    // The agency compares by name only, then not at all.
    w.set("person.import_duplicates", json!(["last_name"]))
        .await;
    let rows = [
        w.row("Zed", "New", json!({})),
        w.row("Zoe", "New", json!({})),
    ];
    let job = w.import(&w.coordinator, &rows, true).await;
    assert_eq!(codes(&job), ["ok", twice], "{job}");
    w.set("person.import_duplicates", json!([])).await;
    let job = w.import(&w.coordinator, &rows, true).await;
    assert_eq!(codes(&job), ["ok", "ok"], "{job}");
}

/// The import sent under its preview's idempotency key is refused, not answered with the preview's job: it would say that
/// everybody was added and add nobody.
#[tokio::test]
async fn a_previews_key_does_not_answer_for_the_import() {
    let Some(w) = world().await else { return };
    let rows = json!({ "items": [w.row("Ada", "Once", json!({}))] });
    let send = async |preview: bool| {
        let path = format!("/v1/bulk/individual/create?dry_run={preview}");
        w.keyed(
            "POST",
            &path,
            &w.manager,
            Some("file-1"),
            Some(rows.clone()),
        )
        .await
    };
    let (st, tried) = send(true).await;
    assert_eq!(st, StatusCode::ACCEPTED, "{tried}");
    let (st, again) = send(true).await;
    assert_eq!((st, &again["id"]), (StatusCode::ACCEPTED, &tried["id"]));
    let (st, j) = send(false).await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("command.replay_mismatch")
        ),
        "PREVIEW'S KEY: {j}"
    );
}

/// What a file may be: the agency's columns and row limit, told in the entity's meta and held by the server.
#[tokio::test]
async fn the_agency_sets_the_columns_and_lowers_the_limit() {
    let Some(w) = world().await else { return };
    let meta = async || {
        w.call("GET", "/v1/meta/individual", &w.manager, None)
            .await
            .1["import"]
            .clone()
    };
    let by = json!(["last_name", "first_name", "birth_date"]);
    assert_eq!(
        meta().await,
        json!({ "columns": [], "duplicates": by, "max_rows": 500 })
    );
    w.set(
        "person.import_columns",
        json!(["last_name", "first_name", "email"]),
    )
    .await;
    w.set("bulk.create_max_items", json!(2)).await;
    let columns = json!(["last_name", "first_name", "email"]);
    assert_eq!(
        meta().await,
        json!({ "columns": columns, "duplicates": by, "max_rows": 2 })
    );
    let rows = vec![w.row("Ada", "Many", json!({})); 3];
    let send = async |query: &str, rows: &[J]| {
        let path = format!("/v1/bulk/individual/create{query}");
        w.call("POST", &path, &w.manager, Some(json!({ "items": rows })))
            .await
    };
    for query in ["", "?dry_run=true"] {
        let (st, j) = send(query, &rows).await;
        assert_eq!(
            (st, &j["code"], &j["params"]["max"]),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                &json!("bulk.item_count"),
                &json!(2)
            ),
            "OVER THE AGENCY'S LIMIT: {j}"
        );
    }
    let (st, j) = send("?dryrun=true", &rows[..1]).await;
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::UNPROCESSABLE_ENTITY, &json!("field.unknown")),
        "MISSPELT PREVIEW: {j}"
    );
    // More than the platform allows is the platform's limit.
    w.set("bulk.create_max_items", json!(501)).await;
    assert_eq!(meta().await["max_rows"], json!(500), "RAISED THE LIMIT");
    let rows = vec![w.row("Ada", "Many", json!({})); 501];
    let (st, j) = send("", &rows).await;
    assert_eq!(
        (st, &j["params"]["max"]),
        (StatusCode::UNPROCESSABLE_ENTITY, &json!(500)),
        "{j}"
    );
}

/// A programme's weekly hours come from a file: the good rows are made and each bad one is named; a file with no good
/// row makes nothing, so the hours the programme has stay.
#[tokio::test]
async fn a_programmes_hours_come_from_a_file() {
    let Some(w) = world().await else { return };
    let body = Some(json!({ "label": "Evenings" }));
    let (st, made) = w
        .call("POST", "/v1/records/programme", &w.manager, body)
        .await;
    assert!(st.is_success(), "{made}");
    let row = |day: &str, from: i64, to: i64| {
        json!({ "fields": { "programme_id": made["id"], "weekday": day, "start_minute": from, "end_minute": to,
            "valid_from": "2026-09-01" } })
    };
    let sent = async |rows: &[J]| {
        let path = "/v1/bulk/availability/create";
        let (st, job) = w
            .call("POST", path, &w.manager, Some(json!({ "items": rows })))
            .await;
        assert_eq!(st, StatusCode::ACCEPTED, "{job}");
        w.call("POST", "/test/timers/run", &w.runner, None).await;
        let path = format!("/v1/bulk/availability/jobs/{}", job["id"].as_str().unwrap());
        let (_, job) = w.call("GET", &path, &w.manager, None).await;
        assert_eq!(job["state"], "done", "{job}");
        codes(&job)
    };
    let mixed = [
        row("mon", 1020, 1140),
        row("tue", 1140, 1020),
        row("noday", 1020, 1140),
        row("wed", 840, 960),
    ];
    let told = sent(&mixed).await;
    assert_eq!(
        (told[0].as_str(), told[1].as_str(), told[3].as_str()),
        ("ok", "availability.hours_invalid", "ok"),
        "HOURS OF A FILE: {told:?}"
    );
    assert_ne!(told[2], "ok", "no such day");
    assert_eq!(w.db.count(w.tenant, "availabilities").await, 2);
    sent(&[row("thu", 600, 540)]).await;
    assert_eq!(w.db.count(w.tenant, "availabilities").await, 2);
}
/// A programme's weekly windows from a file: its good rows are made, a wrong hour or day is named by its row, a file
/// tried first writes nothing, and who may not keep a programme's windows sends none.
#[tokio::test]
async fn a_programme_takes_its_windows_from_a_file() {
    let Some(w) = world().await else { return };
    let programme = Uuid::new_v4();
    w.db.exec(&format!(
        "INSERT INTO programmes (tenant_id, id, label, status) VALUES ('{}', '{programme}', 'Maths', 'active')",
        w.tenant.0
    ))
    .await;
    let row = |day: &str, from: i64, to: i64| {
        json!({ "fields": { "programme_id": programme, "site_id": w.sites[0], "weekday": day, "start_minute": from,
            "end_minute": to, "valid_from": "2026-09-01" } })
    };
    let rows = [
        row("mon", 1020, 1080),
        row("tue", 1080, 1020),
        row("someday", 1020, 1080),
        row("wed", 840, 900),
    ];
    let named = [
        "ok",
        "availability.hours_invalid",
        "field.not_an_option",
        "ok",
    ];
    let tried = w.import_into("availability", &w.manager, &rows, true).await;
    assert_eq!(codes(&tried), named, "{tried}");
    let held = || w.db.count(w.tenant, "availabilities");
    assert_eq!(held().await, 0, "A FILE TRIED FIRST WROTE");
    let made = w
        .import_into("availability", &w.manager, &rows, false)
        .await;
    assert_eq!(codes(&made), named, "{made}");
    assert_eq!(held().await, 2, "THE GOOD ROWS ARE NOT ALL THERE");
    let body = json!({ "items": [row("thu", 840, 900)] });
    let path = "/v1/bulk/availability/create";
    let (_, job) = w.call("POST", path, &w.coordinator, Some(body)).await;
    w.call("POST", "/test/timers/run", &w.runner, None).await;
    assert_eq!(
        held().await,
        2,
        "A COORDINATOR SET A PROGRAMME'S WINDOWS: {job}"
    );
}
