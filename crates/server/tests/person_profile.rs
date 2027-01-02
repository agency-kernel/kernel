//! What a person answers when they join (k-person-profile-fields, packs/tutoring/blueprints/individual.yaml), over HTTP
//! on a real database: each answer taken from a list of the agency holds one item of its own list; a choice and its
//! "Other" text exclude each other; the wished sites keep their order, at most three, none the writer cannot see; the
//! situation's code stays beside its id when the item is renamed; and the second contact, a third person, is read by
//! the person's own staff and the person, by nobody else.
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
    net: Uuid,
    /// Sites under one network; the coordinator manages the first only.
    sites: Vec<Uuid>,
    manager: String,
    coordinator: String,
    remote: String,
    /// A manager of another agency.
    other_manager: String,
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
    let (m, c, r, om) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    db.bootstrap_member(tenant, ActorId(m), net, "manager", &[net])
        .await;
    db.bootstrap_member(tenant, ActorId(c), sites[0], "coordinator", &[sites[0]])
        .await;
    db.bootstrap_member(tenant, ActorId(r), net, "remote_coordinator", &[net])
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
    let (manager, coordinator, remote) = (token(tenant, m), token(tenant, c), token(tenant, r));
    let other_manager = token(other, om);
    Some(W {
        s,
        db,
        tenant,
        net,
        sites,
        manager,
        coordinator,
        remote,
        other_manager,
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
    async fn get(&self, tok: &str, id: &str) -> J {
        let (st, j) = self
            .call("GET", &format!("/v1/records/individual/{id}"), tok, None)
            .await;
        assert_eq!(st, StatusCode::OK, "{j}");
        j
    }
    async fn patch(&self, entity: &str, id: &str, body: J) -> (StatusCode, J) {
        self.patch_as(&self.manager, entity, id, body).await
    }
    async fn patch_as(&self, tok: &str, entity: &str, id: &str, mut body: J) -> (StatusCode, J) {
        let path = format!("/v1/records/{entity}/{id}");
        let (_, cur) = self.call("GET", &path, &self.manager, None).await;
        body["version"] = cur["version"].clone();
        self.call("PATCH", &path, tok, Some(body)).await
    }
    /// The row of `last` in the list `tok` reads (labels are on list rows).
    async fn row(&self, tok: &str, last: &str) -> J {
        let (_, j) = self.call("GET", "/v1/records/individual", tok, None).await;
        let rows = j["items"].as_array().unwrap();
        rows.iter()
            .find(|r| r["last_name"] == last)
            .unwrap()
            .clone()
    }
}

/// Each list answer takes an item of its own list and of the writer's agency; an item of another list, another
/// agency's and an id nobody holds answer alike. The partner and the club are partner records of their own kind.
#[tokio::test]
async fn each_answer_takes_one_item_of_its_own_list() {
    let Some(w) = world().await else { return };
    let m = w.manager.clone();
    let level = w.item(&m, "level", "middle").await;
    let partner = |kind: &'static str| json!({ "kind": kind, "name": format!("A {kind}") });
    let firm = w.add(&m, "partner", partner("partner")).await;
    let club = w.add(&m, "partner", partner("sport_club")).await;
    let nobody = Uuid::new_v4().to_string();
    let mut cases = vec![
        ("partner_id", firm.clone(), club.clone(), nobody.clone()),
        ("club_id", club, firm, nobody),
    ];
    for (field, kind) in [
        ("situation_id", "situation"),
        ("employer_id", "employer"),
        ("sector_id", "sector"),
        ("establishment_id", "establishment"),
        ("curriculum_id", "curriculum"),
        ("exit_reason_id", "exit_reason"),
    ] {
        let good = w.item(&m, kind, "one").await;
        let theirs = w.item(&w.other_manager, kind, "one").await;
        cases.push((field, good, level.clone(), theirs));
    }
    let mut all = json!({});
    for (field, good, other_list, not_ours) in &cases {
        for wrong in [other_list, not_ours] {
            let (st, j) = w.join(&m, "Refused", json!({ *field: wrong })).await;
            assert_eq!(
                (st, &j["code"], &j["params"]["field"]),
                (
                    StatusCode::NOT_FOUND,
                    &json!("field.ref_not_found"),
                    &json!(field)
                ),
                "ITS OWN LIST only for {field}: {j}"
            );
        }
        all[*field] = json!(good);
    }
    let (st, j) = w.join(&m, "Whole", all.clone()).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let read = w.get(&m, j["id"].as_str().unwrap()).await;
    for (field, id) in all.as_object().unwrap() {
        assert_eq!(&read[field], id, "{field} is kept");
    }
}

/// Each list is the agency's own: an item a manager adds is offered at once and taken by the form, one they retire is
/// neither, and stays on the person who holds it. The picker's rule is told to the client with the field.
#[tokio::test]
async fn an_added_item_is_offered_and_a_retired_one_is_not() {
    let Some(w) = world().await else { return };
    let m = w.manager.clone();
    let (_, meta) = w.call("GET", "/v1/meta/individual", &m, None).await;
    for kind in [
        "situation",
        "employer",
        "sector",
        "establishment",
        "curriculum",
        "exit_reason",
    ] {
        let field = format!("{kind}_id");
        let offered = async |code: &str| {
            let q = format!("/v1/records/ref_item?f.kind={kind}&f.status=active&q={code}");
            let (st, j) = w.call("GET", &q, &w.coordinator, None).await;
            assert_eq!(st, StatusCode::OK, "{j}");
            j["items"].as_array().unwrap().len()
        };
        assert_eq!(offered("bakery").await, 0, "{kind}");
        let item = w.item(&m, kind, "bakery").await;
        assert_eq!(offered("bakery").await, 1, "{kind}: a value just added");
        let (st, held) = w.join(&m, "Held", json!({ &field: item })).await;
        assert_eq!(st, StatusCode::CREATED, "{kind}: {held}");
        let path = format!("/v1/records/ref_item/{item}/archive");
        let (st, j) = w.call("POST", &path, &m, Some(json!({}))).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        assert_eq!(offered("bakery").await, 0, "{kind}: a retired value");
        let (st, j) = w.join(&m, "Anew", json!({ &field: item })).await;
        assert_eq!(
            (st, &j["code"]),
            (StatusCode::NOT_FOUND, &json!("field.ref_not_found")),
            "a retired {kind} is taken by a new person: {j}"
        );
        let who = held["id"].as_str().unwrap();
        let (st, j) = w
            .patch(
                "individual",
                who,
                json!({ "first_name": "Ava", &field: item }),
            )
            .await;
        assert_eq!(
            (st, &j[&field]),
            (StatusCode::OK, &json!(item)),
            "{kind}: kept by who holds it"
        );
        let told = meta["fields"].as_array().unwrap().iter();
        let told = told.clone().find(|f| f["name"] == json!(field)).unwrap();
        assert_eq!(told["source"]["live"], json!(["active"]), "{field}: {told}");
    }
}

/// The establishment is one of the department given; without a department any is, and one that says no area always is.
#[tokio::test]
async fn an_establishment_is_of_the_department_given() {
    let Some(w) = world().await else { return };
    let m = w.manager.clone();
    let mut schools = vec![];
    for (code, area) in [
        ("north", json!("75")),
        ("south", json!("69")),
        ("any", J::Null),
    ] {
        let b = json!({ "kind": "establishment", "code": code, "label": code, "area": area });
        schools.push(w.add(&m, "ref_item", b).await);
    }
    let [north, south, any] = &schools[..] else {
        panic!()
    };
    let q = "/v1/records/ref_item?f.kind=establishment&f.area=75";
    let (_, j) = w.call("GET", q, &w.coordinator, None).await;
    let found = j["items"].as_array().unwrap().iter();
    let found: Vec<_> = found.map(|r| r["id"].as_str().unwrap()).collect();
    assert_eq!(found, [north.as_str()], "FOUND BY ITS AREA: {j}");
    let answers = |(st, j): (StatusCode, J)| (st, j["code"].clone(), j["params"]["field"].clone());
    let field = json!("establishment_id");
    let elsewhere = (
        StatusCode::NOT_FOUND,
        json!("field.ref_not_found"),
        field.clone(),
    );
    for (school, department, taken) in [
        (north, json!("75"), true),
        (south, json!("75"), false),
        (any, json!("75"), true),
        (south, J::Null, true),
    ] {
        let b = json!({ "establishment_id": school, "establishment_department": department });
        let got = answers(w.join(&m, "Pupil", b).await);
        let want = if taken {
            (StatusCode::CREATED, J::Null, J::Null)
        } else {
            elsewhere.clone()
        };
        assert_eq!(got, want, "A SCHOOL OF {department}");
    }
    let b = json!({ "establishment_id": north, "establishment_department": "75" });
    let (_, j) = w.join(&m, "Moved", b).await;
    let who = j["id"].as_str().unwrap();
    let b = json!({ "establishment_department": "69" });
    let got = answers(w.patch("individual", who, b).await);
    let outdated = (
        StatusCode::UNPROCESSABLE_ENTITY,
        json!("field.choice_outdated"),
        field,
    );
    assert_eq!(got, outdated, "THE DEPARTMENT CHANGED ALONE");
    let b = json!({ "establishment_department": "69", "establishment_id": south });
    assert_eq!(
        answers(w.patch("individual", who, b).await).0,
        StatusCode::OK
    );
}

/// A choice and its "Other" text exclude each other, on create and on a later edit of either.
#[tokio::test]
async fn a_choice_excludes_its_other_text() {
    let Some(w) = world().await else { return };
    let m = w.manager.clone();
    for (kind, id, other) in [
        ("employer", "employer_id", "employer_other"),
        ("establishment", "establishment_id", "establishment_other"),
    ] {
        let item = w.item(&m, kind, "one").await;
        let refused = |(st, j): (StatusCode, J), what: &str| {
            assert_eq!(
                (st, &j["code"]),
                (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    &json!("individual.other_with_choice")
                ),
                "ONE OR THE OTHER for {kind}, {what}: {j}"
            );
        };
        let both = json!({ id: item, other: "Another place" });
        refused(w.join(&m, "Both", both).await, "on create");
        let (st, j) = w.join(&m, "Free", json!({ other: "Another place" })).await;
        assert_eq!(st, StatusCode::CREATED, "free text alone: {j}");
        let who = j["id"].as_str().unwrap();
        refused(
            w.patch("individual", who, json!({ id: item })).await,
            "a choice added to the text",
        );
        let swap = json!({ id: item, other: null });
        let (st, j) = w.patch("individual", who, swap).await;
        assert_eq!(st, StatusCode::OK, "the choice replaces the text: {j}");
        refused(
            w.patch("individual", who, json!({ other: "Again" })).await,
            "a text added to the choice",
        );
    }
}

/// The wished sites keep the order given, at most three, each once. A coordinator names only sites they see: a site
/// outside their reach answers like an id nobody holds.
#[tokio::test]
async fn wished_sites_are_ranked_at_most_three() {
    let Some(w) = world().await else { return };
    let (m, s) = (w.manager.clone(), w.sites.clone());
    let wish = |ids: &[Uuid]| json!({ "wish_site_ids": ids });
    let (st, j) = w.join(&m, "Ranked", wish(&[s[2], s[0], s[1]])).await;
    assert_eq!(st, StatusCode::CREATED, "three wishes: {j}");
    let id = j["id"].as_str().unwrap().to_string();
    assert_eq!(
        w.get(&m, &id).await["wish_site_ids"],
        json!([s[2], s[0], s[1]]),
        "THE RANK is the order given"
    );
    let labels = w.row(&m, "Ranked").await["wish_site_labels"].clone();
    assert_eq!(labels[0]["label"], json!("East"), "{labels}");
    let (st, j) = w.patch("individual", &id, wish(&s)).await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("individual.too_many_wishes")
        ),
        "AT MOST THREE wishes: {j}"
    );
    let (st, j) = w.patch("individual", &id, wish(&[s[1], s[1]])).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "one site twice: {j}");
    let by_site_staff = |site: Uuid| w.patch_as(&w.coordinator, "individual", &id, wish(&[site]));
    let hidden = by_site_staff(s[3]).await;
    let unknown = by_site_staff(Uuid::new_v4()).await;
    assert_eq!(
        (hidden.0, &hidden.1["code"]),
        (StatusCode::NOT_FOUND, &json!("field.ref_not_found")),
        "A SITE OUT OF REACH that the person does not hold: {}",
        hidden.1
    );
    assert_eq!(hidden, unknown, "a site out of reach reads like no site");
    // A site out of the writer's reach that the person already wished for stays, wherever it is put.
    let reorder = |ids: &[Uuid]| w.patch_as(&w.coordinator, "individual", &id, wish(ids));
    let (st, j) = reorder(&[s[0], s[2], s[1]]).await;
    assert_eq!(st, StatusCode::OK, "A WISH ALREADY HELD stays: {j}");
    assert_eq!(
        w.get(&m, &id).await["wish_site_ids"],
        json!([s[0], s[2], s[1]])
    );
    let (st, j) = reorder(&[s[0]]).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = reorder(&[s[0], s[1]]).await;
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::NOT_FOUND, &json!("field.ref_not_found")),
        "ONLY WHAT IT HOLDS NOW, not what it held: {j}"
    );
}

