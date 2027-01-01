//! Reference data (back office lane KD2: `packs/tutoring/blueprints/ref_item.yaml` D5, `programme.yaml` D6) over
//! HTTP on a real database. Every member of the agency reads the lists and programmes; only managers create, change
//! and run their commands. Probes per role (coordinator, tutor, parent, pupil), another agency (an unknown id, its
//! own list empty of ours), and the rules: one code per kind, an age range, a parent of the same kind, programme
//! dates, the lifecycles. Every refusal follows the positive case on the same data.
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

/// `coord`, `tutor`, `parent` and `child` are at the site, the manager and `admin` (the coordinator who keeps the settings) on the
/// network; `other` manages another agency.
const PEOPLE: [&str; 7] = [
    "manager", "admin", "coord", "tutor", "parent", "child", "other",
];
/// Every member who may read but not write.
const READERS: [&str; 4] = ["coord", "tutor", "parent", "child"];

struct W {
    s: Shared,
    _db: TestDb,
    tok: BTreeMap<&'static str, String>,
    site: Uuid,
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org_named(
        tenant,
        &[(net, None, "Network"), (site, Some(net), "North site")],
    )
    .await;
    let id: BTreeMap<&'static str, Uuid> = PEOPLE.iter().map(|k| (*k, Uuid::new_v4())).collect();
    for (who, unit, role, scope) in [
        ("manager", net, "manager", vec![]),
        ("admin", net, "manager", vec![net]),
        ("admin", net, "coordinator", vec![net]),
        ("coord", site, "coordinator", vec![site]),
        ("tutor", site, "tutor", vec![]),
        ("parent", site, "parent", vec![]),
        ("child", site, "learner", vec![]),
    ] {
        db.bootstrap_member(tenant, ActorId(id[who]), unit, role, &scope)
            .await;
    }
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
        kernel: Arc::new(db.kernel(clock.clone())),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        test_clock,
        edge: Default::default(),
    });
    let mut tok = BTreeMap::new();
    for who in PEOPLE {
        let t = if who == "other" { other_tenant } else { tenant };
        tok.insert(who, s.auth.issue(t, ActorId(id[who]), 3600).unwrap());
    }
    Some(W {
        s,
        _db: db,
        tok,
        site,
    })
}

