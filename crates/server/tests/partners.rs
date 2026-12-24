//! Partners (back office lane KD5, D9: `packs/tutoring/blueprints/partner.yaml`) over HTTP on a real database.
//! Partners and sport clubs are staff-only: managers, coordinators and remote coordinators read them, only managers
//! create, change, archive and reactivate them, and a tutor, a guardian and a learner get the answer of an unknown id.
//! Probes per role (coordinator, remote coordinator, tutor, parent, pupil), another agency (an unknown id, its own
//! list empty of ours, a sport it cannot reference), and the rules: a sport from the sport list, an https website, one
//! code per agency, the lifecycle. Every refusal follows the positive case on the same data.
#![cfg(feature = "testkit")]

use std::collections::BTreeMap;
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Cause, Clock, ListQuery, RecordId, Records, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

/// `coord`, `tutor`, `parent` and `child` are at the site, the manager and `remote` (a remote coordinator) on the
/// network; `other` manages another agency.
const PEOPLE: [&str; 7] = [
    "manager", "coord", "remote", "tutor", "parent", "child", "other",
];
/// Staff who read partners but do not write them.
const READERS: [&str; 2] = ["coord", "remote"];
/// Members who are not staff: partners are hidden from them (an unknown id).
const NOT_STAFF: [&str; 3] = ["tutor", "parent", "child"];

struct W {
    s: Shared,
    tenant: TenantId,
    _db: TestDb,
    tok: BTreeMap<&'static str, String>,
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
        ("coord", site, "coordinator", vec![site]),
        ("remote", net, "remote_coordinator", vec![]),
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
        tenant,
        _db: db,
        tok,
    })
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
    async fn patch(&self, who: &str, id: &str, mut body: J) -> (StatusCode, J) {
        let path = format!("/v1/records/partner/{id}");
        let (_, cur) = self.call("GET", &path, "manager", None).await;
        body["version"] = cur["version"].clone();
        self.call("PATCH", &path, who, Some(body)).await
    }

    async fn command(&self, who: &str, id: &str, cmd: &str) -> (StatusCode, J) {
        self.call(
            "POST",
            &format!("/v1/records/partner/{id}/{cmd}"),
            who,
            Some(json!({})),
        )
        .await
    }

    /// The raw body of a GET (exports are CSV).
    async fn raw(&self, path: &str, who: &str) -> (StatusCode, String) {
        let req = Request::builder()
            .method("GET")
            .uri(path)
            .header("authorization", format!("Bearer {}", self.tok[who]))
            .body(Body::empty())
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, String::from_utf8_lossy(&bytes).to_string())
    }

    fn code(j: &J) -> Option<&str> {
        j["code"].as_str()
    }
}

fn club(sport: &str) -> J {
    json!({
        "kind": "sport_club",
        "name": "North Football Club",
        "code": "NFC",
        "description": "Saturday sessions for pupils",
        "sport_id": sport,
        "address_line1": "2 Stadium Road",
        "address_line2": "Gate C",
        "postal_code": "75002",
        "city": "Paris",
        "country": "France",
        "department": "75",
        "contact_name": "C. Coach",
        "contact_email": "coach@example.test",
        "contact_phone": "+33 1 00 00 00 10",
        "website": "https://club.example.test",
        "notes": "Demo"
    })
}

