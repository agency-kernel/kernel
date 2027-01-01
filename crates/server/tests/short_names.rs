//! A pupil's surname kept short (blueprint `shorten`, settings `person.surname_*`) over HTTP on a real database: which
//! delivery modes shorten it, how many letters stay, and what a pupil in several modes does are the agency's
//! settings, applied by the server on create, edit and import, so a longer name is never stored. Probes: every other
//! kind of person keeps their name; another agency is not affected; a pupil the writer cannot see never lends a
//! letter; a stored name is only touched by a write that changes it; an import's job row holds no longer name.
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

const MODES: &str = "person.surname_short_modes";
const LETTERS: &str = "person.surname_letters";
const MIXED: &str = "person.surname_mixed";

/// One agency: two sites, a manager, a coordinator of the first site only, and who sets settings and runs jobs.
struct Agency {
    site: Uuid,
    site_b: Uuid,
    manager: String,
    coord: String,
    admin: RequestCtx,
    runner: String,
}

struct W {
    db: TestDb,
    s: Shared,
    a: Agency,
    b: Agency,
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let man = manifest::tutoring();
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let kernel = Arc::new(server::edge::widest_rates(man).into_iter().fold(
        db.kernel(clock.clone()).with_manifest(man),
        |k, (key, v)| k.with_platform_setting(key, v).unwrap(),
    ));
    let s: Shared = Arc::new(AppState {
        kernel,
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    let a = agency(&db, &s).await;
    let b = agency(&db, &s).await;
    Some(W { db, s, a, b })
}

async fn agency(db: &TestDb, s: &Shared) -> Agency {
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site, site_b) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_org(
        tenant,
        &[(net, None), (site, Some(net)), (site_b, Some(net))],
    )
    .await;
    let mut tokens = vec![];
    let mut ids = vec![];
    for (role, unit, scope) in [
        ("manager", net, vec![net]),
        ("coordinator", site, vec![site]),
        ("coordinator", net, vec![net]),
        ("test_admin", net, vec![]),
    ] {
        let id = Uuid::new_v4();
        db.bootstrap_member(tenant, ActorId(id), unit, role, &scope)
            .await;
        tokens.push(s.auth.issue(tenant, ActorId(id), 3600).unwrap());
        ids.push(id);
    }
    // The admin role (`admin.roles`) is the manager: the network's coordinator, the admin, holds it too.
    db.bootstrap_member(tenant, ActorId(ids[2]), net, "manager", &[net])
        .await;
    Agency {
        site,
        site_b,
        manager: tokens[0].clone(),
        coord: tokens[1].clone(),
        admin: RequestCtx::user(tenant, ActorId(ids[2])),
        runner: tokens[3].clone(),
    }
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
        let mut b = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {tok}"));
        if let Some(k) = key {
            b = b.header("idempotency-key", k);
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

    async fn set(&self, a: &Agency, key: &str, value: J) {
        self.s
            .kernel
            .set_tenant_setting(&a.admin, key, value)
            .await
            .unwrap_or_else(|e| panic!("{key}: {e:?}"));
    }

    /// The manager of `a` adds a person; the answer.
    async fn add(&self, a: &Agency, first: &str, last: &str, extra: J) -> (StatusCode, J) {
        let mut b =
            json!({ "site_id": a.site, "first_name": first, "last_name": last, "kind": "learner" });
        for (k, v) in extra.as_object().unwrap() {
            b[k] = v.clone();
        }
        self.call("POST", "/v1/records/individual", &a.manager, None, Some(b))
            .await
    }

    /// A pupil in `modes`: their id and the surname as stored.
    async fn pupil(&self, a: &Agency, first: &str, last: &str, modes: &[&str]) -> (String, String) {
        let (st, j) = self.add(a, first, last, json!({ "modes": modes })).await;
        assert_eq!(st, StatusCode::CREATED, "{first} {last}: {j}");
        let id = j["id"].as_str().unwrap().to_string();
        let stored = self.surname(a, &id).await;
        assert_eq!(
            j["last_name"],
            json!(stored),
            "the answer is what is stored"
        );
        (id, stored)
    }

    async fn surname(&self, a: &Agency, id: &str) -> String {
        self.read(a, id).await["last_name"]
            .as_str()
            .unwrap()
            .to_string()
    }

    async fn read(&self, a: &Agency, id: &str) -> J {
        let path = format!("/v1/records/individual/{id}");
        let (st, j) = self.call("GET", &path, &a.manager, None, None).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        j
    }

    /// `tok` changes `fields` of `id`, from the version it has now.
    async fn edit_as(&self, a: &Agency, tok: &str, id: &str, mut fields: J) -> (StatusCode, J) {
        fields["version"] = self.read(a, id).await["version"].clone();
        let path = format!("/v1/records/individual/{id}");
        self.call("PATCH", &path, tok, None, Some(fields)).await
    }

    /// The manager's edit goes through; the surname as stored after it.
    async fn edit(&self, a: &Agency, id: &str, fields: J) -> String {
        let (st, j) = self.edit_as(a, &a.manager, id, fields.clone()).await;
        assert_eq!(st, StatusCode::OK, "{fields}: {j}");
        self.surname(a, id).await
    }

    async fn meta(&self, a: &Agency, entity: &str) -> J {
        let path = format!("/v1/meta/{entity}");
        let (st, j) = self.call("GET", &path, &a.manager, None, None).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let fields = j["fields"].as_array().unwrap();
        let f = fields.iter().find(|f| f["name"] == "last_name").unwrap();
        f["shorten"].clone()
    }
}

const REMOTE: &[&str] = &["remote"];
const IN_PERSON: &[&str] = &["in_person"];
const BOTH: &[&str] = &["in_person", "remote"];

#[tokio::test]
async fn the_three_settings_decide_what_a_create_stores() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    // Off by default: whole names, and no mode needed.
    assert_eq!(w.pupil(a, "Ada", "Dupont", IN_PERSON).await.1, "Dupont");
    let (st, j) = w.add(a, "Abe", "Dupont", json!({})).await;
    assert_eq!(st, StatusCode::CREATED, "off, no mode is needed: {j}");
    assert_eq!(w.meta(a, "individual").await, J::Null);

    w.set(a, MODES, json!(["in_person"])).await;
    assert_eq!(
        w.pupil(a, "Bea", "Durand", IN_PERSON).await.1,
        "Du",
        "CREATE SHORTENS an in-person pupil's surname"
    );
    assert_eq!(w.pupil(a, "Cam", "Durand", REMOTE).await.1, "Durand");
    assert_eq!(w.pupil(a, "Dan", "O'Brien", IN_PERSON).await.1, "O'B");
    // A preview answers what the write would store.
    let body = json!({ "site_id": a.site, "first_name": "Eva", "last_name": "Durand", "kind": "learner", "modes": IN_PERSON });
    let path = "/v1/records/individual?dry_run=true";
    let (_, j) = w.call("POST", path, &a.manager, None, Some(body)).await;
    assert!(
        !j.to_string().contains("Durand"),
        "a preview shows the short name: {j}"
    );
    // Pupils only.
    for kind in ["tutor", "guardian", "staff"] {
        let (st, j) = w
            .add(
                a,
                "Fay",
                "Martin",
                json!({ "kind": kind, "modes": IN_PERSON }),
            )
            .await;
        assert_eq!(
            (st, &j["last_name"]),
            (StatusCode::CREATED, &json!("Martin")),
            "ONLY PUPILS are shortened, not a {kind}: {j}"
        );
        let (st, j) = w.add(a, "Fay", "Martin", json!({ "kind": kind })).await;
        assert_eq!(st, StatusCode::CREATED, "a {kind} needs no mode: {j}");
    }
    // A pupil in both modes: whole until the agency says otherwise.
    assert_eq!(
        w.pupil(a, "Gil", "Durand", BOTH).await.1,
        "Durand",
        "IN BOTH MODES the surname is whole by default"
    );
    w.set(a, MIXED, json!("shorten")).await;
    assert_eq!(
        w.pupil(a, "Hal", "Durand", BOTH).await.1,
        "Du",
        "IN BOTH MODES shortened when the agency says so"
    );
    assert_eq!(w.pupil(a, "Ida", "Durand", REMOTE).await.1, "Durand");
    w.set(a, MIXED, json!("full")).await;
    assert_eq!(w.pupil(a, "Jon", "Durand", BOTH).await.1, "Durand");
    assert_eq!(
        w.pupil(a, "Pia", "Du-", IN_PERSON).await.1,
        "Du",
        "A MARK AFTER THE LAST LETTER is not kept"
    );
    w.set(a, LETTERS, json!(4)).await;
    assert_eq!(
        w.pupil(a, "Kim", "Durand", IN_PERSON).await.1,
        "Dura",
        "THE LETTERS KEPT follow the setting"
    );
    w.set(a, MODES, json!(["remote"])).await;
    assert_eq!(w.pupil(a, "Lea", "Durand", REMOTE).await.1, "Dura");
    assert_eq!(w.pupil(a, "Mia", "Durand", IN_PERSON).await.1, "Durand");
    // The form reads the same values.
    assert_eq!(
        w.meta(a, "individual").await,
        json!({ "when": { "kind": "learner" }, "by": "modes", "by_default": null, "values": ["remote"], "letters": 4,
                "mixed": false, "with": ["first_name"] })
    );
    // The other agency has its own values.
    assert_eq!(
        w.pupil(&w.b, "Ned", "Durand", REMOTE).await.1,
        "Durand",
        "ANOTHER AGENCY is not affected"
    );
    w.set(&w.b, MODES, json!(["remote"])).await;
    assert_eq!(w.pupil(&w.b, "Oda", "Durand", REMOTE).await.1, "Du");
    // Declared bounds hold.
    for (key, v) in [
        (LETTERS, json!(1)),
        (LETTERS, json!(21)),
        (MODES, json!(["by_post"])),
        (MIXED, json!("sometimes")),
    ] {
        let r =
            w.s.kernel
                .set_tenant_setting(&a.admin, key, v.clone())
                .await;
        assert!(r.is_err(), "{key} takes no {v}");
    }
}

#[tokio::test]
async fn a_learner_record_follows_the_same_settings() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    w.set(a, MODES, json!(["in_person"])).await;
    // `mode` is one value here, `in_person` when the create leaves it out.
    for (mode, stored) in [
        (None, "Du"),
        (Some("in_person"), "Du"),
        (Some("remote"), "Durand"),
    ] {
        let mut b = json!({ "site_id": a.site, "first_name": "Ada", "last_name": "Durand", "level": "middle" });
        if let Some(m) = mode {
            b["mode"] = json!(m);
        }
        let (st, j) = w
            .call("POST", "/v1/records/learner", &a.manager, None, Some(b))
            .await;
        assert_eq!(
            (st, &j["last_name"]),
            (StatusCode::CREATED, &json!(stored)),
            "A LEARNER RECORD in {mode:?}: {j}"
        );
    }
    let served = w.meta(a, "learner").await;
    assert_eq!(
        served["by_default"], "in_person",
        "THE FORM KNOWS THE DEFAULT MODE: {served}"
    );
}

