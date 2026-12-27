//! What a person's situation asks of them (k-onboarding-situation-rules, `form_rules` of
//! packs/tutoring/blueprints/individual.yaml), over HTTP on a real database: each group is a setting of the agency
//! that lists its own situation codes; an agency that sets none sees no rule at all.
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

/// The agency's own situations, employers, sectors, places and courses of study, by code.
const ITEMS: [(&str, &str); 9] = [
    ("situation", "employed"),
    ("situation", "public"),
    ("situation", "student"),
    ("situation", "retired"),
    ("employer", "bakery"),
    ("sector", "food"),
    ("establishment", "college"),
    ("curriculum", "history"),
    ("situation", "pupil"),
];

struct W {
    s: Shared,
    _db: TestDb,
    site: Uuid,
    manager: String,
    admin: RequestCtx,
    items: std::collections::BTreeMap<&'static str, String>,
}

async fn world() -> Option<W> {
    let man = manifest::tutoring();
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    let (site, m, a) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    db.add_org(tenant, &[(site, None)]).await;
    db.bootstrap_member(tenant, ActorId(m), site, "manager", &[site])
        .await;
    db.bootstrap_member(tenant, ActorId(a), site, "coordinator", &[site])
        .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let kernel = Arc::new(server::edge::widest_rates(man).into_iter().fold(
        db.kernel(clock.clone()).with_manifest(man),
        |k, (key, v)| k.with_platform_setting(key, v).unwrap(),
    ));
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
    let manager = s.auth.issue(tenant, ActorId(m), 3600).unwrap();
    let mut w = W {
        s,
        _db: db,
        site,
        manager,
        admin: RequestCtx::user(tenant, ActorId(a)),
        items: Default::default(),
    };
    for (kind, code) in ITEMS {
        let body = json!({ "kind": kind, "code": code, "label": format!("Item {code}") });
        let (st, j) = w.call("POST", "/v1/records/ref_item", Some(body)).await;
        assert_eq!(st, StatusCode::CREATED, "{code}: {j}");
        w.items.insert(code, j["id"].as_str().unwrap().into());
    }
    Some(w)
}

/// `(status, field)` of an answer: the field a refusal names, null for a write that passes.
fn asked(a: &(StatusCode, J)) -> (u16, J) {
    let ok = a.0.is_success();
    if !ok {
        assert_eq!(a.1["code"], "form.field_required", "{}", a.1);
    }
    (a.0.as_u16(), a.1["params"]["field"].clone())
}

impl W {
    async fn call(&self, method: &str, path: &str, body: Option<J>) -> (StatusCode, J) {
        self.call_as(&self.manager, method, path, body).await
    }
    async fn call_as(
        &self,
        token: &str,
        method: &str,
        path: &str,
        body: Option<J>,
    ) -> (StatusCode, J) {
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
            .unwrap();
        let res = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }
    async fn set(&self, key: &str, value: J) {
        let set = self.s.kernel.set_tenant_setting(&self.admin, key, value);
        set.await.unwrap_or_else(|e| panic!("{key}: {e:?}"));
    }
    /// The codes the agency of these tests lists.
    async fn groups(&self) {
        for (key, codes) in [
            ("person.situations_employed", json!(["employed"])),
            ("person.situations_other_work", json!(["public"])),
            ("person.situations_studying", json!(["student", "pupil"])),
        ] {
            self.set(key, codes).await;
        }
    }
    /// `answers` with each code written as the id of its item.
    fn with_ids(&self, mut answers: J) -> J {
        for (_, v) in answers.as_object_mut().unwrap() {
            if let Some(id) = v.as_str().and_then(|c| self.items.get(c)) {
                *v = json!(id);
            }
        }
        answers
    }
    async fn join(&self, kind: &str, modes: &[&str], answers: J) -> (StatusCode, J) {
        let mut body =
            json!({ "site_id": self.site, "first_name": "Tia", "last_name": "Test", "kind": kind });
        if !modes.is_empty() {
            body["modes"] = json!(modes);
        }
        let more = self.with_ids(answers);
        let into = body.as_object_mut().unwrap();
        into.extend(more.as_object().unwrap().clone());
        self.call("POST", "/v1/records/individual", Some(body))
            .await
    }
    /// Which of the answers the stored person holds, by code.
    async fn held(&self, joined: &(StatusCode, J)) -> Vec<String> {
        assert!(joined.0.is_success(), "{}", joined.1);
        let path = format!(
            "/v1/records/individual/{}",
            joined.1["id"].as_str().unwrap()
        );
        let (_, j) = self.call("GET", &path, None).await;
        let named = |v: &J| match self.items.iter().find(|(_, id)| *v == json!(id)) {
            Some((code, _)) => code.to_string(),
            None => v.as_str().unwrap().to_string(),
        };
        ANSWERS
            .iter()
            .filter(|f| !j[**f].is_null())
            .map(|f| named(&j[*f]))
            .collect()
    }
    async fn patch(&self, joined: &(StatusCode, J), answers: J) -> (StatusCode, J) {
        let path = format!(
            "/v1/records/individual/{}",
            joined.1["id"].as_str().unwrap()
        );
        let (_, now) = self.call("GET", &path, None).await;
        let mut body = self.with_ids(answers);
        body["version"] = now["version"].clone();
        self.call("PATCH", &path, Some(body)).await
    }
}