/// A typed filter as the `filter` query parameter (percent-encoded JSON).
fn fq(j: &J) -> String {
    let mut out = String::from("filter=");
    for b in j.to_string().bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn codes(j: &J) -> Vec<String> {
    j["items"]
        .as_array()
        .unwrap_or_else(|| panic!("no items: {j}"))
        .iter()
        .map(|r| r["code"].as_str().unwrap_or("-").to_string())
        .collect()
}

impl W {
    async fn call(&self, method: &str, path: &str, who: &str, body: Option<J>) -> (StatusCode, J) {
        let b = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {}", self.tok[who]));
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

    /// Creates a record as `who`, expecting 201, and returns its id.
    async fn create(&self, who: &str, entity: &str, body: J) -> String {
        let (st, j) = self
            .call(
                "POST",
                &format!("/v1/records/{entity}"),
                who,
                Some(body.clone()),
            )
            .await;
        assert_eq!(
            st,
            StatusCode::CREATED,
            "{who} creates {entity} {body}: {j}"
        );
        j["id"].as_str().expect("id").to_string()
    }

    /// A PATCH with the version the manager reads first.
    async fn patch(&self, who: &str, entity: &str, id: &str, mut body: J) -> (StatusCode, J) {
        let path = format!("/v1/records/{entity}/{id}");
        let (_, cur) = self.call("GET", &path, "manager", None).await;
        body["version"] = cur["version"].clone();
        self.call("PATCH", &path, who, Some(body)).await
    }

    fn code(j: &J) -> Option<&str> {
        j["code"].as_str()
    }
}

/// D5: every member reads the agency's lists, only managers write them; codes are unique per kind; the age range,
/// the parent's kind and the fixed kind hold for every writer; archive and reactivate are the manager's.
#[tokio::test]
async fn managers_keep_the_reference_lists() {
    let Some(w) = world().await else { return };
    let maths = w
        .create(
            "manager",
            "ref_item",
            json!({ "kind": "subject", "code": "MATH", "label": "Maths", "modes": ["in_person", "remote"], "main": true }),
        )
        .await;
    let algebra = w
        .create(
            "manager",
            "ref_item",
            json!({ "kind": "subject", "code": "ALG", "label": "Algebra", "parent_id": maths, "min_age": 11, "max_age": 18, "sort_order": 2 }),
        )
        .await;
    let primary = w
        .create(
            "manager",
            "ref_item",
            json!({ "kind": "level", "code": "P1", "label": "Year 1", "cycle": "primary" }),
        )
        .await;
    // Every member reads them, one by one and as a list filtered on the kind.
    for who in READERS.iter().chain(["manager"].iter()) {
        let (st, j) = w
            .call("GET", &format!("/v1/records/ref_item/{algebra}"), who, None)
            .await;
        assert_eq!(
            (st, j["label"].as_str()),
            (StatusCode::OK, Some("Algebra")),
            "{who}: {j}"
        );
        assert_eq!(
            j["parent_label"], "Maths",
            "{who}: the parent's label is copied: {j}"
        );
        // G-PCB-2: the system section reads when it was created and last changed, both set by the database.
        assert!(
            j["created_at"].is_string() && j["updated_at"].is_string(),
            "{who}: a reference item's detail reads its created_at and updated_at: {j}"
        );
        let (st, j) = w
            .call(
                "GET",
                "/v1/records/ref_item?f.kind=subject&sort=sort_order",
                who,
                None,
            )
            .await;
        assert_eq!(st, StatusCode::OK, "{who}: {j}");
        let codes: Vec<&str> = j["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["code"].as_str().unwrap())
            .collect();
        assert_eq!(codes, ["MATH", "ALG"], "{who}: {j}");
    }
    // Nobody but a manager writes: create, change, archive.
    for who in READERS {
        let (st, j) = w
            .call(
                "POST",
                "/v1/records/ref_item",
                who,
                Some(json!({ "kind": "sport", "code": "X", "label": "X" })),
            )
            .await;
        assert_eq!(
            (st, W::code(&j)),
            (StatusCode::FORBIDDEN, Some("access.forbidden")),
            "{who} create: {j}"
        );
        let (st, j) = w
            .patch(who, "ref_item", &algebra, json!({ "label": "Renamed" }))
            .await;
        assert_eq!(
            (st, W::code(&j)),
            (StatusCode::FORBIDDEN, Some("access.forbidden")),
            "{who} edit: {j}"
        );
        let (st, j) = w
            .call(
                "POST",
                &format!("/v1/records/ref_item/{algebra}/archive"),
                who,
                Some(json!({})),
            )
            .await;
        assert_eq!(
            (st, W::code(&j)),
            (StatusCode::FORBIDDEN, Some("access.forbidden")),
            "{who} archive: {j}"
        );
    }
    let (st, j) = w
        .patch(
            "manager",
            "ref_item",
            &algebra,
            json!({ "label": "Algebra I" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // Rules: one code per kind (the same code in another kind is fine), the age range, the parent's kind.
    let (st, j) = w
        .call(
            "POST",
            "/v1/records/ref_item",
            "manager",
            Some(json!({ "kind": "subject", "code": "MATH", "label": "Again" })),
        )
        .await;
    assert_eq!(
        (st, W::code(&j)),
        (StatusCode::CONFLICT, Some("record.duplicate")),
        "{j}"
    );
    w.create(
        "manager",
        "ref_item",
        json!({ "kind": "theme", "code": "MATH", "label": "Maths week" }),
    )
    .await;
    w.create(
        "manager",
        "ref_item",
        json!({ "kind": "event_type", "code": "FAIR", "label": "Association fair" }),
    )
    .await;
    let (st, j) = w
        .call("POST", "/v1/records/ref_item", "manager", Some(json!({ "kind": "subject", "code": "GEO", "label": "Geometry", "min_age": 12, "max_age": 10 })))
        .await;
    assert_eq!(
        (st, W::code(&j)),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("ref_item.age_range")),
        "{j}"
    );
    let (st, j) = w
        .call("POST", "/v1/records/ref_item", "manager", Some(json!({ "kind": "subject", "code": "GEO", "label": "Geometry", "parent_id": primary })))
        .await;
    assert_eq!(
        (st, W::code(&j)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("ref_item.parent_kind")
        ),
        "{j}"
    );
    let (st, j) = w
        .patch("manager", "ref_item", &maths, json!({ "parent_id": maths }))
        .await;
    assert_eq!(
        (st, W::code(&j)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("ref_item.parent_kind")
        ),
        "itself: {j}"
    );
    // An unknown mode is refused; the kind is fixed at creation.
    let (st, j) = w
        .call("POST", "/v1/records/ref_item", "manager", Some(json!({ "kind": "sport", "code": "SW", "label": "Swimming", "modes": ["underwater"] })))
        .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{j}");
    let (st, j) = w
        .patch(
            "manager",
            "ref_item",
            &primary,
            json!({ "kind": "subject" }),
        )
        .await;
    assert!(
        st.is_client_error(),
        "the kind is not an update field: {st} {j}"
    );
    // Archive makes it read-only; reactivate brings it back.
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/records/ref_item/{primary}/archive"),
            "manager",
            Some(json!({})),
        )
        .await;
    assert_eq!(
        (st, j["status"].as_str()),
        (StatusCode::OK, Some("archived")),
        "{j}"
    );
    let (st, _) = w
        .patch(
            "manager",
            "ref_item",
            &primary,
            json!({ "label": "Year one" }),
        )
        .await;
    assert!(st.is_client_error(), "an archived item is read-only: {st}");
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/records/ref_item/{primary}/reactivate"),
            "manager",
            Some(json!({})),
        )
        .await;
    assert_eq!(
        (st, j["status"].as_str()),
        (StatusCode::OK, Some("active")),
        "{j}"
    );
}

/// D6: a programme is drafted, activated, suspended and resumed, then closed for good; every member reads it, only
/// managers write it or run its commands; its dates hold.
#[tokio::test]
async fn programmes_follow_their_lifecycle() {
    let Some(w) = world().await else { return };
    let p = w
        .create(
            "manager",
            "programme",
            json!({ "label": "After-school help", "delivery": "hybrid", "track": "Homework", "sort_order": 1, "code": "ASH", "starts_on": "2026-09-01", "ends_on": "2027-06-30" }),
        )
        .await;
    for who in READERS {
        let (st, j) = w
            .call("GET", &format!("/v1/records/programme/{p}"), who, None)
            .await;
        assert_eq!(
            (st, j["status"].as_str()),
            (StatusCode::OK, Some("draft")),
            "{who}: {j}"
        );
        let (st, j) = w
            .call(
                "POST",
                &format!("/v1/records/programme/{p}/activate"),
                who,
                Some(json!({})),
            )
            .await;
        assert_eq!(
            (st, W::code(&j)),
            (StatusCode::FORBIDDEN, Some("access.forbidden")),
            "{who} activate: {j}"
        );
        let (st, j) = w
            .call(
                "POST",
                "/v1/records/programme",
                who,
                Some(json!({ "label": "Mine" })),
            )
            .await;
        assert_eq!(
            (st, W::code(&j)),
            (StatusCode::FORBIDDEN, Some("access.forbidden")),
            "{who} create: {j}"
        );
    }
    let step = |cmd: &'static str| {
        let (w, p) = (&w, p.clone());
        async move {
            w.call(
                "POST",
                &format!("/v1/records/programme/{p}/{cmd}"),
                "manager",
                Some(json!({})),
            )
            .await
        }
    };
    // Not from draft: suspend; then the path draft → active → suspended → active → closed.
    let (st, j) = step("suspend").await;
    assert_eq!(st, StatusCode::CONFLICT, "suspend a draft: {j}");
    for (cmd, to) in [
        ("activate", "active"),
        ("suspend", "suspended"),
        ("resume", "active"),
        ("close", "closed"),
    ] {
        let (st, j) = step(cmd).await;
        assert_eq!(
            (st, j["status"].as_str()),
            (StatusCode::OK, Some(to)),
            "{cmd}: {j}"
        );
    }
    let (st, j) = step("resume").await;
    assert_eq!(
        st,
        StatusCode::CONFLICT,
        "a closed programme stays closed: {j}"
    );
    let (st, _) = w
        .patch("manager", "programme", &p, json!({ "label": "Renamed" }))
        .await;
    assert!(
        st.is_client_error(),
        "a closed programme is read-only: {st}"
    );
    // Dates: never ending before starting; one code per agency.
    let (st, j) = w
        .call(
            "POST",
            "/v1/records/programme",
            "manager",
            Some(
                json!({ "label": "Backwards", "starts_on": "2027-01-01", "ends_on": "2026-01-01" }),
            ),
        )
        .await;
    assert_eq!(
        (st, W::code(&j)),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("programme.dates")),
        "{j}"
    );
    let (st, j) = w
        .call(
            "POST",
            "/v1/records/programme",
            "manager",
            Some(json!({ "label": "Same code", "code": "ASH" })),
        )
        .await;
    assert_eq!(
        (st, W::code(&j)),
        (StatusCode::CONFLICT, Some("record.duplicate")),
        "{j}"
    );
}

/// The programmes are searched by what they are about, not by their name alone, and listed newest first where a screen
/// asks: a description is found by whoever reads its programme, and by nobody else.
#[tokio::test]
async fn programmes_are_found_by_description_and_listed_newest_first() {
    let Some(w) = world().await else { return };
    let listed = async |who: &str, query: &str| {
        let path = format!("/v1/records/programme?{query}");
        let (st, j) = w.call("GET", &path, who, None).await;
        assert_eq!(st, StatusCode::OK, "{who} {path}: {j}");
        let rows = j["items"].as_array().unwrap().iter();
        rows.map(|r| r["label"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    for (label, about, roles) in [
        ("Zebra", "Reading aloud, twice a week", J::Null),
        ("Alpha", "Homework help", J::Null),
        ("Middle", "Reading for tutors", json!(["tutor"])),
    ] {
        let b = json!({ "label": label, "description": about, "roles": roles });
        w.create("manager", "programme", b).await;
    }
    for (who, found, newest) in [
        (
            "manager",
            vec!["Middle", "Zebra"],
            vec!["Middle", "Alpha", "Zebra"],
        ),
        ("coord", vec!["Zebra"], vec!["Alpha", "Zebra"]),
    ] {
        let mut by_text = listed(who, "q=reading").await;
        by_text.sort();
        assert_eq!(by_text, found, "BY DESCRIPTION for {who}");
        assert_eq!(
            listed(who, "sort=-created_at").await,
            newest,
            "NEWEST FIRST for {who}"
        );
    }
    let mine = json!({ "label": "Backdated", "created_at": "2020-01-01T00:00:00Z" });
    let (st, j) = w
        .call("POST", "/v1/records/programme", "manager", Some(mine))
        .await;
    assert!(st.is_client_error(), "NOBODY SETS IT: {st} {j}");
}

/// A programme limited to some roles (k-programmes): a member in none of them does not see it anywhere. No list, count,
/// search, export, detail or history shows it, a record that names it shows no name, and they cannot choose it; a
/// record they keep that already names it stays theirs to edit. Managers always see it, an emptied list opens it again.
#[tokio::test]
async fn a_programme_limited_to_some_roles_is_hidden_from_the_others() {
    let Some(w) = world().await else { return };
    let programme = |label: &str, roles: J| json!({ "label": label, "roles": roles });
    w.create("manager", "programme", programme("Club for all", J::Null))
        .await;
    w.create("manager", "programme", programme("Club emptied", json!([])))
        .await;
    let club = w
        .create(
            "manager",
            "programme",
            programme("Club of tutors", json!(["tutor"])),
        )
        .await;
    let person = |programme: &str| json!({ "site_id": w.site, "first_name": "Ana", "last_name": "Reed", "kind": "learner", "programme_id": programme });
    let pupil = w.create("manager", "individual", person(&club)).await;
    let window = w
        .create("manager", "availability", json!({ "site_id": w.site, "programme_id": club, "weekday": "mon", "start_minute": 540, "end_minute": 600, "valid_from": "2026-12-07" }))
        .await;
    let text = |who: &'static str, path: String| {
        let w = &w;
        async move {
            let r = Request::builder()
                .uri(&path)
                .header("authorization", format!("Bearer {}", w.tok[who]))
                .body(Body::empty())
                .unwrap();
            let r = app(w.s.clone()).oneshot(r).await.unwrap();
            let st = r.status();
            let b = r.into_body().collect().await.unwrap().to_bytes();
            (st, String::from_utf8_lossy(&b).to_string())
        }
    };
    let detail = format!("/v1/records/programme/{club}");
    for (who, sees) in [
        ("manager", true),
        ("tutor", true),
        ("coord", false),
        ("parent", false),
        ("child", false),
    ] {
        for path in [
            "/v1/records/programme",
            "/v1/records/programme?q=club",
            "/v1/records/programme?f.status=draft",
            "/v1/records/programme/export.csv",
        ] {
            let (st, t) = text(who, path.into()).await;
            assert_eq!(st, StatusCode::OK, "{who} {path}: {t}");
            assert!(
                t.contains("Club for all") && t.contains("Club emptied"),
                "{who} {path}: {t}"
            );
            assert_eq!(
                t.contains("Club of tutors"),
                sees,
                "a programme limited to tutors, listed for {who} at {path}: {t}"
            );
        }
        let n = if sees { 3 } else { 2 };
        let (_, j) = w
            .call("GET", "/v1/records/programme/count", who, None)
            .await;
        assert_eq!(j["total"], json!(n), "{who} counts the programmes: {j}");
        for path in [detail.clone(), format!("/v1/history/programme/{club}")] {
            let (st, t) = text(who, path.clone()).await;
            let want = if sees {
                StatusCode::OK
            } else {
                StatusCode::NOT_FOUND
            };
            assert_eq!(st, want, "{who} opens {path}: {t}");
        }
    }
    // A record the coordinator reads names it: no name, in the list, the detail and the export.
    for path in [
        "/v1/records/availability".to_string(),
        format!("/v1/records/availability/{window}"),
    ] {
        let (st, t) = text("manager", path.clone()).await;
        assert!(
            st.is_success() && t.contains("Club of tutors"),
            "{path}: {t}"
        );
        let (st, t) = text("coord", path.clone()).await;
        assert!(st.is_success(), "{path}: {t}");
        assert!(
            !t.contains("Club of tutors"),
            "a window names a programme its reader does not see, at {path}: {t}"
        );
    }
    // They cannot choose it, as if it did not exist; they still keep a pupil who follows it.
    let mut free = person(&club);
    free["programme_id"] = J::Null;
    let free = w.create("manager", "individual", free).await;
    let (st, j) = w
        .patch(
            "coord",
            "individual",
            &free,
            json!({ "programme_id": club }),
        )
        .await;
    assert_eq!(
        (st, W::code(&j)),
        (StatusCode::NOT_FOUND, Some("field.ref_not_found")),
        "a coordinator chooses a programme they do not see: {j}"
    );
    let (st, j) = w
        .patch(
            "coord",
            "individual",
            &pupil,
            json!({ "first_name": "Anna" }),
        )
        .await;
    assert_eq!(
        st,
        StatusCode::OK,
        "a pupil of a hidden programme is edited: {j}"
    );
    // Only a manager limits one, to roles that exist; the change counts from the next request.
    let (st, j) = w
        .call(
            "PATCH",
            &detail,
            "tutor",
            Some(json!({ "roles": [], "version": 1 })),
        )
        .await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "a tutor opens their programme to all: {j}"
    );
    let (st, j) = w
        .patch("manager", "programme", &club, json!({ "roles": ["cook"] }))
        .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "an unknown role: {j}");
    for (roles, coord, tutor) in [
        (
            json!(["coordinator"]),
            StatusCode::OK,
            StatusCode::NOT_FOUND,
        ),
        (json!([]), StatusCode::OK, StatusCode::OK),
    ] {
        let (st, j) = w
            .patch("manager", "programme", &club, json!({ "roles": roles }))
            .await;
        assert_eq!(st, StatusCode::OK, "{roles}: {j}");
        assert_eq!(
            text("coord", detail.clone()).await.0,
            coord,
            "coord, {roles}"
        );
        assert_eq!(
            text("tutor", detail.clone()).await.0,
            tutor,
            "tutor, {roles}"
        );
    }
}

/// `programme.limit_roles`: a programme takes only the roles the setting lists, none when it is empty. A role the
/// programme already holds stays when the setting drops it, so the setting shows nobody a programme.
#[tokio::test]
async fn a_programme_is_limited_only_to_the_roles_the_setting_lists() {
    let Some(w) = world().await else { return };
    let set = |roles: J| {
        let w = &w;
        async move {
            let (_, doc) = w.call("GET", "/v1/settings", "admin", None).await;
            let body =
                json!({ "version": doc["version"], "values": { "programme.limit_roles": roles } });
            let (st, j) = w.call("PATCH", "/v1/settings", "admin", Some(body)).await;
            assert_eq!(st, StatusCode::OK, "{j}");
        }
    };
    let new = |roles: J| {
        let w = &w;
        async move {
            let body = json!({ "label": "Club", "roles": roles });
            w.call("POST", "/v1/records/programme", "manager", Some(body))
                .await
        }
    };
    let club = w
        .create(
            "manager",
            "programme",
            json!({ "label": "Club", "roles": ["tutor", "parent"] }),
        )
        .await;
    let limit = |roles: J| w.patch("manager", "programme", &club, json!({ "roles": roles }));
    let refused = |(st, j): (StatusCode, J), listed: J, what: &str| {
        assert_eq!(
            (st, W::code(&j), &j["params"]["options"]),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Some("field.not_an_option"),
                &listed
            ),
            "a role the setting does not list limits a programme, {what}: {j}"
        );
    };
    set(json!(["tutor", "learner"])).await;
    refused(
        new(json!(["parent"])).await,
        json!(["tutor", "learner"]),
        "at create",
    );
    refused(
        limit(json!(["tutor", "parent", "referent"])).await,
        json!(["tutor", "learner"]),
        "at update",
    );
    // What it holds is kept beside a listed one, and is not taken back once gone.
    for (roles, to) in [
        (json!(["parent", "learner"]), StatusCode::OK),
        (json!(["learner"]), StatusCode::OK),
        (
            json!(["learner", "parent"]),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ] {
        let (st, j) = limit(roles.clone()).await;
        assert_eq!(st, to, "{roles}: {j}");
    }
    // Off: no new limit; the one set still hides the programme, and may be lifted.
    set(json!([])).await;
    refused(
        new(json!(["learner"])).await,
        json!([]),
        "when it lists none",
    );
    let path = format!("/v1/records/programme/{club}");
    for (who, st) in [("child", StatusCode::OK), ("tutor", StatusCode::NOT_FOUND)] {
        assert_eq!(
            w.call("GET", &path, who, None).await.0,
            st,
            "{who}, the setting off"
        );
    }
    assert_eq!(limit(json!([])).await.0, StatusCode::OK);
    assert_eq!(w.call("GET", &path, "tutor", None).await.0, StatusCode::OK);
}

/// Another agency's manager reads none of these records (an unknown id), lists none of them and cannot change them.
#[tokio::test]
async fn another_agency_never_reaches_the_reference_data() {
    let Some(w) = world().await else { return };
    let item = w
        .create(
            "manager",
            "ref_item",
            json!({ "kind": "sport", "code": "FOOT", "label": "Football" }),
        )
        .await;
    let prog = w
        .create("manager", "programme", json!({ "label": "Holiday club" }))
        .await;
    for (entity, id) in [("ref_item", &item), ("programme", &prog)] {
        let path = format!("/v1/records/{entity}/{id}");
        let (st, j) = w.call("GET", &path, "manager", None).await;
        assert_eq!(st, StatusCode::OK, "own agency first: {j}");
        let (st, j) = w.call("GET", &path, "other", None).await;
        assert_eq!(
            st,
            StatusCode::NOT_FOUND,
            "other agency reads {entity}: {j}"
        );
        let (st, j) = w
            .call("PATCH", &path, "other", Some(json!({ "version": 1 })))
            .await;
        assert_eq!(
            st,
            StatusCode::NOT_FOUND,
            "other agency edits {entity}: {j}"
        );
        let (st, j) = w
            .call("GET", &format!("/v1/records/{entity}"), "other", None)
            .await;
        assert_eq!(st, StatusCode::OK, "{j}");
        assert_eq!(
            j["items"].as_array().map(Vec::len),
            Some(0),
            "other agency lists {entity}: {j}"
        );
    }
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/records/programme/{prog}/activate"),
            "other",
            Some(json!({})),
        )
        .await;
    assert_eq!(
        st,
        StatusCode::NOT_FOUND,
        "other agency runs a command: {j}"
    );
}