#[tokio::test]
async fn an_edit_shortens_a_new_surname_and_leaves_a_stored_one() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let (old, _) = w.pupil(a, "Ada", "Dupont", IN_PERSON).await;
    let (st, j) = w.add(a, "Abe", "Dupont", json!({})).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let no_mode = j["id"].as_str().unwrap().to_string();
    let (far, _) = w.pupil(a, "Bea", "Morel", REMOTE).await;
    w.set(a, MODES, json!(["in_person"])).await;

    // Turning it on shortens nothing already stored, nor does a form that sends the name back.
    assert_eq!(w.edit(a, &old, json!({ "city": "Lyon" })).await, "Dupont");
    let same = json!({ "last_name": "Dupont", "first_name": "Adele" });
    assert_eq!(
        w.edit(a, &old, same).await,
        "Dupont",
        "A STORED NAME sent back stays"
    );
    assert_eq!(
        w.edit(a, &old, json!({ "last_name": "Durand" })).await,
        "Du",
        "EDIT SHORTENS a new surname"
    );
    assert_eq!(
        w.edit(a, &old, json!({ "last_name": "Dupont-Durand" }))
            .await,
        "Du"
    );
    assert_eq!(
        w.edit(a, &far, json!({ "last_name": "Moreau" })).await,
        "Moreau",
        "a remote pupil keeps the whole name"
    );
    // A changed mode acts on the next surname written, in both directions.
    assert_eq!(w.edit(a, &old, json!({ "modes": REMOTE })).await, "Du");
    assert_eq!(
        w.edit(a, &old, json!({ "last_name": "Durand" })).await,
        "Durand"
    );
    let both = json!({ "modes": IN_PERSON, "last_name": "Morin" });
    assert_eq!(
        w.edit(a, &far, both).await,
        "Mo",
        "the mode written with the name decides"
    );
    // While it is on, a pupil needs a mode, wherever the write could change the answer.
    let refused = |r: (StatusCode, J), what: &str| {
        assert_eq!(
            (r.0, r.1["code"].as_str()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Some("individual.mode_required")
            ),
            "A PUPIL NEEDS A MODE: {what}: {}",
            r.1
        );
    };
    refused(w.add(a, "Cam", "Roux", json!({})).await, "create");
    refused(
        w.add(a, "Cam", "Roux", json!({ "modes": [] })).await,
        "none",
    );
    for f in [json!({ "last_name": "Roux" }), json!({ "modes": [] })] {
        let what = f.to_string();
        refused(w.edit_as(a, &a.manager, &no_mode, f).await, &what);
    }
    refused(
        w.edit_as(a, &a.manager, &old, json!({ "modes": null }))
            .await,
        "a mode taken away",
    );
    assert_eq!(
        w.edit(a, &no_mode, json!({ "city": "Lyon" })).await,
        "Dupont",
        "any other edit of a pupil without a mode goes through"
    );
    // Becoming a pupil: a mode is needed, and the rule acts on the next surname written, as for a changed mode.
    let tutor = |modes: J| json!({ "kind": "tutor", "modes": modes });
    let (st, j) = w.add(a, "Gus", "Martinez", tutor(J::Null)).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let gus = j["id"].as_str().unwrap();
    refused(
        w.edit_as(a, &a.manager, gus, json!({ "kind": "learner" }))
            .await,
        "a tutor becomes a pupil",
    );
    let (st, j) = w.add(a, "Ida", "Martinez", tutor(json!(IN_PERSON))).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let ida = j["id"].as_str().unwrap();
    let pupil = json!({ "kind": "learner" });
    assert_eq!(w.edit(a, ida, pupil).await, "Martinez");
    let named = json!({ "last_name": "Martin" });
    assert_eq!(w.edit(a, ida, named).await, "Ma");
}