/// G131: a partner's department is written on create and update, read by every staff reader, and lists filter and
/// sort by it; a value over 100 characters is refused at the field.
#[tokio::test]
async fn partners_are_listed_by_department() {
    let Some(w) = world().await else { return };
    let paris = w
        .create(
            "manager",
            "partner",
            json!({ "kind": "partner", "name": "Paris library", "department": "75" }),
        )
        .await;
    let lyon = w
        .create(
            "manager",
            "partner",
            json!({ "kind": "partner", "name": "Lyon library", "department": "69" }),
        )
        .await;
    w.create(
        "manager",
        "partner",
        json!({ "kind": "partner", "name": "Nowhere" }),
    )
    .await;
    for who in READERS.iter().chain(["manager"].iter()) {
        let (st, j) = w
            .call("GET", "/v1/records/partner?f.department=75", who, None)
            .await;
        assert_eq!(st, StatusCode::OK, "{who}: {j}");
        let ids: Vec<&str> = j["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|r| r["id"].as_str())
            .collect();
        assert_eq!(
            ids,
            vec![paris.as_str()],
            "G131: {who} filters by department: {j}"
        );
    }
    let (st, j) = w
        .call(
            "GET",
            "/v1/records/partner?sort=department&f.kind=partner",
            "coord",
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let deps: Vec<&J> = j["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["department"])
        .collect();
    assert_eq!(
        &deps[..2],
        &[&json!("69"), &json!("75")],
        "G131: sorted by department: {j}"
    );
    let (st, j) = w
        .patch("manager", &lyon, json!({ "department": "13" }))
        .await;
    assert_eq!(
        (st, j["department"].as_str()),
        (StatusCode::OK, Some("13")),
        "G131: the department is updated: {j}"
    );
    let (st, j) = w
        .patch("manager", &lyon, json!({ "department": "x".repeat(101) }))
        .await;
    assert_eq!(
        (st, W::code(&j)),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("field.too_long")),
        "G131: a department over 100 characters: {j}"
    );
}

/// D9: staff read partners and clubs, only managers write them; the sport is an item of the sport list and
/// its label is copied (and follows a rename); an https website; one code per agency; archive and reactivate are the
/// manager's, and an archived partner is read-only.
#[tokio::test]
async fn managers_keep_the_partners() {
    let Some(w) = world().await else { return };
    let football = w
        .create(
            "manager",
            "ref_item",
            json!({ "kind": "sport", "code": "FOOT", "label": "Football" }),
        )
        .await;
    let maths = w
        .create(
            "manager",
            "ref_item",
            json!({ "kind": "subject", "code": "MATH", "label": "Maths" }),
        )
        .await;
    let c = w.create("manager", "partner", club(&football)).await;
    let p = w
        .create(
            "manager",
            "partner",
            json!({ "kind": "partner", "name": "City library" }),
        )
        .await;
    for who in READERS.iter().chain(["manager"].iter()) {
        let (st, j) = w
            .call("GET", &format!("/v1/records/partner/{c}"), who, None)
            .await;
        assert_eq!(st, StatusCode::OK, "{who} reads: {j}");
        // A remote coordinator reads the internal fields as null (partner_contacts_are_staff_only).
        let masked_reader = *who == "remote";
        for (k, v) in club(&football).as_object().unwrap() {
            let masked =
                ["contact_name", "contact_email", "contact_phone", "notes"].contains(&k.as_str());
            let want = if masked_reader && masked { &J::Null } else { v };
            assert_eq!(&j[k], want, "{who} {k}: {j}");
        }
        assert_eq!(j["sport_label"], "Football", "{who}: {j}");
        assert_eq!(j["status"], "active", "{who}: {j}");
        let (st, j) = w
            .call("GET", "/v1/records/partner?sort=name", who, None)
            .await;
        assert_eq!(st, StatusCode::OK, "{who} lists: {j}");
        assert_eq!(
            j["items"].as_array().map(Vec::len),
            Some(2),
            "{who} lists: {j}"
        );
    }
    // Writes: managers only (the members who are not staff: partners_answer_non_staff_like_an_unknown_id).
    for who in READERS {
        let (st, j) = w
            .call(
                "POST",
                "/v1/records/partner",
                who,
                Some(json!({ "kind": "partner", "name": "Mine" })),
            )
            .await;
        assert_eq!(
            (st, W::code(&j)),
            (StatusCode::FORBIDDEN, Some("access.forbidden")),
            "WRITE: {who} creates a partner: {j}"
        );
        let (st, j) = w.patch(who, &c, json!({ "name": "Mine" })).await;
        assert_eq!(
            (st, W::code(&j)),
            (StatusCode::FORBIDDEN, Some("access.forbidden")),
            "{who} edit: {j}"
        );
        let (st, j) = w.command(who, &p, "archive").await;
        assert_eq!(
            (st, W::code(&j)),
            (StatusCode::FORBIDDEN, Some("access.forbidden")),
            "{who} archive: {j}"
        );
        // The same command on the commands route.
        let (st, j) = w
            .call(
                "POST",
                &format!("/v1/commands/partners/{p}/archive"),
                who,
                Some(json!({})),
            )
            .await;
        assert_eq!(
            (st, W::code(&j)),
            (StatusCode::FORBIDDEN, Some("access.forbidden")),
            "{who} archives on the commands route: {j}"
        );
    }
    let (st, j) = w.patch("manager", &c, json!({ "city": "Lyon" })).await;
    assert_eq!(
        (st, j["city"].as_str()),
        (StatusCode::OK, Some("Lyon")),
        "{j}"
    );
    // The sport's label follows a rename of the item (H8).
    let (_, cur) = w
        .call(
            "GET",
            &format!("/v1/records/ref_item/{football}"),
            "manager",
            None,
        )
        .await;
    let (st, j) = w
        .call(
            "PATCH",
            &format!("/v1/records/ref_item/{football}"),
            "manager",
            Some(json!({ "label": "Soccer", "version": cur["version"] })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (_, j) = w
        .call("GET", &format!("/v1/records/partner/{c}"), "coord", None)
        .await;
    assert_eq!(j["sport_label"], "Soccer", "{j}");
    // Rules: a sport from the sport list, an https website, a known kind, one code per agency.
    let mut subject = club(&maths);
    subject["code"] = json!("X1");
    // Each case names itself, so a mutation is proved on its own case (tests/mutations.d/partners.yaml).
    for (body, st_want, code, wall) in [
        (
            subject,
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("partner.sport_kind"),
            "SPORT: a subject accepted as a club's sport",
        ),
        (
            json!({ "kind": "partner", "name": "Plain", "website": "http://plain.example.test" }),
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("partner.website"),
            "PARTNER WEBSITE: plain http accepted",
        ),
        (
            json!({ "kind": "partner", "name": "Script", "website": "javascript:alert(1)" }),
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("partner.website"),
            "PARTNER WEBSITE: a script address accepted",
        ),
        (
            json!({ "kind": "partner", "name": "User part", "website": "https://club.example.test@evil.example.test/" }),
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("partner.website"),
            "PARTNER WEBSITE: a user part accepted",
        ),
        // `@` anywhere, not only before the host.
        (
            json!({ "kind": "partner", "name": "At in path", "website": "https://club.example.test/a@b" }),
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("partner.website"),
            "PARTNER WEBSITE: an @ in the path accepted",
        ),
        (
            json!({ "kind": "partner", "name": "No slashes", "website": "https:x" }),
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("partner.website"),
            "PARTNER WEBSITE: https without // accepted",
        ),
        (
            json!({ "kind": "school", "name": "Wrong kind" }),
            StatusCode::UNPROCESSABLE_ENTITY,
            None,
            "KIND: an undeclared kind accepted",
        ),
        (
            json!({ "kind": "partner", "name": "Same code", "code": "NFC" }),
            StatusCode::CONFLICT,
            Some("record.duplicate"),
            "CODE: a second partner with the same code accepted",
        ),
    ] {
        let (st, j) = w
            .call("POST", "/v1/records/partner", "manager", Some(body.clone()))
            .await;
        assert_eq!(st, st_want, "{wall}: {body}: {j}");
        if let Some(code) = code {
            assert_eq!(W::code(&j), Some(code), "{wall}: {body}: {j}");
        }
    }
    // The same rules on a change (they run on_set).
    for (body, code, wall) in [
        (
            json!({ "sport_id": maths }),
            "partner.sport_kind",
            "SPORT: a subject set as a club's sport on edit",
        ),
        (
            json!({ "website": "https://club.example.test@evil.example.test/" }),
            "partner.website",
            "PARTNER WEBSITE: a user part set on edit",
        ),
    ] {
        let (st, j) = w.patch("manager", &c, body.clone()).await;
        assert_eq!(
            (st, W::code(&j)),
            (StatusCode::UNPROCESSABLE_ENTITY, Some(code)),
            "{wall}: {body}: {j}"
        );
    }
    // Lifecycle: archived is read-only until reactivated.
    let (st, j) = w.command("manager", &p, "archive").await;
    assert_eq!(
        (st, j["status"].as_str()),
        (StatusCode::OK, Some("archived")),
        "{j}"
    );
    let (st, j) = w.patch("manager", &p, json!({ "name": "Renamed" })).await;
    assert_eq!(
        st,
        StatusCode::CONFLICT,
        "an archived partner is read-only: {j}"
    );
    let (st, j) = w.command("manager", &p, "archive").await;
    assert_eq!(st, StatusCode::CONFLICT, "archived twice: {j}");
    for who in READERS {
        let (st, j) = w.command(who, &p, "reactivate").await;
        assert_eq!(
            (st, W::code(&j)),
            (StatusCode::FORBIDDEN, Some("access.forbidden")),
            "{who} reactivate: {j}"
        );
    }
    let (st, j) = w.command("manager", &p, "reactivate").await;
    assert_eq!(
        (st, j["status"].as_str()),
        (StatusCode::OK, Some("active")),
        "{j}"
    );
    // Filters the pages use: kind and sport.
    let filter = json!({ "and": [
        { "field": "kind", "op": "eq", "value": "sport_club" },
        { "field": "sport_id", "op": "eq", "value": football }
    ] });
    let mut q = String::from("filter=");
    for b in filter.to_string().bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            q.push(b as char);
        } else {
            q.push_str(&format!("%{b:02X}"));
        }
    }
    let (st, j) = w
        .call("GET", &format!("/v1/records/partner?{q}"), "coord", None)
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(j["items"].as_array().map(Vec::len), Some(1), "{j}");
}

/// Another agency's manager reads none of our partners (an unknown id), lists none, cannot change or archive them,
/// cannot name our sport, and reuses our codes.
#[tokio::test]
async fn another_agency_never_reaches_our_partners() {
    let Some(w) = world().await else { return };
    let football = w
        .create(
            "manager",
            "ref_item",
            json!({ "kind": "sport", "code": "FOOT", "label": "Football" }),
        )
        .await;
    let c = w.create("manager", "partner", club(&football)).await;
    let path = format!("/v1/records/partner/{c}");
    let unknown = format!("/v1/records/partner/{}", Uuid::new_v4());
    let (st_u, j_u) = w.call("GET", &unknown, "other", None).await;
    let (st, j) = w.call("GET", &path, "other", None).await;
    assert_eq!(st_u, StatusCode::NOT_FOUND, "{j_u}");
    assert_eq!(
        (st, W::code(&j)),
        (st_u, W::code(&j_u)),
        "reads ours like an unknown id: {j}"
    );
    let (st, j) = w
        .call(
            "PATCH",
            &path,
            "other",
            Some(json!({ "version": 1, "name": "Ours" })),
        )
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{j}");
    let (st, j) = w.command("other", &c, "archive").await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{j}");
    let (st, j) = w.call("GET", "/v1/records/partner", "other", None).await;
    assert_eq!(j["items"].as_array().map(Vec::len), Some(0), "{st} {j}");
    // Our sport is "not found" for them, like an unknown item.
    let mut theirs = club(&football);
    let (st_o, j_o) = w
        .call("POST", "/v1/records/partner", "other", Some(theirs.clone()))
        .await;
    theirs["sport_id"] = json!(Uuid::new_v4().to_string());
    let (st_x, j_x) = w
        .call("POST", "/v1/records/partner", "other", Some(theirs.clone()))
        .await;
    assert_eq!(st_x, StatusCode::NOT_FOUND, "{j_x}");
    assert_eq!(
        (st_o, W::code(&j_o)),
        (st_x, W::code(&j_x)),
        "our sport answers like an unknown one: {j_o}"
    );
    // Their own club with our code.
    theirs["sport_id"] = J::Null;
    w.create("other", "partner", theirs).await;
}

/// D9 field masks (ADR 004): the person to call at a partner and the notes are internal. Managers and coordinators
/// read them; a remote coordinator reads the partner with those as null, in the detail, the list and the export (the
/// members who are not staff read no partner at all: partners_answer_non_staff_like_an_unknown_id).
#[tokio::test]
async fn partner_contacts_are_staff_only() {
    let Some(w) = world().await else { return };
    let football = w
        .create(
            "manager",
            "ref_item",
            json!({ "kind": "sport", "code": "FOOT", "label": "Football" }),
        )
        .await;
    let c = w.create("manager", "partner", club(&football)).await;
    let internal = ["contact_name", "contact_email", "contact_phone", "notes"];
    let secrets = [
        "D. Coach",
        "coach@example.test",
        "+33 1 00 00 00 10",
        "Demo",
    ];
    let mut body = club(&football);
    // The manager changes a contact, so the history holds contact values (old and new) to hide.
    let (st, j) = w
        .patch("manager", &c, json!({ "contact_name": "D. Coach" }))
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    body["contact_name"] = json!("D. Coach");
    // The history lists that change (actions and command inputs, no field values; partner commands take no
    // inputs), so the masked reader's history below has an entry about a contact to leak.
    let (st, j) = w
        .call("GET", &format!("/v1/history/partner/{c}"), "manager", None)
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        j["items"][0]["action"], "update",
        "the manager's history lists the contact change: {j}"
    );
    for who in ["manager", "coord"] {
        let (st, j) = w
            .call("GET", &format!("/v1/records/partner/{c}"), who, None)
            .await;
        assert_eq!(st, StatusCode::OK, "{who}: {j}");
        for f in internal {
            assert_eq!(j[f], body[f], "staff {who} reads {f}: {j}");
        }
        let (st, csv) = w.raw("/v1/records/partner/export.csv", who).await;
        assert_eq!(st, StatusCode::OK, "{who} export: {csv}");
        for v in secrets {
            assert!(csv.contains(v), "staff {who} exports {v}: {csv}");
        }
    }
    // No reader searches, filters or sorts on a staff-only field (a match would tell a masked reader what it holds):
    // the search finds the club by its name only, and a filter or a sort on a contact is refused for everyone.
    for who in ["manager", "coord", "remote"] {
        let (st, j) = w
            .call("GET", "/v1/records/partner?q=Coach", who, None)
            .await;
        assert_eq!(st, StatusCode::OK, "{who}: {j}");
        assert_eq!(
            j["items"].as_array().map(Vec::len),
            Some(0),
            "SEARCH: {who} finds a partner by its contact: {j}"
        );
        let (st, j) = w
            .call("GET", "/v1/records/partner?q=Football", who, None)
            .await;
        assert_eq!(
            j["items"].as_array().map(Vec::len),
            Some(1),
            "{who} searches the name: {st} {j}"
        );
        let (st, j) = w
            .call("GET", "/v1/records/partner?sort=contact_name", who, None)
            .await;
        assert_eq!(
            (st, W::code(&j), j["params"]["field"].as_str()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Some("list.not_sortable"),
                Some("contact_name")
            ),
            "SORT: {who} sorts on a contact: {j}"
        );
        let filter = json!({ "field": "contact_email", "op": "eq", "value": "coach@example.test" });
        let mut q = String::from("filter=");
        for b in filter.to_string().bytes() {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                q.push(b as char);
            } else {
                q.push_str(&format!("%{b:02X}"));
            }
        }
        let (st, j) = w
            .call("GET", &format!("/v1/records/partner?{q}"), who, None)
            .await;
        assert_eq!(
            (st, W::code(&j), j["params"]["field"].as_str()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Some("list.not_filterable"),
                Some("contact_email")
            ),
            "FILTER: {who} filters on a contact: {j}"
        );
        // A count grouped by a contact would tell its values.
        let (st, j) = w
            .call(
                "GET",
                "/v1/records/partner/count?by=contact_email",
                who,
                None,
            )
            .await;
        assert_eq!(
            (st, W::code(&j), j["params"]["field"].as_str()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Some("list.not_filterable"),
                Some("contact_email")
            ),
            "GROUP: {who} counts by a contact: {j}"
        );
    }
    {
        let who = "remote";
        let (st, j) = w
            .call("GET", &format!("/v1/records/partner/{c}"), who, None)
            .await;
        assert_eq!(st, StatusCode::OK, "{who}: {j}");
        assert_eq!(
            j["name"], "North Football Club",
            "{who} reads the public fields: {j}"
        );
        assert_eq!(j["website"], "https://club.example.test", "{who}: {j}");
        for f in internal {
            assert_eq!(j[f], J::Null, "MASKED: {who} reads {f} in the detail: {j}");
        }
        let (st, j) = w.call("GET", "/v1/records/partner", who, None).await;
        assert_eq!(st, StatusCode::OK, "{who} lists: {j}");
        let row = &j["items"][0];
        assert_eq!(row["name"], "North Football Club", "{who}: {j}");
        for f in internal {
            assert_eq!(row[f], J::Null, "MASKED: {who} reads {f} in the list: {j}");
        }
        let (st, csv) = w.raw("/v1/records/partner/export.csv", who).await;
        assert_eq!(st, StatusCode::OK, "{who} export: {csv}");
        assert!(
            csv.contains("North Football Club"),
            "{who} exports the club: {csv}"
        );
        for v in secrets {
            assert!(!csv.contains(v), "MASKED: {who} exports {v}: {csv}");
        }
        // The record's history shows no contact either.
        let (st, j) = w
            .call("GET", &format!("/v1/history/partner/{c}"), who, None)
            .await;
        assert_eq!(st, StatusCode::OK, "{who} history: {j}");
        let h = j.to_string();
        for v in secrets.iter().chain(&["C. Coach"]) {
            assert!(
                !h.contains(v),
                "HISTORY: {who} reads {v} in the history: {h}"
            );
        }
    }
}