/// The list contract PC-C's pages use: levels filtered by age range (min_age, max_age), programmes sorted by code.
#[tokio::test]
async fn lists_filter_by_age_range_and_sort_programmes_by_code() {
    let Some(w) = world().await else { return };
    for (code, min, max) in [("CP", 6, 7), ("CE", 7, 9), ("CM", 9, 11), ("COL", 11, 15)] {
        w.create(
            "manager",
            "ref_item",
            json!({ "kind": "level", "code": code, "label": code, "min_age": min, "max_age": max }),
        )
        .await;
    }
    // Levels that start at 7 or later and end by 11 (range: from inclusive, to exclusive), as any member reads them.
    let filter = json!({ "and": [
        { "field": "kind", "op": "eq", "value": "level" },
        { "field": "min_age", "op": "range", "from": 7 },
        { "field": "max_age", "op": "range", "to": 12 }
    ] });
    let (st, j) = w
        .call(
            "GET",
            &format!("/v1/records/ref_item?{}&sort=sort_order", fq(&filter)),
            "tutor",
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let mut got = codes(&j);
    got.sort();
    assert_eq!(got, ["CE", "CM"], "age range filter: {j}");
    for (code, label) in [("B2", "Zeta"), ("A1", "Alpha"), ("C3", "Mid")] {
        w.create(
            "manager",
            "programme",
            json!({ "code": code, "label": label }),
        )
        .await;
    }
    for (sort, want) in [("code", ["A1", "B2", "C3"]), ("-code", ["C3", "B2", "A1"])] {
        let (st, j) = w
            .call(
                "GET",
                &format!("/v1/records/programme?sort={sort}"),
                "parent",
                None,
            )
            .await;
        assert_eq!(
            (st, codes(&j)),
            (StatusCode::OK, want.map(String::from).to_vec()),
            "sort={sort}: {j}"
        );
    }
}

/// Items nest one level only, so a chain never loops: a parent with a parent of its own, or an item that already has
/// sub-items, is refused (A under B, then B under A: refused). Boundaries: a single age (min == max) is a range.
#[tokio::test]
async fn items_nest_one_level_and_a_single_age_is_a_range() {
    let Some(w) = world().await else { return };
    let item = |code: &'static str, parent: Option<&str>| {
        let mut b = json!({ "kind": "specialty", "code": code, "label": code });
        if let Some(p) = parent {
            b["parent_id"] = json!(p);
        }
        b
    };
    let a = w.create("manager", "ref_item", item("A", None)).await;
    let b = w.create("manager", "ref_item", item("B", None)).await;
    let c = w.create("manager", "ref_item", item("C", Some(&b))).await;
    // Under C (which has a parent): refused.
    let (st, j) = w
        .call(
            "POST",
            "/v1/records/ref_item",
            "manager",
            Some(item("D", Some(&c))),
        )
        .await;
    assert_eq!(
        (st, W::code(&j)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("ref_item.parent_depth")
        ),
        "{j}"
    );
    // B has a sub-item: it takes no parent.
    let (st, j) = w
        .patch("manager", "ref_item", &b, json!({ "parent_id": a }))
        .await;
    assert_eq!(
        (st, W::code(&j)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("ref_item.parent_depth")
        ),
        "{j}"
    );
    // A under E, then E under A: the second is refused, so there is no loop.
    let e = w.create("manager", "ref_item", item("E", None)).await;
    let (st, j) = w
        .patch("manager", "ref_item", &a, json!({ "parent_id": e }))
        .await;
    assert_eq!(st, StatusCode::OK, "A under E: {j}");
    let (st, j) = w
        .patch("manager", "ref_item", &e, json!({ "parent_id": a }))
        .await;
    assert_eq!(
        (st, W::code(&j)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("ref_item.parent_depth")
        ),
        "E under A: {j}"
    );
    // A single age, and a programme of one day.
    w.create(
        "manager",
        "ref_item",
        json!({ "kind": "level", "code": "Y6", "label": "Age six", "min_age": 6, "max_age": 6 }),
    )
    .await;
    w.create(
        "manager",
        "programme",
        json!({ "label": "One-day fair", "starts_on": "2026-10-03", "ends_on": "2026-10-03" }),
    )
    .await;
}