const ANSWERS: [&str; 7] = [
    "employer_id",
    "employer_other",
    "sector_id",
    "establishment_id",
    "establishment_other",
    "establishment_department",
    "curriculum_id",
];

/// Every answer at once, for a person in `situation`.
fn all(situation: &str) -> J {
    json!({ "situation_id": situation, "employer_id": "bakery", "sector_id": "food",
        "establishment_id": "college", "establishment_department": "Science", "curriculum_id": "history" })
}

const WORK: [&str; 3] = ["bakery", "food", "Science"];
const STUDIES: [&str; 3] = ["college", "Science", "history"];

/// Nothing set: nothing is asked, and nothing an agency already holds is hidden or cleared.
#[tokio::test]
async fn an_agency_that_lists_nothing_sees_no_rule() {
    let Some(w) = world().await else { return };
    let everything = ["bakery", "food", "college", "Science", "history"];
    for (kind, modes) in [
        ("tutor", &["remote"][..]),
        ("tutor", &["in_person"]),
        ("tutor", &[]),
        ("learner", &[]),
        ("guardian", &[]),
    ] {
        let bare = w
            .join(kind, modes, json!({ "situation_id": "employed" }))
            .await;
        assert_eq!(
            asked(&bare),
            (201, J::Null),
            "NO SETTING asks: {kind} {modes:?}"
        );
        let none = w.join(kind, modes, json!({})).await;
        assert_eq!(asked(&none), (201, J::Null), "{kind} {modes:?}");
        // An employer is a tutor's alone, by a record rule.
        let tutor = kind == "tutor";
        let mut answers = all("retired");
        if !tutor {
            answers["employer_id"] = J::Null;
        }
        let full = w.join(kind, modes, answers).await;
        assert_eq!(
            w.held(&full).await,
            &everything[usize::from(!tutor)..],
            "NO SETTING hides: {kind} {modes:?}"
        );
    }
}

/// A tutor at work says for whom: every tutor who is employed, a remote one in other work too. The sector and the
/// department are a remote tutor's. Someone who teaches both ways answers for either.
#[tokio::test]
async fn a_tutor_at_work_gives_their_employer() {
    let Some(w) = world().await else { return };
    w.groups().await;
    let none: &[&str] = &[];
    for (modes, situation, must, kept) in [
        (&["remote"][..], "employed", true, &WORK[..]),
        (&["remote"], "public", true, &WORK),
        (&["remote"], "retired", false, none),
        (&["in_person"], "employed", true, &["bakery"]),
        (&["in_person"], "public", false, none),
        (&["in_person"], "retired", false, none),
        (&["in_person", "remote"], "employed", true, &WORK),
        (&["in_person", "remote"], "public", true, &WORK),
    ] {
        let at = format!("{modes:?} {situation}");
        let bare = w
            .join("tutor", modes, json!({ "situation_id": situation }))
            .await;
        let want = if must {
            (422, json!("employer_id"))
        } else {
            (201, J::Null)
        };
        assert_eq!(asked(&bare), want, "EMPLOYER ASKED {at}");
        let mut given = all(situation);
        given["establishment_id"] = J::Null;
        given["curriculum_id"] = J::Null;
        let full = w.join("tutor", modes, given).await;
        assert_eq!(w.held(&full).await, kept, "EMPLOYER KEPT {at}");
        if must {
            let other = json!({ "situation_id": situation, "employer_other": "A shop" });
            let other = w.join("tutor", modes, other).await;
            assert_eq!(asked(&other), (201, J::Null), "EMPLOYER OTHER {at}");
        }
    }
    // No situation yet: nothing is asked, and there is nothing to answer.
    let none_yet = w
        .join("tutor", &["remote"], json!({ "employer_id": "bakery" }))
        .await;
    assert!(w.held(&none_yet).await.is_empty(), "NO SITUATION");
    // The work of a pupil or a guardian is no part of these groups.
    let pupil = w
        .join(
            "learner",
            &["remote"],
            json!({ "situation_id": "employed" }),
        )
        .await;
    assert_eq!(asked(&pupil), (201, J::Null), "TUTORS ONLY");
}