/// D9 is staff-only (inbox kd5 #9): a tutor, a guardian and a learner each get the answer of an unknown id for a
/// partner and its contacts, whatever the route (detail, change, archive); their list, search and export hold no
/// partner, and they create none.
#[tokio::test]
async fn partners_answer_non_staff_like_an_unknown_id() {
    let Some(w) = world().await else { return };
    let football = w
        .create(
            "manager",
            "ref_item",
            json!({ "kind": "sport", "code": "FOOT", "label": "Football" }),
        )
        .await;
    let c = w.create("manager", "partner", club(&football)).await;
    let unknown = Uuid::new_v4().to_string();
    for who in NOT_STAFF {
        let (st_u, j_u) = w
            .call("GET", &format!("/v1/records/partner/{unknown}"), who, None)
            .await;
        assert_eq!(st_u, StatusCode::NOT_FOUND, "{who} unknown: {j_u}");
        let (st, j) = w
            .call("GET", &format!("/v1/records/partner/{c}"), who, None)
            .await;
        assert_eq!((st, &j), (st_u, &j_u), "HIDDEN: {who} reads a partner");
        // The partner's own version, so only its visibility tells the two apart.
        let edit = json!({ "name": "Mine", "version": 1 });
        let (st_u, j_u) = w
            .call(
                "PATCH",
                &format!("/v1/records/partner/{unknown}"),
                who,
                Some(edit.clone()),
            )
            .await;
        let (st, j) = w
            .call(
                "PATCH",
                &format!("/v1/records/partner/{c}"),
                who,
                Some(edit),
            )
            .await;
        assert_eq!(st_u, StatusCode::NOT_FOUND, "{who} edits unknown: {j_u}");
        assert_eq!((st, &j), (st_u, &j_u), "HIDDEN: {who} edits a partner");
        // Every route that takes the partner's id: commands on both routes, and the history.
        for (method, path) in [
            ("POST", "/v1/records/partner/{id}/archive"),
            ("POST", "/v1/records/partner/{id}/reactivate"),
            ("POST", "/v1/commands/partners/{id}/archive"),
            ("POST", "/v1/commands/partners/{id}/reactivate"),
            ("GET", "/v1/history/partner/{id}"),
        ] {
            let body = (method == "POST").then(|| json!({}));
            let (st_u, j_u) = w
                .call(method, &path.replace("{id}", &unknown), who, body.clone())
                .await;
            let (st, j) = w.call(method, &path.replace("{id}", &c), who, body).await;
            assert_eq!(st_u, StatusCode::NOT_FOUND, "{who} {path} unknown: {j_u}");
            assert_eq!((st, &j), (st_u, &j_u), "HIDDEN: {who} {method} {path}");
        }
        // Counts: nothing to count, grouped or not.
        for q in ["", "?by=kind", "?q=Football"] {
            let (st, j) = w
                .call("GET", &format!("/v1/records/partner/count{q}"), who, None)
                .await;
            assert_eq!(st, StatusCode::OK, "{who} count {q}: {j}");
            assert_eq!(
                j["total"],
                json!(0),
                "HIDDEN: {who} counts a partner {q}: {j}"
            );
            if q == "?by=kind" {
                assert_eq!(
                    j["by"]["kind"].as_object().map(|m| m.len()).unwrap_or(0),
                    0,
                    "HIDDEN: {who} counts partners by kind: {j}"
                );
            }
        }
        for q in ["", "?q=Football", "?q=Coach"] {
            let (st, j) = w
                .call("GET", &format!("/v1/records/partner{q}"), who, None)
                .await;
            assert_eq!(st, StatusCode::OK, "{who} lists {q}: {j}");
            assert_eq!(
                j["items"].as_array().map(Vec::len),
                Some(0),
                "HIDDEN: {who} lists a partner {q}: {j}"
            );
        }
        let (st, csv) = w.raw("/v1/records/partner/export.csv", who).await;
        assert_eq!(st, StatusCode::OK, "{who} export: {csv}");
        for v in ["North Football Club", "C. Coach", "coach@example.test"] {
            assert!(!csv.contains(v), "HIDDEN: {who} exports {v}: {csv}");
        }
        let (st, j) = w
            .call(
                "POST",
                "/v1/records/partner",
                who,
                Some(json!({ "kind": "partner", "name": "Mine" })),
            )
            .await;
        assert_eq!(
            (st, W::code(&j)),
            (StatusCode::FORBIDDEN, Some("access.forbidden")),
            "NOT STAFF: {who} creates a partner: {j}"
        );
    }
}