/// Writes from another agency never reach ours: a parent from our agency is an unknown reference, and its own list
/// may use the same kind and code.
#[tokio::test]
async fn another_agency_writes_only_its_own_lists() {
    let Some(w) = world().await else { return };
    let maths = w
        .create(
            "manager",
            "ref_item",
            json!({ "kind": "subject", "code": "MATH", "label": "Maths" }),
        )
        .await;
    let (st, j) = w
        .call(
            "POST",
            "/v1/records/ref_item",
            "other",
            Some(
                json!({ "kind": "subject", "code": "ALG", "label": "Algebra", "parent_id": maths }),
            ),
        )
        .await;
    assert_eq!(
        (st, W::code(&j)),
        (StatusCode::NOT_FOUND, Some("field.ref_not_found")),
        "{j}"
    );
    w.create(
        "other",
        "ref_item",
        json!({ "kind": "subject", "code": "MATH", "label": "Mathematics" }),
    )
    .await;
}

/// The command routes (`/v1/commands/...`, beside the generic edge) refuse every non-manager, for every command, each
/// tried from a state it applies to (a command from the wrong state is a 409 for anyone, which tells a reader nothing
/// it does not already see). The manager's call on the same record then works.
#[tokio::test]
async fn non_managers_cannot_run_the_reference_commands() {
    let Some(w) = world().await else { return };
    let cmd = |table: &'static str, id: &str, c: &str| format!("/v1/commands/{table}/{id}/{c}");
    let run = |path: String| {
        let w = &w;
        async move { w.call("POST", &path, "manager", Some(json!({}))).await }
    };
    // One record per command, in that command's source state.
    let mut cases: Vec<(String, &str)> = vec![];
    let active = w
        .create(
            "manager",
            "ref_item",
            json!({ "kind": "theme", "code": "T1", "label": "Theme one" }),
        )
        .await;
    cases.push((cmd("ref_items", &active, "archive"), "archived"));
    let archived = w
        .create(
            "manager",
            "ref_item",
            json!({ "kind": "theme", "code": "T2", "label": "Theme two" }),
        )
        .await;
    assert_eq!(
        run(cmd("ref_items", &archived, "archive")).await.0,
        StatusCode::OK
    );
    cases.push((cmd("ref_items", &archived, "reactivate"), "active"));
    let draft = w
        .create("manager", "programme", json!({ "label": "Draft one" }))
        .await;
    cases.push((cmd("programmes", &draft, "activate"), "active"));
    let running = w
        .create("manager", "programme", json!({ "label": "Running" }))
        .await;
    assert_eq!(
        run(cmd("programmes", &running, "activate")).await.0,
        StatusCode::OK
    );
    cases.push((cmd("programmes", &running, "suspend"), "suspended"));
    let paused = w
        .create("manager", "programme", json!({ "label": "Paused" }))
        .await;
    assert_eq!(
        run(cmd("programmes", &paused, "activate")).await.0,
        StatusCode::OK
    );
    assert_eq!(
        run(cmd("programmes", &paused, "suspend")).await.0,
        StatusCode::OK
    );
    cases.push((cmd("programmes", &paused, "resume"), "active"));
    let to_close = w
        .create("manager", "programme", json!({ "label": "Draft two" }))
        .await;
    cases.push((cmd("programmes", &to_close, "close"), "closed"));
    for (path, _) in &cases {
        for who in READERS {
            let (st, j) = w.call("POST", path, who, Some(json!({}))).await;
            assert_eq!(
                (st, W::code(&j)),
                (StatusCode::FORBIDDEN, Some("access.forbidden")),
                "{who} POST {path}: {j}"
            );
        }
    }
    for (path, to) in cases {
        let (st, j) = run(path.clone()).await;
        assert_eq!(
            (st, j["record"]["status"].as_str()),
            (StatusCode::OK, Some(to)),
            "manager POST {path}: {j}"
        );
    }
}