/// The situation's code is kept beside its id and stays when the item is renamed, so a condition on the code holds;
/// the label follows the new name. People are found by the answers given.
#[tokio::test]
async fn a_renamed_situation_keeps_its_code() {
    let Some(w) = world().await else { return };
    let m = w.manager.clone();
    let student = w.item(&m, "situation", "student").await;
    let (st, j) = w.join(&m, "Stu", json!({ "situation_id": student })).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let shown = |r: &J| (r["situation_code"].clone(), r["situation_label"].clone());
    let before = w.row(&m, "Stu").await;
    assert_eq!(shown(&before), (json!("student"), json!("Item student")));
    let (st, j) = w
        .patch(
            "ref_item",
            &student,
            json!({ "label": "In higher education" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let after = w.row(&m, "Stu").await;
    assert_eq!(
        shown(&after),
        (json!("student"), json!("In higher education")),
        "THE CODE stays, the label follows"
    );
    let q = format!("/v1/records/individual?f.situation_id={student}");
    let (st, j) = w.call("GET", &q, &m, None).await;
    assert_eq!((st, &j["total"]), (StatusCode::OK, &json!(1)), "{j}");
}

/// A tutor says whether they want their volunteering recognised, one of the four answers; nobody else does.
#[tokio::test]
async fn a_tutor_says_whether_their_volunteering_is_recognised() {
    let Some(w) = world().await else { return };
    let m = w.manager.clone();
    let (st, j) = w.join(&m, "Keen", json!({ "recognition": "yes" })).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let (st, j) = w.join(&m, "Plain", json!({})).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let path = "/v1/records/individual?f.recognition=yes";
    let (_, j) = w.call("GET", path, &w.coordinator, None).await;
    let names = j["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["last_name"]);
    assert_eq!(names.collect::<Vec<_>>(), ["Keen"], "FILTERED: {j}");
    let (st, j) = w.join(&m, "Odd", json!({ "recognition": "maybe" })).await;
    assert_eq!(
        st,
        StatusCode::UNPROCESSABLE_ENTITY,
        "AN ANSWER OFF THE LIST: {j}"
    );
    let (st, j) = w
        .join(
            &m,
            "Pupil",
            json!({ "kind": "learner", "recognition": "yes" }),
        )
        .await;
    let code = j["code"].as_str();
    let only = Some("individual.recognition_of_tutor_only");
    assert_eq!(
        (st, code),
        (StatusCode::UNPROCESSABLE_ENTITY, only),
        "A PUPIL ANSWERS: {j}"
    );
    // Nor does one who answered as a tutor and is then a pupil.
    let keen = w.row(&m, "Keen").await;
    let turned = json!({ "kind": "learner" });
    let (st, j) = w
        .patch("individual", keen["id"].as_str().unwrap(), turned)
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, only),
        "A TUTOR WHO ANSWERED TURNS PUPIL: {j}"
    );
}

/// The second contact is a third person: the staff of the person's site and the person read it; a remote coordinator,
/// who reads the person and their other answers, reads null. The person reads no partner's name: partners are
/// staff-only.
#[tokio::test]
async fn the_second_contact_is_read_by_own_staff_and_the_person() {
    let Some(w) = world().await else { return };
    let contact = [
        ("second_contact_name", "Kim Second"),
        ("second_contact_link", "Neighbour"),
        ("second_contact_email", "kim@example.test"),
        ("second_contact_phone", "+15550188"),
    ];
    let me = Uuid::new_v4();
    w.db.bootstrap_member(w.tenant, ActorId(me), w.sites[0], "tutor", &[])
        .await;
    let firm = json!({ "kind": "partner", "name": "Firm" });
    let firm = w.add(&w.manager, "partner", firm).await;
    let mut answers = json!({ "actor_id": me, "employer_other": "The bakery", "partner_id": firm });
    for (field, v) in contact {
        answers[field] = json!(v);
    }
    let (st, j) = w.join(&w.manager, "Own", answers).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let id = j["id"].as_str().unwrap().to_string();
    let mine = w.s.auth.issue(w.tenant, ActorId(me), 3600).unwrap();
    for (field, v) in contact {
        for (who, tok) in [("staff", &w.coordinator), ("the person", &mine)] {
            assert_eq!(w.get(tok, &id).await[field], v, "{who} reads {field}");
        }
        assert_eq!(
            w.get(&w.remote, &id).await[field],
            J::Null,
            "A THIRD PERSON shown to a remote coordinator: {field}"
        );
    }
    let read = w.get(&w.remote, &id).await;
    assert_eq!(read["employer_other"], "The bakery", "an ordinary answer");
    assert_eq!(w.row(&w.manager, "Own").await["partner_label"], "Firm");
    assert_eq!(
        w.row(&mine, "Own").await["partner_label"],
        J::Null,
        "the person reads a partner's name"
    );
}

/// A situation tells of a guardian's work or a pupil's schooling. It is read as the person's other answers are (school,
/// employer): the staff who see the person and the person; the staff of another site do not see the person at all, and
/// a child's guardian, who reads the child's birth date, reads no situation: not its id, label or code.
#[tokio::test]
async fn a_situation_is_read_by_staff_and_the_person_and_no_guardian() {
    let Some(w) = world().await else { return };
    let item = w.item(&w.manager, "situation", "looking").await;
    let far = Uuid::new_v4();
    w.db.bootstrap_member(
        w.tenant,
        ActorId(far),
        w.sites[1],
        "coordinator",
        &[w.sites[1]],
    )
    .await;
    let far = w.s.auth.issue(w.tenant, ActorId(far), 3600).unwrap();
    let shown = |r: &J| ["situation_id", "situation_label", "situation_code"].map(|f| r[f].clone());
    let whole = [json!(item), json!("Item looking"), json!("looking")];
    let nothing = [J::Null, J::Null, J::Null];
    let mut child: Option<Uuid> = None;
    for (kind, role) in [
        ("learner", "learner"),
        ("guardian", "parent"),
        ("tutor", "tutor"),
    ] {
        let me = Uuid::new_v4();
        w.db.bootstrap_member(w.tenant, ActorId(me), w.sites[0], role, &[])
            .await;
        if let ("parent", Some(child)) = (role, child) {
            w.db.exec(&format!(
                "UPDATE memberships SET children = '[\"{child}\"]' WHERE tenant_id = '{}' AND actor_id = '{me}'",
                w.tenant.0
            ))
            .await;
        }
        let answers = json!({ "kind": kind, "situation_id": item, "birth_date": "1990-05-01" });
        let (st, j) = w.join(&w.manager, kind, answers).await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        let id = j["id"].as_str().unwrap().to_string();
        w.db.exec(&format!(
            "UPDATE individuals SET actor_id = '{me}' WHERE id = '{id}'"
        ))
        .await;
        let mine = w.s.auth.issue(w.tenant, ActorId(me), 3600).unwrap();
        for (who, tok) in [
            ("a manager", &w.manager),
            ("their coordinator", &w.coordinator),
            ("a remote coordinator", &w.remote),
            ("the person", &mine),
        ] {
            let row = w.row(tok, kind).await;
            assert_eq!(shown(&row), whole, "situation of a {kind} read by {who}");
            assert_eq!(w.get(tok, &id).await["situation_id"], whole[0], "{who}");
        }
        let path = format!("/v1/records/individual/{id}");
        let (st, _) = w.call("GET", &path, &far, None).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "a coordinator of another site");
        if role == "learner" {
            child = Some(me);
        }
        if role == "parent" {
            let row = w.row(&mine, "learner").await;
            assert_eq!(row["birth_date"], "1990-05-01", "a guardian of the child");
            assert_eq!(
                shown(&row),
                nothing,
                "SITUATION of a child read by a guardian"
            );
        }
    }
}

/// SCR-MOBUI-131: a pupil sees their school and their level by name on their own record, not two ids.
#[tokio::test]
async fn a_pupil_reads_their_school_and_level_by_name() {
    let Some(w) = world().await else { return };
    let level = w.item(&w.manager, "level", "grade_6").await;
    let school = w.item(&w.manager, "establishment", "north_school").await;
    let me = Uuid::new_v4();
    w.db.bootstrap_member(w.tenant, ActorId(me), w.sites[0], "learner", &[])
        .await;
    let answers = json!({ "kind": "learner", "level_id": level, "establishment_id": school });
    for last in ["Own", "Classmate"] {
        let (st, j) = w.join(&w.manager, last, answers.clone()).await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
    }
    w.db.exec(&format!(
        "UPDATE individuals SET actor_id = '{me}' WHERE last_name = 'Own'"
    ))
    .await;
    let mine = w.s.auth.issue(w.tenant, ActorId(me), 3600).unwrap();
    let (_, j) = w.call("GET", "/v1/records/individual", &mine, None).await;
    let rows = j["items"].as_array().unwrap();
    let names = ["last_name", "level_label", "establishment_label"];
    let read: Vec<_> = rows.iter().map(|r| names.map(|f| r[f].clone())).collect();
    assert_eq!(
        read,
        [["Own", "Item grade_6", "Item north_school"].map(|v| json!(v))],
        "A PUPIL DOES NOT READ THEIR SCHOOL AND LEVEL BY NAME, OR READS ANOTHER'S"
    );
}

/// Why a person left is for the staff of their site: a remote coordinator and the person read null, and a remote
/// coordinator finds nobody by it.
#[tokio::test]
async fn an_exit_reason_is_for_the_staff_of_the_person_only() {
    let Some(w) = world().await else { return };
    let moved = w.item(&w.manager, "exit_reason", "moved").await;
    let me = Uuid::new_v4();
    w.db.bootstrap_member(w.tenant, ActorId(me), w.sites[0], "tutor", &[])
        .await;
    let answers = json!({ "actor_id": me, "exit_reason_id": moved });
    let (st, j) = w.join(&w.manager, "Gone", answers).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let id = j["id"].as_str().unwrap().to_string();
    let mine = w.s.auth.issue(w.tenant, ActorId(me), 3600).unwrap();
    let reason = |r: J| r["exit_reason_id"].clone();
    assert_eq!(reason(w.get(&w.coordinator, &id).await), json!(moved));
    for (who, tok) in [("a remote coordinator", &w.remote), ("the person", &mine)] {
        assert_eq!(
            reason(w.get(tok, &id).await),
            J::Null,
            "WHY THEY LEFT shown to {who}"
        );
    }
    let q = format!("/v1/records/individual?f.exit_reason_id={moved}");
    for (tok, n) in [(&w.coordinator, 1), (&w.remote, 0)] {
        let (st, j) = w.call("GET", &q, tok, None).await;
        assert_eq!((st, &j["total"]), (StatusCode::OK, &json!(n)), "{j}");
    }
}

/// The name of the reason is read where the reason itself is, and nowhere else.
#[tokio::test]
async fn an_exit_reason_is_read_by_its_name_with_the_reason_only() {
    let Some(w) = world().await else { return };
    let moved = w.item(&w.manager, "exit_reason", "moved").await;
    let me = Uuid::new_v4();
    w.db.bootstrap_member(w.tenant, ActorId(me), w.sites[0], "tutor", &[])
        .await;
    let answers = json!({ "actor_id": me, "exit_reason_id": moved });
    let (st, j) = w.join(&w.manager, "Gone", answers).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let id = j["id"].as_str().unwrap().to_string();
    let mine = w.s.auth.issue(w.tenant, ActorId(me), 3600).unwrap();
    for (who, tok, name) in [
        ("their coordinator", &w.coordinator, json!("Item moved")),
        ("a remote coordinator", &w.remote, J::Null),
        ("the person", &mine, J::Null),
    ] {
        let row = w.row(tok, "Gone").await;
        let one = w.get(tok, &id).await;
        for r in [&row, &one] {
            assert_eq!(
                r.get("exit_reason_label"),
                Some(&name),
                "THE NAME OF THE REASON read by {who}"
            );
        }
    }
    let (st, j) = w
        .patch("ref_item", &moved, json!({ "label": "Moved away" }))
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let row = w.row(&w.coordinator, "Gone").await;
    assert_eq!(row["exit_reason_label"], "Moved away", "a new name follows");
}

/// Each person is given the reasons for their kind and their modes: an item that names none is for everyone, and a
/// person seen in both modes takes the reasons of either. A person who changes kind or mode keeps no wrong reason.
#[tokio::test]
async fn an_exit_reason_fits_the_kind_and_the_modes_of_the_person() {
    let Some(w) = world().await else { return };
    let mut ids = std::collections::BTreeMap::new();
    for (code, kinds, modes) in [
        ("any", J::Null, J::Null),
        ("empty", json!([]), json!([])),
        ("tutor", json!(["tutor"]), J::Null),
        ("learner", json!(["learner", "guardian"]), J::Null),
        (
            "tutor_here",
            json!(["tutor", "staff"]),
            json!(["in_person"]),
        ),
        ("remote", J::Null, json!(["remote"])),
    ] {
        let body = json!({ "kind": "exit_reason", "code": code, "label": code, "person_kinds": kinds, "modes": modes });
        ids.insert(code, w.add(&w.manager, "ref_item", body).await);
    }
    // The modes of a tutor, and the reasons they may leave for.
    for (n, (modes, fit)) in [
        (
            json!(["in_person"]),
            vec!["any", "empty", "tutor", "tutor_here"],
        ),
        (json!(["remote"]), vec!["any", "empty", "remote", "tutor"]),
        (
            json!(["in_person", "remote"]),
            vec!["any", "empty", "remote", "tutor", "tutor_here"],
        ),
        (
            J::Null,
            vec!["any", "empty", "remote", "tutor", "tutor_here"],
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let mut taken = vec![];
        for (code, id) in &ids {
            let answers = json!({ "modes": modes, "exit_reason_id": id });
            let (st, j) = w.join(&w.manager, &format!("P{n} {code}"), answers).await;
            match st {
                StatusCode::CREATED => taken.push(*code),
                _ => assert_eq!(j["code"], "field.ref_not_found", "{j}"),
            }
        }
        assert_eq!(taken, fit, "REASONS FOR A TUTOR in {modes}");
    }
    let answers = json!({ "modes": ["in_person"], "exit_reason_id": ids["tutor_here"] });
    let (_, j) = w.join(&w.manager, "Moves", answers).await;
    let id = j["id"].as_str().unwrap();
    let (st, j) = w
        .patch("individual", id, json!({ "modes": ["remote"] }))
        .await;
    assert_eq!(
        (st, &j["code"], &j["params"]["on"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("field.choice_outdated"),
            &json!("modes")
        ),
        "{j}"
    );
    let both = json!({ "modes": ["remote"], "exit_reason_id": ids["remote"] });
    let (st, j) = w.patch("individual", id, both).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let more = json!({ "modes": ["in_person", "remote"] });
    let (st, j) = w.patch("individual", id, more).await;
    assert_eq!(st, StatusCode::OK, "one of its modes still fits: {j}");
    // The agency changes who a reason is for: nobody's modes changed, so another order of them asks nothing again.
    let only = json!({ "person_kinds": ["staff"] });
    let (st, j) = w.patch("ref_item", &ids["remote"], only).await;
    assert_eq!(
        (st, &j["person_kinds"]),
        (StatusCode::OK, &json!(["staff"]))
    );
    let turned = json!({ "modes": ["remote", "in_person"] });
    let (st, j) = w.patch("individual", id, turned).await;
    assert_eq!(st, StatusCode::OK, "THE SAME MODES in another order: {j}");
}

/// The engagement ends on the date agreed when there is one, else after its months; taking the date away gives the
/// months back.
#[tokio::test]
async fn an_agreed_end_wins_over_the_months() {
    let Some(w) = world().await else { return };
    let months = json!({ "engagement_starts_on": "2026-09-15", "engagement_months": 6 });
    let (st, j) = w.join(&w.manager, "Term", months).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let id = j["id"].as_str().unwrap().to_string();
    for (agreed, ends) in [(json!("2027-01-20"), "2027-01-20"), (J::Null, "2027-03-15")] {
        let body = json!({ "engagement_custom_end_on": agreed });
        let (st, j) = w.patch("individual", &id, body).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let read = w.get(&w.manager, &id).await;
        assert_eq!(read["engagement_ends_on"], ends, "agreed {agreed}");
    }
}

/// People who already had a reason get its name when the column comes, in the shared tables and in an own schema; a
/// second run changes nothing. The test's database owner passes row-level security by, so the tenant the script sets
/// for each agency is not proven here.
#[tokio::test]
async fn the_reasons_already_kept_get_their_name() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let (_, script) = kernel::migrate::MIGRATIONS
        .iter()
        .find(|(n, _)| n.ends_with("_exit_reason_labels.sql"))
        .expect("the migration");
    let [t, other, own] = [0; 3].map(|_| TenantId(Uuid::new_v4()));
    for t in [t, other, own] {
        db.add_tenant(t, true).await;
    }
    // One id in every agency's list: each person takes the name their own agency gave it.
    let reason = Uuid::new_v4();
    let rows = |schema: &str, t: TenantId, label: &str| {
        let person = |last: &str, id: &str| {
            format!(
                "INSERT INTO {schema}.individuals (tenant_id, id, site_id, first_name, last_name, kind, exit_reason_id) \
                 VALUES ('{}', '{}', '{}', 'Nina', '{last}', 'tutor', {id});",
                t.0,
                Uuid::new_v4(),
                Uuid::new_v4()
            )
        };
        format!(
            "INSERT INTO {schema}.ref_items (tenant_id, id, kind, code, label, status) \
             VALUES ('{}', '{reason}', 'exit_reason', 'moved', '{label}', 'active'); {}{}",
            t.0,
            person("Left", &format!("'{reason}'")),
            person("Here", "NULL")
        )
    };
    db.exec(&format!(
        "SELECT kernel_create_tenant_schema('t_reasons');
         UPDATE tenants SET placement = 'own_schema', schema_name = 't_reasons' WHERE id = '{}';
         ALTER TABLE t_reasons.individuals DROP COLUMN exit_reason_label; {}{}{}",
        own.0,
        rows("public", t, "Shared"),
        rows("public", other, "Other"),
        rows("t_reasons", own, "Own"),
    ))
    .await;
    db.exec(script).await;
    db.exec(script).await;
    for (schema, t, label) in [
        ("public", t, "Shared"),
        ("public", other, "Other"),
        ("t_reasons", own, "Own"),
    ] {
        let t = t.0;
        db.exec(&format!(
            "DO $$ BEGIN IF (SELECT string_agg(last_name || '=' || coalesce(exit_reason_label, 'none'), ' ' ORDER BY last_name) \
             FROM {schema}.individuals WHERE tenant_id = '{t}') IS DISTINCT FROM 'Here=none Left={label}' THEN RAISE EXCEPTION 'no name in {schema}'; END IF; END $$"
        ))
        .await;
    }
}

/// An agency that asks a contact of every kind of person takes nothing from who edits without the staff's view: people
/// change their own phone, and a parent corrects the birth date of a child followed remotely.
#[tokio::test]
async fn a_contact_asked_leaves_people_their_own_edits() {
    let Some(w) = world().await else { return };
    let mut made = vec![];
    for (kind, role) in [
        ("learner", "learner"),
        ("guardian", "parent"),
        ("tutor", "tutor"),
    ] {
        let me = Uuid::new_v4();
        w.db.bootstrap_member(w.tenant, ActorId(me), w.sites[0], role, &[])
            .await;
        let answers =
            json!({ "kind": kind, "modes": ["remote"], "birth_date": "2015-05-01", "phone": null });
        let (st, j) = w.join(&w.manager, kind, answers).await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        let id = j["id"].as_str().unwrap().to_string();
        w.db.exec(&format!(
            "UPDATE individuals SET actor_id = '{me}' WHERE id = '{id}'"
        ))
        .await;
        made.push((me, id, w.s.auth.issue(w.tenant, ActorId(me), 3600).unwrap()));
    }
    let [child, parent, tutor] = &made[..] else {
        unreachable!()
    };
    w.db.exec(&format!(
        "UPDATE memberships SET children = '[\"{}\"]' WHERE tenant_id = '{}' AND actor_id = '{}'",
        child.0, w.tenant.0, parent.0
    ))
    .await;
    let admin = ActorId(Uuid::new_v4());
    w.db.bootstrap_admin(w.tenant, admin, w.net, &[w.net]).await;
    (w.s.kernel)
        .set_tenant_setting(
            &RequestCtx::user(w.tenant, admin),
            "person.contact_required_kinds",
            json!(["learner", "tutor", "guardian", "staff"]),
        )
        .await
        .unwrap();
    for (who, me) in [("a tutor", tutor), ("a parent", parent)] {
        let body = json!({ "phone": "+33600000003" });
        let (st, j) = w.patch_as(&me.2, "individual", &me.1, body).await;
        assert_eq!(st, StatusCode::OK, "OWN PHONE OF {who}: {j}");
    }
    let body = json!({ "birth_date": "2015-05-02" });
    let (st, j) = w.patch_as(&parent.2, "individual", &child.1, body).await;
    assert_eq!(st, StatusCode::OK, "A PARENT CORRECTS A BIRTH DATE: {j}");
}