#[tokio::test]
async fn two_pupils_with_one_name_may_take_a_letter_more() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    w.set(a, MODES, json!(["in_person"])).await;
    let (one, _) = w.pupil(a, "Ada", "Durand", IN_PERSON).await;
    // Alone under their name: no letter more.
    assert_eq!(
        w.edit(a, &one, json!({ "last_name": "Dur" })).await,
        "Du",
        "NO LETTER MORE for a name nobody shares"
    );
    let (two, stored) = w.pupil(a, "Ada", "Dupont", IN_PERSON).await;
    assert_eq!(stored, "Du", "a whole name is cut even when it is shared");
    assert_eq!(
        w.edit(a, &two, json!({ "last_name": "Dup" })).await,
        "Dup",
        "A SHARED NAME takes one letter more"
    );
    // One at a time: "Ada Dup" is nobody else's, so the fourth letter is not kept, and the third stays.
    assert_eq!(
        w.edit(a, &two, json!({ "last_name": "Dupo" })).await,
        "Dup",
        "ADDED LETTERS STAY when more are sent"
    );
    assert_eq!(
        w.edit(a, &two, json!({ "last_name": "Dupont" })).await,
        "Dup",
        "ADDED LETTERS STAY when the whole name is sent"
    );
    let same = json!({ "last_name": "Dup", "city": "Lyon" });
    assert_eq!(w.edit(a, &two, same).await, "Dup");
    // A third with the same three letters goes on to four, straight at create.
    let (_, stored) = w.pupil(a, "Ada", "Dupu", IN_PERSON).await;
    assert_eq!(stored, "Dupu");
    // Another first name, or a tutor of that name, is no such case.
    let (st, j) = w
        .add(
            a,
            "Gus",
            "Du",
            json!({ "kind": "tutor", "modes": IN_PERSON }),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    assert_eq!(w.pupil(a, "Gus", "Dup", IN_PERSON).await.1, "Du");

    // A pupil the writer cannot see lends no letter: it would tell the coordinator that they exist.
    let hidden = json!({ "modes": IN_PERSON, "site_id": a.site_b });
    let (st, j) = w.add(a, "Zoe", "Martin", hidden).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let (zoe, _) = w.pupil(a, "Zoe", "Marin", IN_PERSON).await;
    let longer = json!({ "last_name": "Mar" });
    let (st, j) = w.edit_as(a, &a.coord, &zoe, longer.clone()).await;
    assert_eq!(
        (st, &j["last_name"]),
        (StatusCode::OK, &json!("Ma")),
        "A HIDDEN PUPIL lends no letter: {j}"
    );
    assert_eq!(
        w.edit(a, &zoe, longer).await,
        "Mar",
        "the manager sees both"
    );
}