/// Programmes there before the column take the moment their id was made, in the shared tables and in an own schema, so
/// "newest first" is true of them too; one whose id tells no moment takes the migration's. A second run changes nothing.
/// The test's database owner passes row-level security by, so the tenant the script sets for each agency is not proven
/// here.
#[tokio::test]
async fn programmes_already_there_take_the_moment_their_id_was_made() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let (_, script) = kernel::migrate::MIGRATIONS
        .iter()
        .find(|(n, _)| n.ends_with("_programme_created_at.sql"))
        .expect("the migration");
    let [shared, own] = [0; 2].map(|_| TenantId(Uuid::new_v4()));
    for t in [shared, own] {
        db.add_tenant(t, true).await;
    }
    // Two ids of the kernel's (3 and 5 March 2026, UTC), and one made up.
    let rows = |schema: &str, t: TenantId| {
        [
            ("First", "019cb391-c200-7000-8000-000000000001"),
            ("Second", "019cbdde-7a00-7000-8000-000000000002"),
            ("Seeded", "5d1f3a52-9c1e-4b7a-8a55-000000000003"),
        ]
        .map(|(label, id)| {
            format!(
                "INSERT INTO {schema}.programmes (tenant_id, id, label, status) VALUES ('{}', '{id}', '{label}', 'active');",
                t.0
            )
        })
        .concat()
    };
    db.exec(&format!(
        "SELECT kernel_create_tenant_schema('t_programmes');
         UPDATE tenants SET placement = 'own_schema', schema_name = 't_programmes' WHERE id = '{}'; {}{}
         ALTER TABLE programmes DROP COLUMN created_at;
         ALTER TABLE t_programmes.programmes DROP COLUMN created_at;",
        own.0,
        rows("public", shared),
        rows("t_programmes", own),
    ))
    .await;
    db.exec(script).await;
    db.exec(script).await;
    for (schema, t) in [("public", shared), ("t_programmes", own)] {
        let of = |what: &str| {
            format!(
                "(SELECT string_agg({what}, ' ' ORDER BY created_at DESC, id) FROM {schema}.programmes WHERE tenant_id = '{}')",
                t.0
            )
        };
        let day = "label || '=' || CASE WHEN created_at > now() - interval '1 hour' THEN 'now' \
                   ELSE to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD') END";
        let is = of(day);
        db.exec(&format!(
            "DO $$ BEGIN IF {is} IS DISTINCT FROM 'Seeded=now Second=2026-03-05 First=2026-03-03' \
             THEN RAISE EXCEPTION 'NEWEST FIRST of those already in {schema}: %', {is}; END IF; END $$"
        ))
        .await;
    }
}