/// Whoever studies says where, whatever their kind, and may say what; for everyone else both are hidden.
#[tokio::test]
async fn whoever_studies_gives_their_establishment() {
    let Some(w) = world().await else { return };
    w.groups().await;
    for (kind, situation) in [("tutor", "student"), ("learner", "pupil")] {
        let situated = |more: J| {
            let mut a = json!({ "situation_id": situation });
            let into = a.as_object_mut().unwrap();
            into.extend(more.as_object().unwrap().clone());
            a
        };
        let bare = w.join(kind, &["in_person"], situated(json!({}))).await;
        assert_eq!(
            asked(&bare),
            (422, json!("establishment_id")),
            "STUDIES ASKED {kind}"
        );
        let other = situated(json!({ "establishment_other": "A school" }));
        let other = w.join(kind, &["in_person"], other).await;
        assert_eq!(asked(&other), (201, J::Null), "STUDIES OTHER {kind}");
        assert_eq!(w.held(&other).await, ["A school"], "{kind}");
        let mut given = all(situation);
        given["employer_id"] = J::Null;
        given["sector_id"] = J::Null;
        let full = w.join(kind, &["in_person"], given).await;
        assert_eq!(w.held(&full).await, STUDIES, "STUDIES KEPT {kind}");
    }
    let done = json!({ "situation_id": "retired", "establishment_id": "college", "curriculum_id": "history" });
    let done = w.join("learner", &[], done).await;
    assert!(w.held(&done).await.is_empty(), "STUDIES HIDDEN");
    let typed = json!({ "situation_id": "retired", "establishment_other": "A school" });
    let typed = w.join("learner", &[], typed).await;
    assert!(w.held(&typed).await.is_empty(), "TYPED SCHOOL HIDDEN");
}

/// An agency may fill one list and leave the others: a list left empty hides nothing of its own questions.
#[tokio::test]
async fn one_list_alone_hides_only_its_own_questions() {
    let Some(w) = world().await else { return };
    let work = |situation: &str| {
        json!({ "situation_id": situation, "employer_id": "bakery", "sector_id": "food",
            "establishment_department": "Science" })
    };
    let studies = json!({ "situation_id": "student", "establishment_id": "college",
        "establishment_department": "Science", "curriculum_id": "history" });
    w.set("person.situations_employed", json!(["employed"]))
        .await;
    for (kind, modes) in [
        ("tutor", &["in_person"][..]),
        ("tutor", &["remote"]),
        ("learner", &[]),
    ] {
        let student = w.join(kind, modes, studies.clone()).await;
        let at = format!("{kind} {modes:?}");
        assert_eq!(w.held(&student).await, STUDIES, "STUDIES UNLISTED {at}");
    }
    let remote = w.join("tutor", &["remote"], work("retired")).await;
    assert_eq!(w.held(&remote).await, ["Science"], "EMPLOYED LIST ALONE");
    w.set("person.situations_employed", json!([])).await;
    w.set("person.situations_other_work", json!(["public"]))
        .await;
    let remote = w.join("tutor", &["remote"], work("retired")).await;
    assert_eq!(w.held(&remote).await, ["Science"], "OTHER WORK LIST ALONE");
    let here = w.join("tutor", &["in_person"], work("retired")).await;
    assert_eq!(w.held(&here).await, WORK, "OTHER WORK LIST IN PERSON");
}