/// The system timer has no job on partners: it reads and lists none (policy `no-system-reads-partners`).
#[tokio::test]
async fn the_timer_reads_no_partner() {
    let Some(w) = world().await else { return };
    let c = w
        .create(
            "manager",
            "partner",
            json!({ "kind": "partner", "name": "City library" }),
        )
        .await;
    let timer = RequestCtx::system(w.tenant, Cause::Timer);
    let rid = RecordId(Uuid::parse_str(&c).unwrap());
    assert!(
        w.s.kernel.get(&timer, "partners", rid).await.is_err(),
        "TIMER: the timer reads a partner"
    );
    let all =
        w.s.kernel
            .list(&timer, "partners", ListQuery::default())
            .await
            .unwrap_or_default();
    assert!(all.is_empty(), "TIMER: the timer lists a partner: {all:?}");
}

/// The contacts and the notes are declared internal: the declaration the mask reads (the HTTP side is
/// partner_contacts_are_staff_only).
#[test]
fn partner_contacts_are_declared_internal() {
    let man = manifest::tutoring();
    let bp = man.blueprint("partner").expect("partner blueprint");
    let internal = &bp.access.as_ref().expect("access").internal;
    for f in ["contact_name", "contact_email", "contact_phone", "notes"] {
        assert!(
            internal.iter().any(|x| x == f),
            "INTERNAL: {f} is not declared internal: {internal:?}"
        );
    }
}