impl W {
    /// GET of a CSV export as `who`: its status and its text.
    async fn csv(&self, path: &str, who: &str) -> (StatusCode, String) {
        let req = Request::builder()
            .method("GET")
            .uri(path)
            .header("authorization", format!("Bearer {}", self.tok[who]))
            .body(Body::empty())
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, String::from_utf8_lossy(&bytes).into_owned())
    }
}

/// PERM-0084, 0090 (scr-console-tick): the activity types and activities pages export what their list shows. Every
/// role of the agency that reads the lists exports them; another agency's export holds none of ours.
#[tokio::test]
async fn each_role_exports_the_activity_lists_and_another_agency_none_of_them() {
    let Some(w) = world().await else { return };
    w.create(
        "manager",
        "ref_item",
        json!({ "kind": "activity_type", "code": "ART", "label": "Arts and crafts" }),
    )
    .await;
    w.create(
        "manager",
        "ref_item",
        json!({ "kind": "activity", "code": "CLAY", "label": "Clay modelling" }),
    )
    .await;
    for (kind, label) in [
        ("activity_type", "Arts and crafts"),
        ("activity", "Clay modelling"),
    ] {
        let path = format!("/v1/records/ref_item/export.csv?f.kind={kind}");
        for who in ["manager", "admin", "coord", "tutor", "parent", "child"] {
            let (st, csv) = w.csv(&path, who).await;
            assert_eq!(st, StatusCode::OK, "{who} exports {kind}: {csv}");
            assert!(
                csv.contains(label),
                "EXPORT: {who}'S {kind} EXPORT HOLDS THE AGENCY'S LIST: {csv}"
            );
        }
        let (st, csv) = w.csv(&path, "other").await;
        assert!(
            st != StatusCode::OK || !csv.contains(label),
            "EXPORT: ANOTHER AGENCY'S {kind} EXPORT HOLDS NONE OF OURS: {st} {csv}"
        );
    }
}

