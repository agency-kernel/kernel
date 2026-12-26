//! The rules a person record follows (k-person-rules, packs/tutoring/blueprints/individual.yaml), over HTTP on a real
//! database: the limits an agency sets (`rules[].settings`: a tutor's age, the engagement's dates, the postal code, the
//! roles that need a department) are its own, off until it sets one, and refuse no one already stored; what needs no
//! setting (an exit comment, a tutor's situation, a group of the learner's site, the hours of an availability) holds
//! always. The agency's clock is fixed, so each limit is tried on the day it changes.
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
    _db: TestDb,
    tenant: TenantId,
    /// Sites under one network; the coordinator manages the first only.
    sites: Vec<Uuid>,
    manager: String,
    /// The coordinator's user id, and who sets the agency's settings.
    coordinator_id: Uuid,
    admin: RequestCtx,
    /// Another agency's manager and site.
    other_manager: String,
    other_site: Uuid,
}

async fn world() -> Option<W> {
    let man = manifest::tutoring();
    let db = TestDb::new().await?;
    let (tenant, other) = (TenantId(Uuid::new_v4()), TenantId(Uuid::new_v4()));
    let net = Uuid::new_v4();
    let sites: Vec<Uuid> = (0..4).map(|_| Uuid::new_v4()).collect();
    db.add_tenant(tenant, true).await;
    let mut org = vec![(net, None, "Network")];
    for (site, name) in sites.iter().zip(["North", "South", "East", "West"]) {
        org.push((*site, Some(net), name));
    }
    db.add_org_named(tenant, &org).await;
    let [m, c, om, admin] = [(); 4].map(|()| Uuid::new_v4());
    db.bootstrap_member(tenant, ActorId(m), net, "manager", &[net])
        .await;
    db.bootstrap_member(tenant, ActorId(c), sites[0], "coordinator", &[sites[0]])
        .await;
    db.bootstrap_member(tenant, ActorId(admin), net, "coordinator", &[net])
        .await;
    db.add_tenant(other, true).await;
    let other_site = Uuid::new_v4();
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
    let token = |t, a| s.auth.issue(t, ActorId(a), 3600).unwrap();
    let manager = token(tenant, m);
    let other_manager = token(other, om);
    Some(W {
        s,
        _db: db,
        tenant,
        sites,
        manager,
        coordinator_id: c,
        admin: RequestCtx::user(tenant, ActorId(admin)),
        other_manager,
        other_site,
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
    async fn add(&self, tok: &str, entity: &str, body: J) -> String {
        let (st, j) = self
            .call("POST", &format!("/v1/records/{entity}"), tok, Some(body))
            .await;
        assert_eq!(st, StatusCode::CREATED, "{entity}: {j}");
        j["id"].as_str().unwrap().to_string()
    }
    async fn item(&self, tok: &str, kind: &str, code: &str) -> String {
        let body = json!({ "kind": kind, "code": code, "label": format!("Item {code}") });
        self.add(tok, "ref_item", body).await
    }
    /// A tutor of the first site, made by `tok` with `answers`.
    async fn join(&self, tok: &str, last: &str, answers: J) -> (StatusCode, J) {
        let mut body = json!({ "site_id": self.sites[0], "first_name": "Tia", "last_name": last, "kind": "tutor" });
        body.as_object_mut()
            .unwrap()
            .extend(answers.as_object().unwrap().clone());
        self.call("POST", "/v1/records/individual", tok, Some(body))
            .await
    }
    async fn patch(&self, entity: &str, id: &str, mut body: J) -> (StatusCode, J) {
        let path = format!("/v1/records/{entity}/{id}");
        let (_, cur) = self.call("GET", &path, &self.manager, None).await;
        body["version"] = cur["version"].clone();
        self.call("PATCH", &path, &self.manager, Some(body)).await
    }
    async fn set(&self, key: &str, v: J) {
        let k = &self.s.kernel;
        k.set_tenant_setting(&self.admin, key, v).await.unwrap();
    }
    /// The agency's day, at noon.
    fn today(&self, day: &str) {
        let at = format!("{day}T12:00:00Z").parse().unwrap();
        self.s.test_clock.set(self.tenant, at);
    }
    async fn accepted(&self, last: &str, answers: J) -> String {
        let (st, j) = self.join(&self.manager, last, answers.clone()).await;
        assert_eq!(st, StatusCode::CREATED, "{answers}: {j}");
        j["id"].as_str().unwrap().to_string()
    }
    async fn refused(&self, answers: J, code: &str) {
        let (st, j) = self.join(&self.manager, "Refused", answers.clone()).await;
        same(st, &j, code, &answers);
    }
}

fn same(st: StatusCode, j: &J, code: &str, what: &J) {
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::UNPROCESSABLE_ENTITY, &json!(code)),
        "PERSON RULE {code} for {what}: {j}"
    );
}