/// A sport the agency retired is given to no club anew, on create or on edit; the club that holds it keeps it and is
/// edited as before. The page is told which items to offer.
#[tokio::test]
async fn a_retired_sport_goes_to_no_other_club() {
    let Some(w) = world().await else { return };
    let mut sports = vec![];
    for (code, label) in [("FOOT", "Football"), ("ROW", "Rowing")] {
        let body = json!({ "kind": "sport", "code": code, "label": label });
        sports.push(w.create("manager", "ref_item", body).await);
    }
    let (kept, retired) = (sports[0].as_str(), sports[1].as_str());
    let holder = w.create("manager", "partner", club(retired)).await;
    let mut other = club(kept);
    other["code"] = json!("OTHER");
    let other = w.create("manager", "partner", other).await;
    let path = format!("/v1/records/ref_item/{retired}/archive");
    let (st, j) = w.call("POST", &path, "manager", Some(json!({}))).await;
    assert_eq!(st, StatusCode::OK, "{j}");

    let mut anew = club(retired);
    anew["code"] = json!("ANEW");
    let created = w
        .call("POST", "/v1/records/partner", "manager", Some(anew))
        .await;
    let edited = w
        .patch("manager", &other, json!({ "sport_id": retired }))
        .await;
    for (how, (st, j)) in [("created", created), ("edited", edited)] {
        assert_eq!(
            (st, &j["code"]),
            (StatusCode::NOT_FOUND, &json!("field.ref_not_found")),
            "RETIRED SPORT: taken by a club {how} with it: {j}"
        );
    }
    let (st, j) = w
        .patch(
            "manager",
            &holder,
            json!({ "city": "Lakeside", "sport_id": retired }),
        )
        .await;
    assert_eq!(
        (st, &j["sport_id"], &j["city"]),
        (StatusCode::OK, &json!(retired), &json!("Lakeside")),
        "kept by the club that holds it"
    );
    let (_, meta) = w.call("GET", "/v1/meta/partner", "manager", None).await;
    let mut fields = meta["fields"].as_array().unwrap().iter();
    let told = fields.find(|f| f["name"] == "sport_id").unwrap();
    assert_eq!(told["source"]["live"], json!(["active"]), "{told}");
}