/// The answers follow the situation: what the new one does not ask is cleared by the write that changes it, and what
/// it asks must come with it. A write that changes something else is not held to it.
#[tokio::test]
async fn a_new_situation_clears_and_asks() {
    let Some(w) = world().await else { return };
    // Registered before the agency set its lists.
    let old = w
        .join("tutor", &["remote"], json!({ "situation_id": "employed" }))
        .await;
    let who = w.join("tutor", &["remote"], all("employed")).await;
    w.groups().await;
    let note = w.patch(&old, json!({ "first_name": "Tea" })).await;
    assert_eq!(asked(&note), (200, J::Null), "another field is edited");
    assert_eq!(
        w.held(&who).await.len(),
        5,
        "a setting alone clears nothing"
    );
    let bare = w.patch(&old, json!({ "situation_id": "student" })).await;
    assert_eq!(
        asked(&bare),
        (422, json!("establishment_id")),
        "NEW SITUATION asks"
    );
    let studies = w.patch(&who, json!({ "situation_id": "student" })).await;
    assert_eq!(asked(&studies), (200, J::Null));
    assert_eq!(w.held(&who).await, STUDIES, "NEW SITUATION clears the work");
    let rest = w.patch(&who, json!({ "situation_id": "retired" })).await;
    assert_eq!(asked(&rest), (200, J::Null));
    assert!(
        w.held(&who).await.is_empty(),
        "NEW SITUATION clears the studies"
    );
}

/// The agency lists the kinds of person who must give their situation.
#[tokio::test]
async fn a_listed_kind_gives_its_situation() {
    let Some(w) = world().await else { return };
    w.set("person.situation_required_kinds", json!(["guardian"]))
        .await;
    let bare = w.join("guardian", &[], json!({})).await;
    assert_eq!(
        asked(&bare),
        (422, json!("situation_id")),
        "SITUATION ASKED"
    );
    let given = w
        .join("guardian", &[], json!({ "situation_id": "retired" }))
        .await;
    assert_eq!(asked(&given), (201, J::Null));
    let other = w.join("tutor", &["remote"], json!({})).await;
    assert_eq!(
        asked(&other),
        (201, J::Null),
        "SITUATION of a listed kind only"
    );
}