/// Without a setting nothing is limited: an upgrade refuses no agency's records.
#[tokio::test]
async fn an_agency_that_sets_nothing_is_not_limited() {
    let Some(w) = world().await else { return };
    w.today("2027-03-10");
    w.accepted(
        "Free",
        json!({ "birth_date": "2020-01-01", "engagement_starts_on": "2026-01-01",
        "engagement_custom_end_on": "2026-01-02", "postal_code": "SW1A 1AA" }),
    )
    .await;
}

/// The value a rule reads is the agency's own, once it sets one.
#[tokio::test]
async fn a_rule_reads_the_agencys_own_value() {
    let Some(w) = world().await else { return };
    w.today("2027-03-10");
    w.set("person.teaching_min_age", json!(30)).await;
    let young = json!({ "birth_date": "2007-01-01" });
    let (st, j) = w.join(&w.manager, "Refused", young).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "OWN SETTING: {j}");
}

/// The minimum age counts whole years, the birthday included, for a tutor only, and is the agency's own.
#[tokio::test]
async fn a_tutor_has_the_age_the_agency_asks() {
    let Some(w) = world().await else { return };
    w.today("2027-03-10");
    let young = json!({ "birth_date": "2012-03-11" });
    let stored = w.accepted("Before", young.clone()).await;
    w.set("person.teaching_min_age", json!(15)).await;
    let code = "individual.tutor_too_young";
    w.refused(young.clone(), code).await;
    w.accepted("Birthday", json!({ "birth_date": "2012-03-10" }))
        .await;
    w.accepted("Unknown", json!({})).await;
    let pupil = json!({ "birth_date": "2012-03-11", "kind": "learner" });
    let pupil = w.accepted("Pupil", pupil).await;
    // A pupil who becomes a tutor is held to it; someone stored before the setting is left alone.
    let (st, j) = w
        .patch("individual", &pupil, json!({ "kind": "tutor" }))
        .await;
    same(st, &j, code, &json!("a pupil made tutor"));
    let again = json!({ "city": "Northtown", "birth_date": "2012-03-11" });
    let (st, j) = w.patch("individual", &stored, again).await;
    assert_eq!(st, StatusCode::OK, "STORED BEFORE the setting stays: {j}");
    // Another agency sets nothing.
    let site = w.other_site;
    let theirs = json!({ "site_id": site, "first_name": "Tia", "last_name": "Theirs", "kind": "tutor",
        "birth_date": "2012-03-11" });
    w.add(&w.other_manager, "individual", theirs).await;
}

/// The start is not before today and an agreed end leaves the agency's months, once it asks for them.
#[tokio::test]
async fn an_engagement_keeps_to_the_agencys_dates() {
    let Some(w) = world().await else { return };
    w.today("2027-03-10");
    w.set("person.engagement_past_start", json!(false)).await;
    w.set("person.engagement_min_months", json!(3)).await;
    let dates =
        |from: &str, to: J| json!({ "engagement_starts_on": from, "engagement_custom_end_on": to });
    w.refused(
        dates("2027-03-09", J::Null),
        "individual.engagement_start_past",
    )
    .await;
    let id = w.accepted("Today", dates("2027-03-10", J::Null)).await;
    let short = "individual.engagement_too_short";
    for (from, to) in [
        ("2027-03-15", "2027-06-14"),
        ("2027-11-15", "2028-02-14"),
        ("2027-03-15", "2027-03-15"),
        ("2027-03-15", "2027-03-14"),
    ] {
        w.refused(dates(from, json!(to)), short).await;
    }
    w.accepted("Spring", dates("2027-03-15", json!("2027-06-15")))
        .await;
    w.accepted("Winter", dates("2027-11-15", json!("2028-02-15")))
        .await;
    // Later, the same start sent back with another change is no new start; a new past one is.
    w.today("2027-04-20");
    let same_start = json!({ "city": "Northtown", "engagement_starts_on": "2027-03-10" });
    let (st, j) = w.patch("individual", &id, same_start).await;
    assert_eq!(st, StatusCode::OK, "UNCHANGED START stays: {j}");
    let moved = json!({ "engagement_starts_on": "2027-04-19" });
    let (st, j) = w.patch("individual", &id, moved.clone()).await;
    same(st, &j, "individual.engagement_start_past", &moved);
}