/// Course paths are a list of the agency, each with a colour, and a programme names one: its label and colour come with
/// the programme for every reader, and follow the item. Programmes have a rank per delivery mode, which two may share.
#[tokio::test]
async fn a_programme_names_its_course_path_and_its_rank_per_mode() {
    let Some(w) = world().await else { return };
    let item = |kind: &str, code: &str, more: J| {
        let mut b = json!({ "kind": kind, "code": code, "label": code });
        for (k, v) in more.as_object().unwrap() {
            b[k] = v.clone();
        }
        b
    };
    let blue = json!({ "colour": "blue" });
    let path = w
        .create("manager", "ref_item", item("course_path", "EXAMS", blue))
        .await;
    let subject = w
        .create("manager", "ref_item", item("subject", "MATHS", json!({})))
        .await;
    let post = |body: J| w.call("POST", "/v1/records/programme", "manager", Some(body));
    let (st, j) = post(json!({ "label": "No path", "course_path_id": subject })).await;
    assert!(
        st.is_client_error(),
        "A SUBJECT IS NO COURSE PATH: {st} {j}"
    );
    let (st, j) = post(json!({ "label": "No rank", "rank_remote": 0 })).await;
    assert_eq!(
        st,
        StatusCode::UNPROCESSABLE_ENTITY,
        "ranks start at 1: {j}"
    );
    let shade = item("course_path", "OTHER", json!({ "colour": "#0000ff" }));
    let (st, j) = w
        .call("POST", "/v1/records/ref_item", "manager", Some(shade))
        .await;
    assert_eq!(
        st,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a colour is a name: {j}"
    );
    for (code, here, away) in [("A", 2, 1), ("B", 1, 1), ("C", 3, 2)] {
        let body = json!({ "label": format!("Programme {code}"), "code": code, "course_path_id": path, "rank_in_person": here, "rank_remote": away });
        w.create("manager", "programme", body).await;
    }
    let (st, j) = w
        .patch(
            "manager",
            "ref_item",
            &path,
            json!({ "label": "Exam year", "colour": "green" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    for (query, want) in [
        ("sort=rank_in_person", vec!["B", "A", "C"]),
        ("sort=-rank_remote&f.rank_remote=2", vec!["C"]),
        ("sort=rank_in_person&f.rank_remote=1", vec!["B", "A"]),
    ] {
        let url = format!("/v1/records/programme?f.course_path_id={path}&{query}");
        let (st, j) = w.call("GET", &url, "tutor", None).await;
        assert_eq!(
            (st, codes(&j)),
            (StatusCode::OK, want.iter().map(|c| c.to_string()).collect()),
            "{query}: {j}"
        );
        for row in j["items"].as_array().unwrap() {
            assert_eq!(
                (&row["course_path_label"], &row["course_path_colour"]),
                (&json!("Exam year"), &json!("green")),
                "THE PATH'S NAME AND COLOUR FOLLOW: {j}"
            );
        }
    }
}

/// A list of the agency comes in the order it gives, page by page, also when it is searched and filtered by status.
#[tokio::test]
async fn a_list_comes_in_the_agencys_order() {
    let Some(w) = world().await else { return };
    let mut ids = BTreeMap::new();
    for (code, rank) in [("alg", 30), ("geo", 10), ("bio", 20), ("old", 5)] {
        let item = json!({ "kind": "specialty", "code": code, "label": format!("Course {code}"), "sort_order": rank });
        ids.insert(code, w.create("manager", "ref_item", item).await);
    }
    let path = format!("/v1/commands/ref_items/{}/archive", ids["old"]);
    let (st, j) = w.call("POST", &path, "manager", Some(json!({}))).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let list = "/v1/records/ref_item?f.kind=specialty";
    let paged = async |q: &str| {
        let mut got = vec![];
        for from in [0, 2] {
            let path = format!("{list}{q}&limit=2&offset={from}");
            let (st, j) = w.call("GET", &path, "tutor", None).await;
            assert_eq!(st, StatusCode::OK, "{path}: {j}");
            got.extend(codes(&j));
        }
        got
    };
    assert_eq!(
        paged("").await,
        ["old", "geo", "bio", "alg"],
        "THE ORDER GIVEN"
    );
    let open = paged("&f.status=active&q=course").await;
    assert_eq!(open, ["geo", "bio", "alg"], "SEARCHED AND FILTERED");
    let (st, j) = w
        .patch(
            "manager",
            "ref_item",
            &ids["alg"],
            json!({ "sort_order": 1 }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(paged("&f.status=active").await[0], "alg", "MOVED FIRST");
}

/// A list can ask for one track and, with it, the programmes that name none: "the standard track" of an agency.
#[tokio::test]
async fn a_track_is_asked_with_the_programmes_that_have_none() {
    let Some(w) = world().await else { return };
    for (code, track) in [
        ("P1", json!("standard")),
        ("P2", J::Null),
        ("P3", json!("advanced")),
        ("P4", json!("")),
    ] {
        let body = json!({ "label": code, "code": code, "track": track });
        w.create("manager", "programme", body).await;
    }
    let of = async |filter: J| {
        let hex = |b: u8| format!("%{b:02X}");
        let filter: String = filter.to_string().bytes().map(hex).collect();
        let path = format!("/v1/records/programme?sort=code&filter={filter}");
        let (st, j) = w.call("GET", &path, "manager", None).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let codes = j["items"].as_array().unwrap().iter();
        codes
            .map(|r| r["code"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    let standard = json!({ "field": "track", "op": "eq", "value": "standard" });
    assert_eq!(of(standard.clone()).await, ["P1"]);
    let none = json!({ "field": "track", "op": "is_empty" });
    assert_eq!(
        of(json!({ "or": [standard, none] })).await,
        ["P1", "P2", "P4"],
        "THE STANDARD TRACK WITHOUT THOSE THAT NAME NONE"
    );
}