/// A level or an establishment may say which situations it is offered to; one that says none is anyone's, and a person
/// who gave no situation yet may name any. The server refuses the rest, whatever the client offers.
#[tokio::test]
async fn a_level_and_an_establishment_follow_the_situation() {
    let Some(mut w) = world().await else { return };
    for (kind, code, of) in [
        ("level", "primary", Some("pupil")),
        ("level", "any_level", None),
        ("situation", "bakery_situation", None),
        ("establishment", "school", Some("pupil")),
        ("establishment", "university", Some("student")),
    ] {
        let mut body = json!({ "kind": kind, "code": code, "label": code });
        if let Some(of) = of {
            body["situation_ids"] = json!([w.items[of]]);
        }
        let (st, j) = w.call("POST", "/v1/records/ref_item", Some(body)).await;
        assert_eq!(st, StatusCode::CREATED, "{code}: {j}");
        w.items.insert(code, j["id"].as_str().unwrap().into());
    }
    // One that named a situation and no longer does is anyone's again: the picker's own filter and the server agree.
    let path = path_of(&w, "any_level");
    for ids in [json!([w.items["pupil"]]), json!([])] {
        let (_, now) = w.call("GET", &path, None).await;
        let body = json!({ "situation_ids": ids, "version": now["version"] });
        let (st, j) = w.call("PATCH", &path, Some(body)).await;
        assert_eq!(st, StatusCode::OK, "CHOICE changed later: {j}");
    }
    let filter = json!({ "and": [{ "field": "kind", "op": "eq", "value": "level" }, { "or": [
        { "field": "situation_ids", "op": "contains_any", "values": [w.items["student"]] },
        { "field": "situation_ids", "op": "is_empty" }] }] });
    for (f, want) in [
        (filter, true),
        (
            json!({ "field": "situation_ids", "op": "is_not_empty" }),
            false,
        ),
    ] {
        let q = format!("/v1/records/ref_item?limit=50&filter={}", enc(&f));
        let (st, j) = w.call("GET", &q, None).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let offered = |c: &str| {
            let items = j["items"].as_array().unwrap();
            items.iter().any(|x| x["id"] == json!(w.items[c]))
        };
        assert_eq!(
            offered("any_level"),
            want,
            "CHOICE OFFERED {f}: emptied list"
        );
        assert_eq!(offered("primary"), !want, "CHOICE OFFERED {f}: a pupil's");
    }
    let refused = |a: &(StatusCode, J)| (a.0.as_u16(), a.1["code"].clone(), a.1["params"].clone());
    let unknown = |f: &str| (404, json!("field.ref_not_found"), json!({ "field": f }));
    for (situation, level, place, wrong) in [
        (Some("pupil"), "primary", "school", None),
        (Some("pupil"), "any_level", "college", None),
        (Some("student"), "any_level", "university", None),
        (None, "primary", "university", None),
        (Some("student"), "primary", "university", Some("level_id")),
        (
            Some("pupil"),
            "primary",
            "university",
            Some("establishment_id"),
        ),
    ] {
        let mut answers = json!({ "level_id": level, "establishment_id": place });
        if let Some(x) = situation {
            answers["situation_id"] = json!(x);
        }
        let a = w.join("learner", &[], answers).await;
        match wrong {
            None => assert_eq!(
                a.0,
                201,
                "CHOICE refused: {} of {}: {}",
                situation.unwrap_or("nobody"),
                level,
                a.1
            ),
            Some(f) => {
                assert_eq!(refused(&a), unknown(f), "CHOICE {f}: accepted");
            }
        }
    }
    // Another situation outdates what it no longer leaves: the person names it anew, the server drops nothing.
    let answers =
        json!({ "situation_id": "pupil", "level_id": "primary", "establishment_id": "school" });
    let (st, j) = w.join("learner", &[], answers).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let path = format!("/v1/records/individual/{}", j["id"].as_str().unwrap());
    let mut body =
        w.with_ids(json!({ "situation_id": "student", "establishment_id": "university" }));
    body["version"] = j["version"].clone();
    let a = w.call("PATCH", &path, Some(body.clone())).await;
    assert_eq!(
        (a.0.as_u16(), &a.1["code"], &a.1["params"]["field"]),
        (422, &json!("field.choice_outdated"), &json!("level_id")),
        "CHOICE outdated"
    );
    body["level_id"] = J::Null;
    let (st, j) = w.call("PATCH", &path, Some(body)).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // Only a situation can be named there.
    let body =
        json!({ "kind": "level", "code": "x", "label": "X", "situation_ids": [w.items["bakery"]] });
    let (st, j) = w.call("POST", "/v1/records/ref_item", Some(body)).await;
    assert_eq!(
        (st.as_u16(), &j["code"]),
        (404, &json!("field.ref_not_found")),
        "CHOICE of another kind: {j}"
    );
    // A person stored before the item named its situations keeps the choice until they change situation.
    let answers = json!({ "situation_id": "student", "level_id": "any_level" });
    let (st, j) = w.join("learner", &[], answers).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let who = format!("/v1/records/individual/{}", j["id"].as_str().unwrap());
    let (_, now) = w.call("GET", &path_of(&w, "any_level"), None).await;
    let body = json!({ "situation_ids": [w.items["pupil"]], "version": now["version"] });
    let (st, now) = w.call("PATCH", &path_of(&w, "any_level"), Some(body)).await;
    assert_eq!(st, StatusCode::OK, "{now}");
    let body =
        json!({ "first_name": "Lou", "level_id": w.items["any_level"], "version": j["version"] });
    let (st, j) = w.call("PATCH", &who, Some(body)).await;
    assert_eq!(st, StatusCode::OK, "CHOICE of before refused: {j}");
    let a = w
        .join(
            "learner",
            &[],
            json!({ "situation_id": "student", "level_id": "any_level" }),
        )
        .await;
    assert_eq!(refused(&a), unknown("level_id"), "CHOICE narrowed later");
    // An archived situation is named by no item anew.
    let path = path_of(&w, "bakery_situation");
    let archive = format!("{path}/archive");
    let (st, j) = w.call("POST", &archive, Some(json!({}))).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let body = json!({ "kind": "level", "code": "y", "label": "Y", "situation_ids": [w.items["bakery_situation"]] });
    let (st, j) = w.call("POST", "/v1/records/ref_item", Some(body)).await;
    assert_eq!(
        (st, &j["params"]),
        (StatusCode::NOT_FOUND, &json!({ "field": "situation_ids" })),
        "CHOICE of an archived situation: {j}"
    );
}