/// A postal code has the agency's number of digits, and only digits.
#[tokio::test]
async fn a_postal_code_has_the_agencys_digits() {
    let Some(w) = world().await else { return };
    w.set("person.postal_code_digits", json!(5)).await;
    for bad in ["7500", "750011", "7500A", "-7500", "+7500", "75 01"] {
        let code = json!({ "postal_code": bad });
        w.refused(code, "individual.postal_code_invalid").await;
    }
    for good in ["75001", "01000"] {
        w.accepted(good, json!({ "postal_code": good })).await;
    }
}

/// The exit reason coded `other` needs its comment; any other one does not.
#[tokio::test]
async fn another_exit_reason_is_explained() {
    let Some(w) = world().await else { return };
    let other = w.item(&w.manager, "exit_reason", "other").await;
    let moved = w.item(&w.manager, "exit_reason", "moved").await;
    let code = "individual.exit_comment_missing";
    w.refused(json!({ "exit_reason_id": other }), code).await;
    let told = json!({ "exit_reason_id": other, "exit_reason": "Changed job" });
    let id = w.accepted("Told", told).await;
    let erase = json!({ "exit_reason": null });
    let (st, j) = w.patch("individual", &id, erase.clone()).await;
    same(st, &j, code, &erase);
    w.accepted("Moved", json!({ "exit_reason_id": moved }))
        .await;
}

/// Only a tutor has an employer; a situation is anyone's.
#[tokio::test]
async fn an_employer_is_a_tutors() {
    let Some(w) = world().await else { return };
    let item = w.item(&w.manager, "situation", "employed").await;
    let firm = w.item(&w.manager, "employer", "firm").await;
    let code = "individual.employer_of_tutor_only";
    for kind in ["tutor", "learner", "guardian", "staff"] {
        w.accepted("Anyone", json!({ "kind": kind, "situation_id": item }))
            .await;
    }
    for answer in [
        json!({ "employer_id": firm }),
        json!({ "employer_other": "A shop" }),
    ] {
        w.accepted("Tutor", answer.clone()).await;
        for kind in ["learner", "guardian", "staff"] {
            let mut other = answer.clone();
            other["kind"] = json!(kind);
            w.refused(other, code).await;
        }
    }
}

/// Only a learner has specialties, each from the agency's list of them.
#[tokio::test]
async fn a_specialty_is_a_learners() {
    let Some(w) = world().await else { return };
    let item = w.item(&w.manager, "specialty", "physics").await;
    let level = w.item(&w.manager, "level", "high").await;
    let learner = |id: &str| json!({ "kind": "learner", "specialty_ids": [id] });
    let id = w.accepted("Pupil", learner(&item)).await;
    let (st, j) = w.join(&w.manager, "Refused", learner(&level)).await;
    assert_eq!(
        (st, &j["params"]["field"]),
        (StatusCode::NOT_FOUND, &json!("specialty_ids")),
        "SPECIALTY LIST: {j}"
    );
    let code = "individual.specialty_of_learner_only";
    w.refused(json!({ "specialty_ids": [item] }), code).await;
    let grown = json!({ "kind": "tutor" });
    let (st, j) = w.patch("individual", &id, grown.clone()).await;
    same(st, &j, code, &grown);
    w.accepted("Tutor", json!({ "specialty_ids": [] })).await;
}

/// A linked staff person whose role the agency lists has a department; a role it does not list needs none.
#[tokio::test]
async fn a_listed_role_needs_a_department() {
    let Some(w) = world().await else { return };
    let staff = json!({ "kind": "staff", "actor_id": w.coordinator_id });
    let before = w.accepted("Before", staff.clone()).await;
    w.patch("individual", &before, json!({ "actor_id": null }))
        .await;
    w.set("person.department_roles", json!(["manager"])).await;
    let unlisted = w.accepted("Unlisted", staff.clone()).await;
    w.patch("individual", &unlisted, json!({ "actor_id": null }))
        .await;
    let listed = json!(["manager", "coordinator"]);
    w.set("person.department_roles", listed).await;
    w.refused(staff.clone(), "individual.department_missing")
        .await;
    let mut whole = staff;
    whole["department"] = json!("North");
    let id = w.accepted("Whole", whole).await;
    let erase = json!({ "department": null });
    let (st, j) = w.patch("individual", &id, erase.clone()).await;
    same(st, &j, "individual.department_missing", &erase);
}

