//! Onboarding dossiers (ADR 032) over HTTP on a real database: each person's journey is the first the pack declares
//! for their record, each step's state follows the dates on it and the order, the status follows the journey's
//! precedence, and a person the caller cannot see answers exactly like an unknown id.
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

struct W {
    db: TestDb,
    s: Shared,
    site_a: Uuid,
    site_b: Uuid,
    tok: BTreeMap<&'static str, String>,
    /// The manager on the kernel port, as the onboarding module calls it.
    manager: kernel_api::RequestCtx,
    /// A test admin on the kernel port, who sets the agency's own values.
    settings: kernel_api::RequestCtx,
    /// The agency, for set-up no command can do (a tenant being moved).
    tenant: TenantId,
    /// Users by name: two guardians with a sign-in at site A (`gina`, `gus`), a tutor there (`tess`) and the staff.
    id: BTreeMap<&'static str, Uuid>,
}

impl W {
    async fn call(&self, method: &str, path: &str, who: &str, body: Option<J>) -> (StatusCode, J) {
        self.call_for(method, path, who, None, body).await
    }
    /// `call`, sent acting for `subject` (X-Acting-For) when one is given.
    async fn call_for(
        &self,
        method: &str,
        path: &str,
        who: &str,
        subject: Option<&str>,
        body: Option<J>,
    ) -> (StatusCode, J) {
        let mut b = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {}", self.tok[who]));
        if let Some(sub) = subject {
            b = b.header("x-acting-for", self.id[sub].to_string());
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
    /// A person record created by the manager on the generic edge (unlinked: no user yet).
    async fn person(&self, site: Uuid, kind: &str, extra: J) -> String {
        let mut body =
            json!({ "site_id": site, "first_name": "Ada", "last_name": "Person", "kind": kind });
        for (k, v) in extra.as_object().unwrap() {
            body[k] = v.clone();
        }
        let (st, j) = self
            .call("POST", "/v1/records/individual", "manager", Some(body))
            .await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        j["id"].as_str().unwrap().to_string()
    }
    async fn dossier(&self, who: &str, id: &str) -> (StatusCode, J) {
        self.call("GET", &format!("/v1/onboarding/{id}"), who, None)
            .await
    }
    /// Step dates set as the manager through the module-only `onboarding_step` command, on the kernel port: the
    /// generic edge takes none (ADR 032).
    async fn set(&self, id: &str, dates: &[(&str, &str)]) {
        use kernel_api::{Record, RecordId, Records, Value};
        let id = RecordId(id.parse().unwrap());
        let cur = Records::get(&*self.s.kernel, &self.manager, "individuals", id)
            .await
            .unwrap();
        let mut fields = Record::from([("version".to_string(), cur["version"].clone())]);
        for (f, d) in dates {
            fields.insert(f.to_string(), Value::Date(d.parse().unwrap()));
        }
        let none = Record::new();
        self.s
            .kernel
            .command(
                &self.manager,
                "individuals",
                id,
                "onboarding_step",
                none,
                fields,
            )
            .await
            .expect("the step dates");
    }
    /// A weekly window created by the manager: the tutor's own slot (`owner` is `party_id`) or a programme's window
    /// (`programme_id`), on `day` (null: every day) from `start` to `end` minutes.
    async fn window(&self, owner: J, day: Option<&str>, start: i64, end: i64) -> String {
        let mut body = json!({ "site_id": self.site_a, "kind": "available", "weekday": day, "start_minute": start, "end_minute": end, "valid_from": "2026-01-05" });
        for (k, v) in owner.as_object().unwrap() {
            body[k] = v.clone();
        }
        let (st, j) = self
            .call("POST", "/v1/records/availability", "manager", Some(body))
            .await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        j["id"].as_str().unwrap().to_string()
    }
    async fn step(&self, who: &str, id: &str, step: &str) -> (StatusCode, J) {
        self.call(
            "POST",
            &format!("/v1/onboarding/{id}/steps/{step}"),
            who,
            None,
        )
        .await
    }
}

fn states(j: &J) -> Vec<String> {
    j["steps"]
        .as_array()
        .unwrap_or_else(|| panic!("no steps in {j}"))
        .iter()
        .map(|s| {
            format!(
                "{}:{}",
                s["id"].as_str().unwrap(),
                s["state"].as_str().unwrap()
            )
        })
        .collect()
}

async fn world() -> Option<W> {
    world_with(&[]).await
}

/// The world with these platform settings.
async fn world_with(platform: &[(&str, J)]) -> Option<W> {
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
    let mut id = BTreeMap::new();
    for k in [
        "manager", "coord_a", "coord_b", "other", "gina", "gus", "kid", "tess",
    ] {
        id.insert(k, Uuid::new_v4());
    }
    // The two coordinators are parents here too: each may have a record of their own.
    for k in ["gina", "gus", "coord_a", "coord_b"] {
        db.bootstrap_member(tenant, ActorId(id[k]), site_a, "parent", &[])
            .await;
    }
    // gina is also the legal guardian of kid, so she may act for kid (X-Acting-For).
    db.bootstrap_member(tenant, ActorId(id["kid"]), site_a, "learner", &[])
        .await;
    db.add_guardian(tenant, ActorId(id["gina"]), site_a, &[id["kid"]])
        .await;
    let admin = Uuid::new_v4();
    db.bootstrap_member(tenant, ActorId(admin), net, "coordinator", &[net])
        .await;
    db.bootstrap_member(tenant, ActorId(admin), net, "test_admin", &[])
        .await;
    db.bootstrap_member(tenant, ActorId(id["manager"]), net, "manager", &[])
        .await;
    db.bootstrap_member(tenant, ActorId(id["tess"]), site_a, "tutor", &[])
        .await;
    db.bootstrap_member(
        tenant,
        ActorId(id["coord_a"]),
        site_a,
        "coordinator",
        &[site_a],
    )
    .await;
    // coord_a may act for coord_b, another coordinator of the same site.
    db.bootstrap_member(
        tenant,
        ActorId(id["coord_b"]),
        site_a,
        "coordinator",
        &[site_a],
    )
    .await;
    db.exec(&format!(
        "INSERT INTO delegations (tenant_id, id, actor_id, subject_id, org_unit_id) \
         VALUES ('{}', gen_random_uuid(), '{}', '{}', '{site_a}')",
        tenant.0, id["coord_a"], id["coord_b"]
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
    let man = manifest::tutoring();
    let s = Arc::new(AppState {
        kernel: Arc::new(platform.iter().fold(
            db.kernel(clock.clone()).with_manifest(man),
            |k, (key, v)| k.with_platform_setting(key, v.clone()).unwrap(),
        )),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        test_clock,
        edge: Default::default(),
    });
    let mut tok = BTreeMap::new();
    for who in ["manager", "coord_a", "gina", "gus", "tess"] {
        tok.insert(who, s.auth.issue(tenant, ActorId(id[who]), 3600).unwrap());
    }
    tok.insert(
        "other",
        s.auth
            .issue(other_tenant, ActorId(id["other"]), 3600)
            .unwrap(),
    );
    Some(W {
        db,
        s,
        site_a,
        site_b,
        tok,
        manager: kernel_api::RequestCtx::user(tenant, ActorId(id["manager"])),
        settings: kernel_api::RequestCtx::user(tenant, ActorId(admin)),
        id,
        tenant,
    })
}

/// Each person gets the first journey declared for their record; the steps open in order and the status follows
/// the precedence (validated, else rules accepted, else pre-registered).
#[tokio::test]
async fn a_dossier_follows_the_journey_of_the_person() {
    let Some(w) = world().await else { return };
    let parent = w.person(w.site_a, "guardian", json!({})).await;
    let (st, j) = w.dossier("manager", &parent).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        (j["journey"].clone(), j["status"].clone(), states(&j)),
        (
            json!("guardian"),
            json!("pre_registered"),
            vec![
                "info_meeting:available".into(),
                "rules:locked".into(),
                "validation:locked".into(),
                "contract:locked".into()
            ]
        )
    );
    assert_eq!(
        j["steps"][1]["by"],
        json!(["subject"]),
        "an acceptance is the person's own"
    );
    // The labels come with the dossier, in the caller's locale: a client names nothing of the pack.
    let labels = |j: &J| {
        (
            j["label"].clone(),
            j["status_label"].clone(),
            j["steps"][0]["label"].clone(),
        )
    };
    assert_eq!(
        labels(&j),
        (
            json!("Guardian onboarding"),
            json!("Pre-registered"),
            json!("Information meeting")
        ),
        "labels in the default locale"
    );
    let (_, fr) = w
        .call(
            "GET",
            &format!("/v1/onboarding/{parent}?locale=fr"),
            "manager",
            None,
        )
        .await;
    assert_eq!(
        labels(&fr),
        (
            json!("Parcours d'inscription du parent"),
            json!("Pré-inscrit"),
            json!("Réunion d'information")
        ),
        "labels in ?locale=fr"
    );

    w.set(
        &parent,
        &[
            ("info_meeting_on", "2026-10-01"),
            ("rules_accepted_on", "2026-10-02"),
        ],
    )
    .await;
    let (_, j) = w.dossier("coord_a", &parent).await;
    assert_eq!(
        (j["status"].clone(), states(&j)),
        (
            json!("to_validate"),
            vec![
                "info_meeting:completed".into(),
                "rules:completed".into(),
                "validation:available".into(),
                "contract:locked".into()
            ]
        )
    );
    assert_eq!(j["steps"][1]["done_on"], json!("2026-10-02"));
    w.set(&parent, &[("record_validated_on", "2026-10-03")])
        .await;
    let (_, j) = w.dossier("coord_a", &parent).await;
    assert_eq!(j["status"], json!("active"));

    // Tutors: a remote one and any other get their own journeys.
    let remote = w
        .person(w.site_a, "tutor", json!({ "modes": ["remote"] }))
        .await;
    let local = w
        .person(w.site_a, "tutor", json!({ "modes": ["in_person"] }))
        .await;
    let (_, j) = w.dossier("manager", &remote).await;
    assert_eq!(j["journey"], json!("remote_tutor"));
    let (_, j) = w.dossier("manager", &local).await;
    assert_eq!(j["journey"], json!("in_person_tutor"));

    // A person no journey is for is refused, after the positive cases.
    let staff = w.person(w.site_a, "staff", json!({})).await;
    let (st, j) = w.dossier("manager", &staff).await;
    assert_eq!(
        (st, j["code"].clone()),
        (StatusCode::CONFLICT, json!("onboarding.no_journey"))
    );
}

/// A person the caller may not see answers exactly like an unknown id: a coordinator of another site, another
/// agency's manager.
#[tokio::test]
async fn a_hidden_person_reads_like_an_unknown_one() {
    let Some(w) = world().await else { return };
    let south = w.person(w.site_b, "guardian", json!({})).await;
    let (st, _) = w.dossier("manager", &south).await;
    assert_eq!(st, StatusCode::OK, "the manager reads the dossier");
    let unknown = w.dossier("coord_a", &Uuid::new_v4().to_string()).await;
    assert_eq!(
        (unknown.0, unknown.1["code"].clone()),
        (StatusCode::NOT_FOUND, json!("record.not_found")),
        "a person out of the caller's sight is answered other than record.not_found"
    );
    for who in ["coord_a", "other"] {
        let hidden = w.dossier(who, &south).await;
        assert_eq!(
            hidden, unknown,
            "{who} tells a hidden person from an unknown one"
        );
    }
}

/// A step is done once, in the journey's order, by whom it is for (ADR 032 part 2): an acceptance by the person
/// themself and no one else, a review by staff only; the day is the server's. Only the steps that write nothing but
/// their date are done here.
#[tokio::test]
async fn a_step_is_done_in_order_by_whom_it_is_for() {
    let Some(w) = world().await else { return };
    let gina = w
        .person(w.site_a, "guardian", json!({ "actor_id": w.id["gina"] }))
        .await;
    let gus = w
        .person(w.site_a, "guardian", json!({ "actor_id": w.id["gus"] }))
        .await;
    let code = |r: (StatusCode, J)| (r.0, r.1["code"].clone());
    let refused = |c: &str| (StatusCode::CONFLICT, json!(c));
    assert_eq!(
        code(w.step("gina", &gina, "rules").await),
        refused("onboarding.step_locked"),
        "an acceptance before the meeting it comes after"
    );
    assert_eq!(
        code(w.step("manager", &gina, "info_meeting").await),
        refused("onboarding.step_kind_not_here"),
        "a meeting is booked, not ticked"
    );
    let unknown = w.step("manager", &gina, "nope").await;
    assert_eq!(
        (unknown.0, &unknown.1["code"], &unknown.1["params"]["step"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("onboarding.unknown_step"),
            &json!("nope")
        ),
        "{}",
        unknown.1
    );
    for p in [&gina, &gus] {
        w.set(p, &[("info_meeting_on", "2026-10-01")]).await;
    }
    assert_eq!(
        code(w.step("gus", &gina, "rules").await),
        (StatusCode::NOT_FOUND, json!("record.not_found")),
        "another guardian accepts for gina"
    );
    assert_eq!(
        code(w.step("coord_a", &gina, "validation").await),
        refused("onboarding.step_locked"),
        "a review before the acceptance"
    );

    let (st, j) = w.step("gina", &gina, "rules").await;
    assert_eq!(st, StatusCode::OK, "the person's own acceptance: {j}");
    let today = w.s.clock.now(w.manager.tenant).date_naive().to_string();
    assert_eq!(
        (
            j["status"].clone(),
            states(&j),
            j["steps"][1]["done_on"].clone()
        ),
        (
            json!("to_validate"),
            vec![
                "info_meeting:completed".into(),
                "rules:completed".into(),
                "validation:available".into(),
                "contract:locked".into()
            ],
            json!(today)
        ),
        "the acceptance is dated today"
    );
    assert_eq!(
        code(w.step("gina", &gina, "rules").await),
        refused("onboarding.step_done"),
        "an acceptance is recorded once: its date stays"
    );
    assert_eq!(
        code(w.step("gina", &gina, "validation").await),
        refused("onboarding.staff_only"),
        "the person validates their own record"
    );
    let (st, j) = w.step("coord_a", &gina, "validation").await;
    assert_eq!(
        (st, j["status"].clone()),
        (StatusCode::OK, json!("active")),
        "a coordinator reviews a record that is not their own person's: {j}"
    );

    // Staff, acting as themselves, are not the person: an acceptance is never theirs to tick.
    for who in ["manager", "coord_a"] {
        assert_eq!(
            code(w.step(who, &gus, "rules").await),
            refused("onboarding.subject_only"),
            "{who} accepts the rules for the person"
        );
    }
}

/// Acting for her child is not acting as herself: a guardian's own acceptance is not hers to tick while she acts for
/// the child, and the step stays to do.
#[tokio::test]
async fn a_guardian_acting_for_her_child_does_not_accept_her_own_rules() {
    let Some(w) = world().await else { return };
    let gina = w
        .person(w.site_a, "guardian", json!({ "actor_id": w.id["gina"] }))
        .await;
    w.set(&gina, &[("info_meeting_on", "2026-10-01")]).await;
    let code = |r: (StatusCode, J)| (r.0, r.1["code"].clone());
    let refused = |c: &str| (StatusCode::CONFLICT, json!(c));
    let path = format!("/v1/onboarding/{gina}/steps/rules");
    assert_eq!(
        code(w.call_for("POST", &path, "gina", Some("kid"), None).await),
        refused("onboarding.subject_only"),
        "gina accepts her own rules while acting for her child"
    );
    assert_eq!(
        code(w.step("coord_a", &gina, "rules").await),
        refused("onboarding.subject_only"),
        "acting as oneself makes any record one's own"
    );
    assert_eq!(
        states(&w.dossier("manager", &gina).await.1)[1],
        "rules:available",
        "the step stays to do"
    );
}

/// A review is by someone else: staff who have a record of their own review neither it nor a colleague's by acting for
/// that colleague.
#[tokio::test]
async fn nobody_reviews_their_own_record_through_a_colleague() {
    let Some(w) = world().await else { return };
    let review = async |id: &str| {
        let path = format!("/v1/onboarding/{id}/steps/validation");
        let r = w
            .call_for("POST", &path, "coord_a", Some("coord_b"), None)
            .await;
        (r.0, r.1["code"].clone())
    };
    let ready = async |actor: J| {
        let extra = json!({ "actor_id": actor });
        let id = w.person(w.site_a, "guardian", extra).await;
        let done = [
            ("info_meeting_on", "2026-10-01"),
            ("rules_accepted_on", "2026-10-02"),
        ];
        w.set(&id, &done).await;
        id
    };
    for (who, whose) in [("coord_a", "their own"), ("coord_b", "the colleague's own")] {
        let id = ready(json!(w.id[who])).await;
        assert_eq!(
            review(&id).await,
            (StatusCode::CONFLICT, json!("onboarding.staff_only")),
            "a coordinator reviews {whose} record through a colleague"
        );
        assert_eq!(
            states(&w.dossier("manager", &id).await.1)[2],
            "validation:available",
            "the review stays to do"
        );
    }
    let gina = ready(json!(w.id["gina"])).await;
    assert_eq!(
        review(&gina).await,
        (StatusCode::OK, J::Null),
        "a coordinator acting for a colleague reviews anyone else's"
    );
}

/// A step on a person the caller may not see answers exactly like one on an unknown id.
#[tokio::test]
async fn a_hidden_person_takes_no_step() {
    let Some(w) = world().await else { return };
    let south = w.person(w.site_b, "guardian", json!({})).await;
    w.set(
        &south,
        &[
            ("info_meeting_on", "2026-10-01"),
            ("rules_accepted_on", "2026-10-02"),
        ],
    )
    .await;
    let unknown = w
        .step("coord_a", &Uuid::new_v4().to_string(), "validation")
        .await;
    assert_eq!(unknown.0, StatusCode::NOT_FOUND, "{}", unknown.1);
    for who in ["coord_a", "other"] {
        assert_eq!(
            w.step(who, &south, "validation").await,
            unknown,
            "{who} tells a hidden person from an unknown one"
        );
    }
    let (st, j) = w.step("manager", &south, "validation").await;
    assert_eq!((st, j["status"].clone()), (StatusCode::OK, json!("active")));
}

/// G-PCW-53: a step done for several people at once, each judged as the single step and in the order sent: an
/// already validated record, one's own (also through a colleague), a hidden person and a locked step are refused
/// with the single step's answer, and keep none of the others back.
#[tokio::test]
async fn a_step_for_several_people_judges_each_as_the_single_one() {
    let Some(w) = world().await else { return };
    let ready = async |site: Uuid, actor: J| {
        let id = w
            .person(site, "guardian", json!({ "actor_id": actor }))
            .await;
        let done = [
            ("info_meeting_on", "2026-10-01"),
            ("rules_accepted_on", "2026-10-02"),
        ];
        w.set(&id, &done).await;
        id
    };
    let open = ready(w.site_a, json!(w.id["gina"])).await;
    let validated = ready(w.site_a, json!(w.id["gus"])).await;
    w.set(&validated, &[("record_validated_on", "2026-10-03")])
        .await;
    let own = ready(w.site_a, json!(w.id["coord_a"])).await;
    let hidden = ready(w.site_b, J::Null).await;
    let locked = w.person(w.site_a, "guardian", json!({})).await;
    let unknown = Uuid::new_v4().to_string();
    let many = async |who: &str, subject: Option<&str>, ids: &[&String]| {
        let body = json!({ "ids": ids });
        w.call_for(
            "POST",
            "/v1/onboarding/steps/validation",
            who,
            subject,
            Some(body),
        )
        .await
    };
    let (st, j) = many(
        "coord_a",
        None,
        &[&open, &validated, &own, &hidden, &locked, &unknown],
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // A hidden person reads exactly like an id that names no one: the same refusal, the same params.
    let rest = |i: usize| {
        (
            j["results"][i]["code"].clone(),
            j["results"][i]["params"].clone(),
        )
    };
    assert_eq!(
        rest(3),
        rest(5),
        "STEP MANY: A HIDDEN PERSON READS UNLIKE AN UNKNOWN ID {j}"
    );
    let outcomes: Vec<(J, J, J)> = j["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["id"].clone(), r["outcome"].clone(), r["code"].clone()))
        .collect();
    let refused = |id: &String, c: &str| (json!(id), json!("refused"), json!(c));
    assert_eq!(
        outcomes,
        vec![
            (json!(open), json!("ok"), J::Null),
            refused(&validated, "onboarding.step_done"),
            refused(&own, "onboarding.staff_only"),
            refused(&hidden, "record.not_found"),
            refused(&locked, "onboarding.step_locked"),
            refused(&unknown, "record.not_found"),
        ],
        "STEP MANY: AN ITEM IS NOT JUDGED AS THE SINGLE STEP {j}"
    );
    // A refused item lists every reason the single step's problem lists, not only its first.
    for (i, id) in [(1, &validated), (2, &own), (4, &locked)] {
        let one = w.step("coord_a", id, "validation").await.1;
        // Each reason's code and params; the single answer's HTTP status per reason has no place in a 200 item.
        let reasons = |e: &J| -> Vec<(J, J)> {
            e.as_array()
                .into_iter()
                .flatten()
                .map(|x| (x["code"].clone(), x["params"].clone()))
                .collect()
        };
        assert_eq!(
            reasons(&j["results"][i]["errors"]),
            reasons(&one["errors"]),
            "STEP MANY: A REFUSED ITEM DOES NOT LIST THE SINGLE STEP'S REASONS {j} {one}"
        );
    }
    let today = w.s.clock.now(w.manager.tenant).date_naive().to_string();
    let d = w.dossier("manager", &open).await.1;
    assert_eq!(
        (d["status"].clone(), d["steps"][2]["done_on"].clone()),
        (json!("active"), json!(today)),
        "the open record is validated today"
    );
    assert_eq!(
        w.dossier("manager", &validated).await.1["steps"][2]["done_on"],
        json!("2026-10-03"),
        "STEP MANY: A VALIDATED RECORD'S DATE IS WRITTEN AGAIN"
    );
    assert_eq!(
        states(&w.dossier("manager", &own).await.1)[2],
        "validation:available",
        "STEP MANY: ONE'S OWN RECORD IS VALIDATED"
    );

    // Another agency's member: our people read as ids that name no one, and nothing is done.
    let (st, j) = many("other", None, &[&own]).await;
    assert_eq!(
        (st, j["results"][0]["code"].clone()),
        (StatusCode::OK, json!("record.not_found")),
        "STEP MANY: ANOTHER AGENCY TAKES A STEP FOR OUR PERSON {j}"
    );
    assert_eq!(
        states(&w.dossier("manager", &own).await.1)[2],
        "validation:available",
        "another agency's request changed our person"
    );

    // Acting for a colleague: neither one's own record nor the colleague's, anyone else's yes.
    let theirs = ready(w.site_a, json!(w.id["coord_b"])).await;
    let other = ready(w.site_a, J::Null).await;
    let (_, j) = many("coord_a", Some("coord_b"), &[&own, &theirs, &other]).await;
    let got: Vec<J> = j["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["code"].clone())
        .collect();
    assert_eq!(
        got,
        vec![
            json!("onboarding.staff_only"),
            json!("onboarding.staff_only"),
            J::Null
        ],
        "STEP MANY: A RECORD IS VALIDATED THROUGH A COLLEAGUE {j}"
    );

    // None, or more than one request takes, is refused as a whole.
    let lots: Vec<String> = (0..51).map(|_| open.clone()).collect();
    for ids in [vec![], lots.iter().collect::<Vec<_>>()] {
        let (st, j) = many("coord_a", None, &ids).await;
        assert_eq!(
            (st, j["code"].clone()),
            (StatusCode::UNPROCESSABLE_ENTITY, json!("bulk.item_count")),
            "STEP MANY: A REQUEST OF {} PEOPLE IS TAKEN {j}",
            ids.len()
        );
    }
    // A tenant that lowered the most people per request: exactly that many are taken, one more is refused.
    w.s.kernel
        .set_tenant_setting(&w.settings, "onboarding.step_max_people", json!(2))
        .await
        .unwrap();
    let (st, j) = many("coord_a", None, &[&open, &validated]).await;
    assert_eq!(
        (st, j["results"].as_array().map(Vec::len)),
        (StatusCode::OK, Some(2)),
        "STEP MANY: A REQUEST OF EXACTLY THE TENANT'S MOST IS REFUSED {j}"
    );
    let (st, j) = many("coord_a", None, &[&open, &validated, &other]).await;
    assert_eq!(
        (st, j["code"].clone(), j["params"]["max"].clone()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!("bulk.item_count"),
            json!(2)
        ),
        "STEP MANY: THE TENANT'S LOWER MOST IS NOT READ {j}"
    );
    // An outage ends the request: an agency being moved pauses its writes, and the answer is that pause, not each
    // person refused for it (the page would show a refusal the people never had).
    let (fresh, fresh2) = (
        ready(w.site_a, J::Null).await,
        ready(w.site_a, J::Null).await,
    );
    w.db.exec(&format!(
        "UPDATE tenants SET placement = 'moving' WHERE id = '{}'",
        w.tenant.0
    ))
    .await;
    w.s.kernel.refresh_placements().await.unwrap();
    let (st, j) = many("coord_a", None, &[&fresh, &fresh2]).await;
    assert_eq!(
        (st, j["code"].clone()),
        (StatusCode::SERVICE_UNAVAILABLE, json!("tenant.moving")),
        "STEP MANY: AN OUTAGE IS ANSWERED AS REFUSED PEOPLE {j}"
    );
}

/// #120: a tutor hands in their charter with at least as many distinct weekly slots as pupils wanted, counted as of
/// the step (an archived or ended slot is not offered); the team's validation counts again, as the rows may have
/// changed.
#[tokio::test]
async fn a_tutor_hands_in_as_many_slots_as_pupils_wanted() {
    // Their background check is another rule's (`a_dossier_is_validated_after_the_check`).
    let Some(w) = world_with(&[("background_check.dossier", json!(false))]).await else {
        return;
    };
    let code = |r: (StatusCode, J)| (r.0, r.1["code"].clone(), r.1["params"].clone());
    let short = |offered: i64| {
        (
            StatusCode::CONFLICT,
            json!("onboarding.availabilities_short"),
            json!({ "wanted": 2, "offered": offered }),
        )
    };
    let tess = w
        .person(
            w.site_a,
            "tutor",
            json!({ "actor_id": w.id["tess"], "pupils_wanted": 2 }),
        )
        .await;
    w.set(&tess, &[("info_meeting_on", "2026-10-01")]).await;
    let mine = json!({ "party_id": w.id["tess"] });
    w.window(mine.clone(), Some("mon"), 960, 1020).await;
    assert_eq!(
        code(w.step("tess", &tess, "charter").await),
        short(1),
        "the check reads the tutor's slots, whoever asks"
    );
    w.window(mine.clone(), Some("mon"), 960, 1020).await;
    assert_eq!(
        code(w.step("tess", &tess, "charter").await),
        short(1),
        "the same slot twice counts once"
    );
    let archived = w.window(mine.clone(), Some("tue"), 960, 1020).await;
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/records/availability/{archived}/archive"),
            "manager",
            Some(json!({})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        code(w.step("tess", &tess, "charter").await),
        short(1),
        "an archived slot is not offered"
    );
    let mut ended = mine.clone();
    ended["valid_until"] = json!("2026-06-30");
    w.window(ended, Some("wed"), 960, 1020).await;
    assert_eq!(
        code(w.step("tess", &tess, "charter").await),
        short(1),
        "an ended slot is not offered"
    );
    w.window(json!({ "party_id": w.id["gus"] }), Some("sat"), 960, 1020)
        .await;
    assert_eq!(
        code(w.step("tess", &tess, "charter").await),
        short(1),
        "another person's slot is not the tutor's"
    );
    let mut busy = mine.clone();
    busy["kind"] = json!("unavailable");
    w.window(busy, Some("sun"), 960, 1020).await;
    assert_eq!(
        code(w.step("tess", &tess, "charter").await),
        short(1),
        "an unavailable row is not offered"
    );
    let thursday = w.window(mine.clone(), Some("thu"), 960, 1020).await;
    let (st, j) = w.step("tess", &tess, "charter").await;
    assert_eq!(st, StatusCode::OK, "two distinct slots: {j}");
    // The validation counts again: a slot archived since is no longer offered.
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/records/availability/{thursday}/archive"),
            "manager",
            Some(json!({})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        code(w.step("coord_a", &tess, "validation").await),
        short(1),
        "the validation reads the slots as they are now"
    );
    w.window(mine, Some("fri"), 960, 1000).await;
    let (st, j) = w.step("coord_a", &tess, "validation").await;
    assert_eq!(st, StatusCode::OK, "{j}");
}

/// #120: more slots than `onboarding.hand_in_read_max` are refused, never counted from a cut list.
#[tokio::test]
async fn more_slots_than_the_read_cap_are_refused() {
    let Some(w) = world_with(&[("onboarding.hand_in_read_max", json!(2))]).await else {
        return;
    };
    let tess = w
        .person(
            w.site_a,
            "tutor",
            json!({ "actor_id": w.id["tess"], "pupils_wanted": 1 }),
        )
        .await;
    w.set(&tess, &[("info_meeting_on", "2026-10-01")]).await;
    for day in ["mon", "tue", "wed"] {
        w.window(json!({ "party_id": w.id["tess"] }), Some(day), 960, 1020)
            .await;
    }
    let (st, j) = w.step("tess", &tess, "charter").await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::CONFLICT,
            &json!("onboarding.slots_over_read_max")
        ),
        "more slots than the cap are refused, not cut: {j}"
    );
}

/// #120: a remote tutor's slots each lie inside one window of a programme they chose, as of the step; a chosen
/// programme with no window sets no limit, and a window with no weekday covers every day.
#[tokio::test]
async fn a_remote_tutors_slots_lie_inside_their_programmes_windows() {
    let Some(w) = world_with(&[("background_check.dossier", json!(false))]).await else {
        return;
    };
    let (st, p) = w
        .call(
            "POST",
            "/v1/records/programme",
            "manager",
            Some(json!({ "label": "Homework" })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{p}");
    let programme = p["id"].as_str().unwrap().to_string();
    let tess = w
        .person(
            w.site_a,
            "tutor",
            json!({ "actor_id": w.id["tess"], "modes": ["remote"], "programme_ids": [programme] }),
        )
        .await;
    w.set(&tess, &[("info_meeting_on", "2026-10-01")]).await;
    let mine = json!({ "party_id": w.id["tess"] });
    w.window(mine.clone(), Some("mon"), 960, 1020).await;
    let tuesday = w.window(mine, Some("tue"), 960, 1020).await;
    let (st, j) = w.step("tess", &tess, "charter").await;
    assert_eq!(
        st,
        StatusCode::OK,
        "a programme with no window sets no limit: {j}"
    );
    let theirs = json!({ "programme_id": programme });
    w.window(theirs.clone(), Some("mon"), 960, 1140).await;
    let (st, j) = w.step("coord_a", &tess, "validation").await;
    assert_eq!(
        (st, &j["code"], &j["params"]),
        (
            StatusCode::CONFLICT,
            &json!("onboarding.slot_outside_programme"),
            &json!({ "availability_id": tuesday })
        ),
        "a slot on a day no window of the programme covers: {j}"
    );
    w.window(theirs, None, 900, 1080).await;
    let (st, j) = w.step("coord_a", &tess, "validation").await;
    assert_eq!(
        st,
        StatusCode::OK,
        "a window of every day covers tuesday: {j}"
    );
}

/// #120: an in-person tutor's slots lie within the in-person hours (07:00 to 17:30 by default); no pupils wanted is
/// no count to reach.
#[tokio::test]
async fn an_in_person_tutors_slots_lie_within_the_in_person_hours() {
    let Some(w) = world().await else { return };
    let tess = w
        .person(
            w.site_a,
            "tutor",
            json!({ "actor_id": w.id["tess"], "modes": ["in_person"] }),
        )
        .await;
    w.set(&tess, &[("info_meeting_on", "2026-10-01")]).await;
    let early = w
        .window(json!({ "party_id": w.id["tess"] }), Some("wed"), 400, 480)
        .await;
    let (st, j) = w.step("tess", &tess, "charter").await;
    assert_eq!(
        (st, &j["code"], &j["params"]["availability_id"]),
        (
            StatusCode::CONFLICT,
            &json!("onboarding.slot_outside_programme"),
            &json!(early)
        ),
        "a slot starting at 06:40: {j}"
    );
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/records/availability/{early}/archive"),
            "manager",
            Some(json!({})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    w.window(json!({ "party_id": w.id["tess"] }), Some("wed"), 420, 1050)
        .await;
    let (st, j) = w.step("tess", &tess, "charter").await;
    assert_eq!(st, StatusCode::OK, "07:00 to 17:30 is inside: {j}");
    // A slot at the other site, out of the coordinator's sight: still checked, never named to them.
    let hidden = w
        .window(
            json!({ "party_id": w.id["tess"], "site_id": w.site_b }),
            Some("thu"),
            1050,
            1110,
        )
        .await;
    let (st, j) = w.step("coord_a", &tess, "validation").await;
    assert_eq!(
        (st, &j["code"], j["params"].get("availability_id")),
        (
            StatusCode::CONFLICT,
            &json!("onboarding.slot_outside_programme"),
            None
        ),
        "a slot the coordinator cannot read is not named: {j}"
    );
    let (st, j) = w.step("manager", &tess, "validation").await;
    assert_eq!(
        (st, &j["params"]["availability_id"]),
        (StatusCode::CONFLICT, &json!(hidden)),
        "the manager reads it: {j}"
    );
}

/// #120, review: every slot is checked, not one per weekly hours (a slot in another zone with the same hours as an
/// allowed one is outside), and a programme's windows are its own (another person's slot tagged with the programme
/// never widens it).
#[tokio::test]
async fn every_slot_is_checked_against_the_programmes_own_windows() {
    let Some(w) = world().await else { return };
    let (st, p) = w
        .call(
            "POST",
            "/v1/records/programme",
            "manager",
            Some(json!({ "label": "Homework" })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{p}");
    let programme = p["id"].as_str().unwrap().to_string();
    let tess = w
        .person(
            w.site_a,
            "tutor",
            json!({ "actor_id": w.id["tess"], "modes": ["remote"], "programme_ids": [programme] }),
        )
        .await;
    w.set(&tess, &[("info_meeting_on", "2026-10-01")]).await;
    w.window(json!({ "programme_id": programme }), Some("mon"), 960, 1140)
        .await;
    let mine = json!({ "party_id": w.id["tess"] });
    w.window(mine.clone(), Some("mon"), 960, 1020).await;
    let mut far = mine.clone();
    far["time_zone"] = json!("America/New_York");
    let far = w.window(far, Some("mon"), 960, 1020).await;
    let (st, j) = w.step("tess", &tess, "charter").await;
    assert_eq!(
        (st, &j["code"], &j["params"]["availability_id"]),
        (
            StatusCode::CONFLICT,
            &json!("onboarding.slot_outside_programme"),
            &json!(far)
        ),
        "a slot with an allowed slot's hours in another zone: {j}"
    );
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/records/availability/{far}/archive"),
            "manager",
            Some(json!({})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let tuesday = w.window(mine, Some("tue"), 960, 1020).await;
    let widen = json!({ "party_id": w.id["gus"], "programme_id": programme });
    w.window(widen, Some("tue"), 900, 1100).await;
    let (st, j) = w.step("tess", &tess, "charter").await;
    assert_eq!(
        (st, &j["code"], &j["params"]["availability_id"]),
        (
            StatusCode::CONFLICT,
            &json!("onboarding.slot_outside_programme"),
            &json!(tuesday)
        ),
        "another person's slot tagged with the programme widened it: {j}"
    );
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/records/availability/{tuesday}/archive"),
            "manager",
            Some(json!({})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = w.step("tess", &tess, "charter").await;
    assert_eq!(st, StatusCode::OK, "the slot inside the window alone: {j}");
}

/// #120, review: in-person hours that start after they end are the platform's mistake, not the person's: the step
/// fails loudly (500) instead of refusing every in-person slot as outside.
#[tokio::test]
async fn in_person_hours_that_end_before_they_start_are_not_the_persons_fault() {
    let Some(w) = world_with(&[("person.slot_hours_start", json!(1100))]).await else {
        return;
    };
    let tess = w
        .person(
            w.site_a,
            "tutor",
            json!({ "actor_id": w.id["tess"], "modes": ["in_person"] }),
        )
        .await;
    w.set(&tess, &[("info_meeting_on", "2026-10-01")]).await;
    w.window(json!({ "party_id": w.id["tess"] }), Some("wed"), 480, 540)
        .await;
    let (st, j) = w.step("tess", &tess, "charter").await;
    assert_eq!(
        st,
        StatusCode::INTERNAL_SERVER_ERROR,
        "hours from 18:20 to 17:30 refused the person: {j}"
    );
}

/// k-landing-by-state (`GET /v1/me/landing`): a member lands by their roles and their own dossier status, the first
/// matching pair of `identity.landing_by_state`; with no dossier their state is `member`; no pair is no page.
#[tokio::test]
async fn a_member_lands_by_their_role_and_their_dossier_status() {
    let pairs = json!([
        "tutor:pre_registered=page.tutor_start",
        "parent:pre_registered=page.journey",
        "*:to_validate=page.waiting_check",
        "manager:member=page.dashboard",
    ]);
    let Some(w) = world_with(&[("identity.landing_by_state", pairs)]).await else {
        return;
    };
    let land = |who: &'static str| {
        let w = &w;
        async move {
            let (st, j) = w.call("GET", "/v1/me/landing", who, None).await;
            assert_eq!(st, StatusCode::OK, "{who}: {j}");
            (j["state"].clone(), j["page"].clone())
        }
    };
    assert_eq!(
        land("manager").await,
        (json!("member"), json!("page.dashboard")),
        "LANDING: NO RECORD OF THEIRS IS MEMBER"
    );
    assert_eq!(
        land("tess").await,
        (json!("member"), J::Null),
        "LANDING: A PAIR OF ANOTHER ROLE IS NOT HERS"
    );
    let gina = w
        .person(w.site_a, "guardian", json!({ "actor_id": w.id["gina"] }))
        .await;
    assert_eq!(
        land("gina").await,
        (json!("pre_registered"), json!("page.journey")),
        "LANDING: A NEW GUARDIAN LANDS ON HER JOURNEY"
    );
    // her own answer only: acting for her child she reads nothing (the check of her own `Prefs` view)
    let (st, j) = w
        .call_for("GET", "/v1/me/landing", "gina", Some("kid"), None)
        .await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "LANDING: NEVER WHILE ACTING FOR SOMEONE: {j}"
    );
    w.set(&gina, &[("info_meeting_on", "2026-10-01")]).await;
    assert_eq!(w.step("gina", &gina, "rules").await.0, StatusCode::OK);
    assert_eq!(
        land("gina").await,
        (json!("to_validate"), json!("page.waiting_check")),
        "LANDING: RULES ACCEPTED, SHE WAITS FOR THE CHECK"
    );
    assert_eq!(
        w.step("coord_a", &gina, "validation").await.0,
        StatusCode::OK
    );
    assert_eq!(
        land("gina").await,
        (json!("active"), J::Null),
        "LANDING: ACTIVE, NO PAIR: THE APP'S OWN HOME"
    );
    // two records that name gus name nobody: he lands as a member, never on either one's state
    for _ in 0..2 {
        w.person(w.site_a, "guardian", json!({ "actor_id": w.id["gus"] }))
            .await;
    }
    assert_eq!(
        land("gus").await.0,
        json!("member"),
        "LANDING: TWO RECORDS ARE NONE"
    );
    // another tenant's manager: their own answer, under the same platform pairs
    assert_eq!(
        land("other").await,
        (json!("member"), json!("page.dashboard"))
    );
}

/// With the onboarding module off, an agency onboards nobody: every member lands as `member`, whatever their record.
#[tokio::test]
async fn with_the_onboarding_module_off_everyone_is_a_member() {
    let pairs = json!(["*:pre_registered=page.journey", "*:member=page.home_all"]);
    let Some(w) = world_with(&[("identity.landing_by_state", pairs)]).await else {
        return;
    };
    w.person(w.site_a, "guardian", json!({ "actor_id": w.id["gina"] }))
        .await;
    let land = || async {
        let (st, j) = w.call("GET", "/v1/me/landing", "gina", None).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        (j["state"].clone(), j["page"].clone())
    };
    assert_eq!(
        land().await,
        (json!("pre_registered"), json!("page.journey"))
    );
    w.db.exec(&format!(
        "INSERT INTO config_values (tenant_id, id, key, value) VALUES ('{}', '{}', 'modules.enabled', \
         '[\"scheduling\", \"roster\", \"matching\", \"reporting\"]'::jsonb);",
        w.manager.tenant.0,
        Uuid::new_v4(),
    ))
    .await;
    assert_eq!(
        land().await,
        (json!("member"), json!("page.home_all")),
        "LANDING: THE MODULE OFF ONBOARDS NOBODY"
    );
}

/// A signature as the manager reads it on the kernel port: (who signed, version, initials, place, image rights).
async fn signatures(w: &W, person: &str) -> Vec<(J, J, J, J, J)> {
    use kernel_api::{ListFilter, ListQuery, Records, Value};
    let q = ListQuery::default().typed(ListFilter::Eq(
        "individual_id".into(),
        Value::Uuid(person.parse().unwrap()),
    ));
    let rows = Records::list(&*w.s.kernel, &w.manager, "commitment_signatures", q)
        .await
        .unwrap();
    let j = |v: Option<&Value>| match v {
        Some(Value::Uuid(u)) => json!(u),
        Some(Value::Text(t)) => json!(t),
        Some(Value::Int(i)) => json!(i),
        Some(Value::Bool(b)) => json!(b),
        _ => J::Null,
    };
    rows.iter()
        .map(|r| {
            let f = |k: &str| j(r.get(k));
            (
                f("person_id"),
                f("commitments_version"),
                f("initials"),
                f("place"),
                f("image_rights"),
            )
        })
        .collect()
}

/// The commitments are signed by the person alone (ADR 050), once the team validated them: staff, another guardian
/// and the guardian acting for her child are refused, and so are initials that are not 1 to 4 letters. The signature
/// is a row of its own, with the step's date, and nothing changes it afterwards.
#[tokio::test]
async fn a_person_signs_their_commitments_alone() {
    let Some(w) = world().await else { return };
    let gina = w
        .person(w.site_a, "guardian", json!({ "actor_id": w.id["gina"] }))
        .await;
    let code = |r: (StatusCode, J)| (r.0, r.1["code"].clone());
    let refused = |c: &str| (StatusCode::CONFLICT, json!(c));
    let invalid = |c: &str| (StatusCode::UNPROCESSABLE_ENTITY, json!(c));
    let path = format!("/v1/onboarding/{gina}/sign/contract");
    let sign = async |who: &str, body: J| code(w.call("POST", &path, who, Some(body)).await);
    w.set(
        &gina,
        &[
            ("info_meeting_on", "2026-10-01"),
            ("rules_accepted_on", "2026-10-02"),
        ],
    )
    .await;
    assert_eq!(
        sign("gina", json!({ "initials": "GP" })).await,
        refused("onboarding.step_locked"),
        "a signature before the team's validation"
    );
    w.set(&gina, &[("record_validated_on", "2026-10-03")]).await;
    for who in ["manager", "coord_a"] {
        assert_eq!(
            sign(who, json!({ "initials": "GP" })).await,
            refused("onboarding.subject_only"),
            "{who} signs for the person"
        );
    }
    assert_eq!(
        sign("gus", json!({ "initials": "GP" })).await,
        (StatusCode::NOT_FOUND, json!("record.not_found")),
        "another guardian signs for gina"
    );
    // Another agency is told of gina what it is told of an id nobody has.
    let body = || Some(json!({ "initials": "GP" }));
    let nobody = format!("/v1/onboarding/{}/sign/contract", Uuid::new_v4());
    let unknown = w.call("POST", &nobody, "other", body()).await;
    assert_eq!(unknown.0, StatusCode::NOT_FOUND, "{}", unknown.1);
    assert_eq!(
        w.call("POST", &path, "other", body()).await,
        unknown,
        "ANOTHER AGENCY tells a hidden person from an unknown one"
    );
    let step = async |s: &str| {
        let p = format!("/v1/onboarding/{gina}/sign/{s}");
        code(w.call("POST", &p, "gina", body()).await)
    };
    assert_eq!(
        step("rules").await,
        refused("onboarding.step_kind_not_here"),
        "SIGN KIND: an acceptance is signed"
    );
    assert_eq!(
        step("nope").await,
        invalid("onboarding.unknown_step"),
        "SIGN UNKNOWN: a step of no journey is signed"
    );
    let acting = w
        .call_for(
            "POST",
            &path,
            "gina",
            Some("kid"),
            Some(json!({ "initials": "GP" })),
        )
        .await;
    assert_eq!(
        code(acting),
        refused("onboarding.subject_only"),
        "gina signs while acting for her child"
    );
    for bad in ["", "GPQRS", "G1", "  "] {
        assert_eq!(
            sign("gina", json!({ "initials": bad })).await,
            invalid("onboarding.sign.initials"),
            "initials {bad:?}"
        );
    }
    assert_eq!(
        sign("gina", json!({ "initials": "GP", "place": "North site" })).await,
        invalid("onboarding.sign.not_in_person"),
        "a place where the signing is not in person"
    );
    assert_eq!(
        sign("gina", json!({ "initials": "GP", "image_rights": true })).await,
        invalid("onboarding.sign.not_in_person"),
        "IMAGE RIGHTS ALONE: given where the signing is not in person"
    );
    assert_eq!(
        signatures(&w, &gina).await,
        vec![],
        "a refused signature left a row"
    );
    assert_eq!(
        states(&w.dossier("manager", &gina).await.1)[3],
        "contract:available"
    );

    let (st, j) = w
        .call("POST", &path, "gina", Some(json!({ "initials": "Gé" })))
        .await;
    assert_eq!(st, StatusCode::OK, "the person signs: {j}");
    let today = w.s.clock.now(w.manager.tenant).date_naive().to_string();
    assert_eq!(
        (states(&j)[3].as_str(), &j["steps"][3]["done_on"]),
        ("contract:completed", &json!(today)),
        "signed today"
    );
    let gid = json!(w.id["gina"]);
    assert_eq!(
        signatures(&w, &gina).await,
        vec![(gid, json!(1), json!("Gé"), J::Null, J::Null)],
        "one row: who signed, the version, the initials"
    );
    assert_eq!(
        sign("gina", json!({ "initials": "GP" })).await,
        refused("onboarding.step_done"),
        "signed once: the step's date stays"
    );
    // Nothing changes a signature, not even its signer on the kernel port.
    use kernel_api::{ListQuery, Record, RecordId, Records, RequestCtx, Value};
    let row = Records::list(
        &*w.s.kernel,
        &w.manager,
        "commitment_signatures",
        ListQuery::default(),
    )
    .await
    .unwrap()
    .remove(0);
    let Value::Uuid(id) = row["id"] else {
        panic!("{row:?}")
    };
    assert_eq!(
        row.get("site_id"),
        Some(&Value::Uuid(w.site_a)),
        "SIGNED AT THE PERSON'S SITE: the row's site is not the person's"
    );
    let fields = Record::from([
        ("version".to_string(), row["version"].clone()),
        ("initials".to_string(), Value::Text("XX".into())),
    ]);
    let as_gina = RequestCtx::user(w.tenant, kernel_api::ActorId(w.id["gina"]));
    for who in [&as_gina, &w.manager] {
        let r = Records::update(
            &*w.s.kernel,
            who,
            "commitment_signatures",
            RecordId(id),
            fields.clone(),
        )
        .await;
        assert!(r.is_err(), "a signature was changed: {r:?}");
    }
    assert_eq!(
        signatures(&w, &gina).await[0].2,
        json!("Gé"),
        "the initials stay"
    );
}

/// Signed in person, the place is required and image rights may be given; staff of the site read the signature.
#[tokio::test]
async fn an_in_person_signature_says_where() {
    // Their background check is another rule's (`a_dossier_is_validated_after_the_check`).
    let Some(w) = world_with(&[("background_check.dossier", json!(false))]).await else {
        return;
    };
    let tess = w
        .person(
            w.site_a,
            "tutor",
            json!({ "actor_id": w.id["tess"], "modes": ["in_person"] }),
        )
        .await;
    w.set(
        &tess,
        &[
            ("info_meeting_on", "2026-10-01"),
            ("rules_accepted_on", "2026-10-02"),
            ("record_validated_on", "2026-10-03"),
        ],
    )
    .await;
    // The agency's own version of its commitments is the one written on the row, not the platform's.
    w.s.kernel
        .set_tenant_setting(&w.settings, "onboarding.commitments_version", json!(3))
        .await
        .unwrap();
    let path = format!("/v1/onboarding/{tess}/sign/contract");
    let (st, j) = w
        .call("POST", &path, "tess", Some(json!({ "initials": "TS" })))
        .await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("onboarding.sign.place_required")
        ),
        "{j}"
    );
    let body = json!({ "initials": "TS", "place": " North site ", "image_rights": true });
    let (st, j) = w.call("POST", &path, "tess", Some(body)).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        signatures(&w, &tess).await,
        vec![(
            json!(w.id["tess"]),
            json!(3),
            json!("TS"),
            json!("North site"),
            json!(true)
        )],
        "AGENCY VERSION: the row carries the agency's version of the commitments"
    );
}

/// The row and the step's date are one write: of two signatures sent at once, one is taken and the other refused
/// whole, so no row is ever left without its step done.
#[tokio::test]
async fn a_signature_is_written_with_its_step_or_not_at_all() {
    let Some(w) = world().await else { return };
    let gina = w
        .person(w.site_a, "guardian", json!({ "actor_id": w.id["gina"] }))
        .await;
    w.set(
        &gina,
        &[
            ("info_meeting_on", "2026-10-01"),
            ("rules_accepted_on", "2026-10-02"),
            ("record_validated_on", "2026-10-03"),
        ],
    )
    .await;
    let path = format!("/v1/onboarding/{gina}/sign/contract");
    let body = || Some(json!({ "initials": "GP" }));
    let (a, b) = tokio::join!(
        w.call("POST", &path, "gina", body()),
        w.call("POST", &path, "gina", body())
    );
    let mut st = vec![a.0, b.0];
    st.sort();
    assert_eq!(
        st,
        vec![StatusCode::OK, StatusCode::CONFLICT],
        "{a:?} {b:?}"
    );
    assert_eq!(
        signatures(&w, &gina).await.len(),
        1,
        "ONE UNIT: a refused signature left its row"
    );
}