/// Who may change their own situation may empty the choice it outdates, though the choice is staff's to make: kept,
/// their change could never be saved. Nothing else of it is theirs: another choice, one that still fits, or an empty
/// one without that change.
#[tokio::test]
async fn a_person_empties_the_choice_their_new_situation_outdates() {
    let Some(mut w) = world().await else { return };
    for (kind, code, of) in [
        ("level", "primary", Some("pupil")),
        ("level", "any_level", None),
        ("establishment", "school", Some("pupil")),
    ] {
        let mut body = json!({ "kind": kind, "code": code, "label": code });
        if let Some(of) = of {
            body["situation_ids"] = json!([w.items[of]]);
        }
        let (st, j) = w.call("POST", "/v1/records/ref_item", Some(body)).await;
        assert_eq!(st, StatusCode::CREATED, "{code}: {j}");
        w.items.insert(code, j["id"].as_str().unwrap().into());
    }
    w.set("person.own_answers", json!(["situation_id"])).await;
    let tenant = w.admin.tenant;
    let me = ActorId(Uuid::new_v4());
    w._db
        .bootstrap_member(tenant, me, w.site, "learner", &[])
        .await;
    let token = w.s.auth.issue(tenant, me, 3600).unwrap();
    let who = w.join("learner", &[], json!({})).await;
    assert_eq!(who.0, StatusCode::CREATED, "{}", who.1);
    let path = format!("/v1/records/individual/{}", who.1["id"].as_str().unwrap());
    let link = json!({ "actor_id": me.0, "version": who.1["version"] });
    let coordinator = w.s.auth.issue(tenant, w.admin.actor, 3600).unwrap();
    let (st, j) = w.call_as(&coordinator, "PATCH", &path, Some(link)).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let start = async |level: &str, school: J| {
        let body =
            json!({ "situation_id": "pupil", "level_id": level, "establishment_id": school });
        let (st, j) = w.patch(&who, body).await;
        assert_eq!(st, StatusCode::OK, "{j}");
    };
    let mine = async |answers: J| {
        let (_, now) = w.call("GET", &path, None).await;
        let mut body = w.with_ids(answers);
        body["version"] = now["version"].clone();
        let (st, j) = w.call_as(&token, "PATCH", &path, Some(body)).await;
        (st.as_u16(), j["code"].as_str().map(str::to_string))
    };
    let is = |code: &str| Some(code.to_string());
    let staffs = (403, is("access.forbidden"));
    for (field, level, school) in [
        ("level_id", "primary", J::Null),
        ("establishment_id", "any_level", json!("school")),
    ] {
        start(level, school).await;
        let to = |more: J| {
            let mut body = json!({ "situation_id": "student" });
            body[field] = more;
            body
        };
        // Alone, or beside a change that outdates nothing, the choice stays with staff.
        assert_eq!(
            mine(json!({ field: null })).await,
            staffs,
            "OUTGROWN {field}: emptied alone"
        );
        let same = json!({ "situation_id": "pupil", field: null });
        assert_eq!(
            mine(same).await,
            staffs,
            "OUTGROWN {field}: emptied for the same situation"
        );
        assert_eq!(
            mine(json!({ "situation_id": "student" })).await,
            (422, is("field.choice_outdated")),
            "OUTGROWN {field}: kept"
        );
        let other = if field == "level_id" {
            "any_level"
        } else {
            "college"
        };
        assert_eq!(
            mine(to(json!(other))).await,
            staffs,
            "OUTGROWN {field}: another one chosen"
        );
        let mut more = to(J::Null);
        more["hours_target"] = json!(3);
        assert_eq!(
            mine(more).await,
            staffs,
            "OUTGROWN {field}: with a field of staff"
        );
        assert_eq!(
            mine(to(J::Null)).await,
            (200, None),
            "OUTGROWN {field}: no way to save"
        );
        let (_, now) = w.call("GET", &path, None).await;
        assert_eq!(now[field], J::Null, "{now}");
    }
    // One offered to anyone still fits: it is not theirs to drop.
    start("any_level", J::Null).await;
    let drop = json!({ "situation_id": "student", "level_id": null });
    assert_eq!(
        mine(drop).await,
        staffs,
        "OUTGROWN: a choice that fits was dropped"
    );
    assert_eq!(
        mine(json!({ "situation_id": "student" })).await,
        (200, None)
    );
}

fn path_of(w: &W, code: &str) -> String {
    format!("/v1/records/ref_item/{}", w.items[code])
}

/// A filter as the query string carries it.
fn enc(f: &J) -> String {
    let hex = |b: u8| format!("%{b:02X}");
    f.to_string().bytes().map(hex).collect()
}
