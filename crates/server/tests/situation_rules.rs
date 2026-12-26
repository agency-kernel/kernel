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
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {}", self.manager))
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