#[tokio::test]
async fn an_import_stores_no_longer_name_anywhere() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    w.set(a, MODES, json!(["in_person"])).await;
    let row = |first: &str, last: &str, modes: J| {
        json!({ "fields": { "first_name": first, "last_name": last, "site_id": a.site,
                            "kind": "learner", "modes": modes } })
    };
    let with_kind = |first: &str, last: &str, kind: J| {
        let mut r = row(first, last, json!(IN_PERSON));
        r["fields"]["kind"] = kind;
        if r["fields"]["kind"].is_null() {
            r["fields"].as_object_mut().unwrap().remove("kind");
        }
        r
    };
    let file = json!({ "items": [
        row("Ada", "Dupontel", json!(IN_PERSON)),
        row("Bea", "Remotename", json!(REMOTE)),
        row("Cam", "Nomodename", J::Null),
        row("Dan", "Bothnames", json!(BOTH)),
        // Refused rows whose values do not say whether the name may be kept.
        row("Eve", "Unknownmode", json!(["in_person", "zzz"])),
        with_kind("Fay", "Nokindname", J::Null),
        with_kind("Gil", "Wrongkind", json!("Learner")),
        with_kind("Hal", "Tutorname", json!("tutor")),
        row("Ivy", "Misspelt", json!(["remote", "in_persn"])),
        row("Jo", "Numbered", json!(["remote", 5])),
        row("Kim", "Barestring", json!("in_persn")),
    ] });
    let send = || async {
        let path = "/v1/bulk/individual/create";
        let r = w
            .call("POST", path, &a.manager, Some("file-1"), Some(file.clone()))
            .await;
        assert_eq!(r.0, StatusCode::ACCEPTED, "{}", r.1);
        r.1["id"].clone()
    };
    let job = send().await;
    let kept = |name: &str| {
        let sql = format!("SELECT count(*) FROM jobs WHERE spec::text LIKE '%{name}%'");
        let db = &w.db;
        async move { db.scalar(&sql).await }
    };
    for name in [
        "Dupontel",
        "Nomodename",
        "Unknownmode",
        "Nokindname",
        "Wrongkind",
        "Misspelt",
        "Numbered",
        "Barestring",
    ] {
        assert_eq!(
            kept(name).await,
            0,
            "THE JOB ROW holds no longer name ({name})"
        );
    }
    for name in ["Remotename", "Tutorname"] {
        assert_eq!(kept(name).await, 1, "a whole name is sent whole ({name})");
    }
    let (st, j) = w
        .call("POST", "/test/timers/run", &a.runner, None, None)
        .await;
    assert!(st.is_success(), "{j}");
    let path = format!("/v1/bulk/individual/jobs/{}", job.as_str().unwrap());
    let (_, j) = w.call("GET", &path, &a.manager, None, None).await;
    let outcomes: Vec<_> = j["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["outcome"].as_str().unwrap(), r["code"].as_str()))
        .collect();
    assert_eq!(
        outcomes,
        [
            ("ok", None),
            ("ok", None),
            ("refused", Some("individual.mode_required")),
            ("ok", None),
            ("refused", Some("field.not_an_option")),
            ("refused", Some("field.missing")),
            ("refused", Some("field.not_an_option")),
            ("ok", None),
            ("refused", Some("field.not_an_option")),
            ("refused", Some("field.wrong_type")),
            ("refused", Some("field.wrong_type"))
        ],
        "{j}"
    );
    for (i, stored) in [
        (0, "Du"),
        (1, "Remotename"),
        (3, "Bothnames"),
        (7, "Tutorname"),
    ] {
        let id = j["results"][i]["id"].as_str().unwrap();
        assert_eq!(w.surname(a, id).await, stored, "IMPORT row {i}");
    }
    assert_eq!(send().await, job, "the same file again is the same job");
}