/// A learner's group is one of their own site, when the group is given and when the site changes.
#[tokio::test]
async fn a_group_is_of_the_learners_site() {
    let Some(w) = world().await else { return };
    let m = w.manager.clone();
    let group = |site: Uuid| json!({ "site_id": site, "name": "Group" });
    let own = w.add(&m, "cohort", group(w.sites[0])).await;
    let far = w.add(&m, "cohort", group(w.sites[1])).await;
    let learner = json!({ "site_id": w.sites[0], "first_name": "Lou", "last_name": "Stone", "level": "adult" });
    let id = w.add(&m, "learner", learner).await;
    let assign = format!("/v1/records/learner/{id}/assign_group");
    let code = "learner.group_of_other_site";
    let give = |g: String| {
        w.call(
            "POST",
            &assign,
            &m,
            Some(json!({ "group_id": g, "version": 1 })),
        )
    };
    let (st, j) = give(far).await;
    same(st, &j, code, &json!("a far group"));
    let (st, j) = give(own).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let away = json!({ "site_id": w.sites[1] });
    let (st, j) = w.patch("learner", &id, away.clone()).await;
    same(st, &j, code, &away);
}

/// An availability ends after it starts within one day, and its last day is not before its first; a day off may be
/// the whole day, written 0 to 0.
#[tokio::test]
async fn an_availability_makes_sense() {
    let Some(w) = world().await else { return };
    let window = |kind: &str, from: i64, to: i64, until: J| {
        json!({ "site_id": w.sites[0], "party_id": w.coordinator_id, "kind": kind, "weekday": "mon",
            "start_minute": from, "end_minute": to, "valid_from": "2027-03-10", "valid_until": until })
    };
    let hours = "availability.hours_invalid";
    let dates = "availability.dates_invalid";
    for (body, code) in [
        (window("available", 600, 600, J::Null), hours),
        (window("available", 660, 600, J::Null), hours),
        (window("available", -1, 600, J::Null), hours),
        (window("available", 600, 1441, J::Null), hours),
        (window("available", 0, 0, J::Null), hours),
        (window("available", 600, 660, json!("2027-03-09")), dates),
    ] {
        let path = "/v1/records/availability";
        let (st, j) = w.call("POST", path, &w.manager, Some(body.clone())).await;
        same(st, &j, code, &body);
    }
    for body in [
        window("available", 0, 1440, json!("2027-03-10")),
        window("unavailable", 0, 0, J::Null),
    ] {
        w.add(&w.manager, "availability", body).await;
    }
}

/// How many pupils a tutor would like and in which programmes: a tutor's answers only, each programme one of the
/// agency's own.
#[tokio::test]
async fn a_tutor_says_what_they_offer() {
    let Some(w) = world().await else { return };
    let programme = |tok: String, label: &'static str| {
        let w = &w;
        async move { w.add(&tok, "programme", json!({ "label": label })).await }
    };
    let maths = programme(w.manager.clone(), "Maths support").await;
    let reading = programme(w.manager.clone(), "Reading support").await;
    let foreign = programme(w.other_manager.clone(), "Elsewhere").await;
    let offer = json!({ "pupils_wanted": 3, "programme_ids": [maths, reading] });
    let id = w.accepted("Offer", offer.clone()).await;
    let path = format!("/v1/records/individual/{id}");
    let (_, j) = w.call("GET", &path, &w.manager, None).await;
    assert_eq!(j["pupils_wanted"], 3, "{j}");
    assert_eq!(j["programme_ids"], json!([maths, reading]), "{j}");
    let list = "/v1/records/individual?q=Offer";
    let (_, j) = w.call("GET", list, &w.manager, None).await;
    let labels = &j["items"][0]["programme_labels"];
    assert_eq!(labels[0]["label"], "Maths support", "{j}");

    let code = "individual.offer_of_tutor_only";
    let staff = json!({ "kind": "staff" });
    for one in ["pupils_wanted", "programme_ids"] {
        let of_pupil = json!({ "kind": "learner", one: offer[one] });
        let (st, j) = w.join(&w.manager, "Pupil", of_pupil).await;
        assert_eq!(
            (st, &j["code"]),
            (StatusCode::UNPROCESSABLE_ENTITY, &json!(code)),
            "ONLY A TUTOR has {one}: {j}"
        );
    }
    let (st, j) = w.patch("individual", &id, staff.clone()).await;
    same(st, &j, code, &staff);

    for (n, st) in [(0, 422), (1, 201), (100, 201), (101, 422)] {
        let (got, j) = w
            .join(&w.manager, "Count", json!({ "pupils_wanted": n }))
            .await;
        assert_eq!(got.as_u16(), st, "PUPILS WANTED {n}: {j}");
    }
    let wish = json!({ "programme_ids": [foreign] });
    let (st, j) = w.join(&w.manager, "Foreign", wish).await;
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::NOT_FOUND, &json!("field.ref_not_found")),
        "ANOTHER AGENCY'S programme: {j}"
    );
}