/// A session names its pupil to their tutor as the agency stores them (`shown_to`, ADR 004): whole with the setting
/// off, short with it on. The tutor may not read the pupil's own record, so this label is all they see.
#[tokio::test]
async fn a_tutor_reads_their_pupil_s_name_as_it_is_stored() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let (tenant, tutor) = (a.admin.tenant, ActorId(Uuid::new_v4()));
    w.db.bootstrap_member(tenant, tutor, a.site, "tutor", &[])
        .await;
    let tok = w.s.auth.issue(tenant, tutor, 3600).unwrap();
    for (day, modes, want) in [
        ("08", json!([]), "Ada Durand"),
        ("09", json!(REMOTE), "Ada Du"),
    ] {
        w.set(a, MODES, modes).await;
        let (id, _) = w.pupil(a, "Ada", "Durand", REMOTE).await;
        let pupil = Uuid::new_v4();
        w.db.exec(&format!(
            "UPDATE individuals SET actor_id = '{pupil}' WHERE id = '{id}'"
        ))
        .await;
        let session = json!({ "site_id": a.site, "provider_id": tutor.0, "beneficiary_id": pupil, "title": "Maths",
                              "starts_at": format!("2099-12-{day}T16:00:00Z"), "ends_at": format!("2099-12-{day}T17:00:00Z") });
        let (st, j) = w
            .call("POST", "/v1/occurrences", &a.coord, None, Some(session))
            .await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        let path = format!("/v1/records/occurrence/{}", j["id"].as_str().unwrap());
        let (st, j) = w.call("GET", &path, &tok, None, None).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        assert_eq!(
            j["beneficiary_label"],
            json!(want),
            "the tutor reads the name as stored"
        );
        let path = format!("/v1/records/individual/{id}");
        let (st, _) = w.call("GET", &path, &tok, None, None).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "the pupil's own record opens");
    }
    w.db.drop_db().await;
}
