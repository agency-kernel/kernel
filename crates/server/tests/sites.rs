//! Sites (back office lane KD5, D10: `packs/tutoring/blueprints/org_unit.yaml` create, `site_profile.yaml`,
//! `site_contact.yaml`) over HTTP on a real database. Managers create org units under the units their manager
//! membership manages, never a root and never elsewhere; nobody moves a unit; a created unit is in the org closure at
//! once (a coordinator of its parent sees it). A site's profile and contacts are read by whoever sees the unit and
//! written by managers only. Probes per role, another agency (the same answer as an unknown id), the timer principal,
//! the rules and their boundaries. Every refusal follows the positive case on the same data.
#![cfg(feature = "testkit")]

use std::collections::BTreeMap;
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Cause, Clock, ListQuery, Records, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

/// `manager` manages the whole network (scope: the root), `narrow` the north site only, `scopeless` nothing; `coord`
/// coordinates the north site; `admin` is a tenant-wide coordinator (the pack's admin role, publishes policies);
/// `other` manages another agency.
const PEOPLE: [&str; 12] = [
    "manager",
    "remote_n",
    "narrow",
    "scopeless",
    "coord",
    "remote",
    "tutor",
    "parent",
    "child",
    "admin",
    "other",
    "other_coord",
];
/// Members with no org reach: every site profile and contact is "not found" for them, and every unit but a parent's
/// own (G41: a parent sees the unit of their parent membership, view only).
const UNREACHED: [&str; 3] = ["tutor", "parent", "child"];
/// Members who are not managers: no unit, profile or contact write.
const NOT_KEEPERS: [&str; 4] = ["remote", "tutor", "parent", "child"];

struct W {
    s: Shared,
    db: TestDb,
    tenant: TenantId,
    id: BTreeMap<&'static str, Uuid>,
    tok: BTreeMap<&'static str, String>,
    net: Uuid,
    north: Uuid,
    south: Uuid,
    other_root: Uuid,
    other_tenant: TenantId,
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, north, south) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_org_named(
        tenant,
        &[
            (net, None, "Network"),
            (north, Some(net), "North site"),
            (south, Some(net), "South site"),
        ],
    )
    .await;
    let id: BTreeMap<&'static str, Uuid> = PEOPLE.iter().map(|k| (*k, Uuid::new_v4())).collect();
    for (who, unit, role, scope) in [
        ("manager", net, "manager", vec![net]),
        ("narrow", north, "manager", vec![north]),
        ("scopeless", net, "manager", vec![]),
        ("coord", north, "coordinator", vec![north]),
        ("remote", net, "remote_coordinator", vec![]),
        ("remote_n", net, "remote_coordinator", vec![north]),
        ("tutor", north, "tutor", vec![]),
        ("parent", north, "parent", vec![]),
        ("child", north, "learner", vec![]),
        ("admin", net, "manager", vec![net]),
        ("admin", net, "coordinator", vec![net]),
    ] {
        db.bootstrap_member(tenant, ActorId(id[who]), unit, role, &scope)
            .await;
    }
    let other_tenant = TenantId(Uuid::new_v4());
    db.add_tenant(other_tenant, true).await;
    let other_root = Uuid::new_v4();
    db.add_org_named(other_tenant, &[(other_root, None, "Other network")])
        .await;
    for (who, role) in [("other", "manager"), ("other_coord", "coordinator")] {
        db.bootstrap_member(
            other_tenant,
            ActorId(id[who]),
            other_root,
            role,
            &[other_root],
        )
        .await;
    }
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
        let t = if who.starts_with("other") {
            other_tenant
        } else {
            tenant
        };
        tok.insert(who, s.auth.issue(t, ActorId(id[who]), 3600).unwrap());
    }
    Some(W {
        s,
        db,
        tenant,
        id,
        tok,
        net,
        north,
        south,
        other_root,
        other_tenant,
    })
}

impl W {
    async fn call(&self, method: &str, path: &str, who: &str, body: Option<J>) -> (StatusCode, J) {
        self.keyed(method, path, who, None, body).await
    }

    /// [`W::call`] with a replay key (`Idempotency-Key`) when it names one.
    async fn keyed(
        &self,
        method: &str,
        path: &str,
        who: &str,
        key: Option<&str>,
        body: Option<J>,
    ) -> (StatusCode, J) {
        let mut b = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {}", self.tok[who]));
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

    async fn post(&self, who: &str, entity: &str, body: J) -> (StatusCode, J) {
        self.call("POST", &format!("/v1/records/{entity}"), who, Some(body))
            .await
    }

    /// Creates a record as `who`, expecting 201, and returns its id.
    async fn create(&self, who: &str, entity: &str, body: J) -> String {
        let (st, j) = self.post(who, entity, body.clone()).await;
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

    async fn get(&self, who: &str, entity: &str, id: &str) -> (StatusCode, J) {
        self.call("GET", &format!("/v1/records/{entity}/{id}"), who, None)
            .await
    }

    /// The ids `who` lists of `entity` (empty when the list is refused).
    async fn listed(&self, who: &str, entity: &str) -> Vec<String> {
        let (st, j) = self
            .call("GET", &format!("/v1/records/{entity}"), who, None)
            .await;
        if st != StatusCode::OK {
            return vec![];
        }
        j["items"]
            .as_array()
            .unwrap_or_else(|| panic!("no items: {j}"))
            .iter()
            .map(|r| r["id"].as_str().unwrap_or("-").to_string())
            .collect()
    }

    fn code(j: &J) -> Option<&str> {
        j["code"].as_str()
    }

    fn other_tenant(&self) -> TenantId {
        self.other_tenant
    }

    fn ctx(&self, who: &str) -> RequestCtx {
        RequestCtx::user(self.tenant, ActorId(self.id[who]))
    }
}

fn unit(parent: Option<Uuid>, name: &str) -> J {
    match parent {
        Some(p) => json!({ "parent_id": p.to_string(), "kind": "site", "name": name }),
        None => json!({ "kind": "network", "name": name }),
    }
}

/// D10: a manager creates units under the units their manager membership manages, at any depth, and the new unit is
/// in the org closure at once; a unit outside that scope, a root, a manager without a scope and every other role are
/// refused (403); an unknown parent and another agency's unit give the same 404.
#[tokio::test]
async fn managers_create_units_inside_their_scope() {
    let Some(w) = world().await else { return };
    // The narrow manager creates under the north site, and the north site's coordinator sees the new unit at once:
    // it sits under north in the closure. (First: a unit
    // created without its closure rows fails here, under a parent that has them.)
    let north_annex = w
        .create("narrow", "org_unit", unit(Some(w.north), "North annex"))
        .await;
    let (st, j) = w.get("coord", "org_unit", &north_annex).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "coordinator of north sees the new unit: {j}"
    );
    let east = w
        .create("manager", "org_unit", unit(Some(w.net), "East site"))
        .await;
    let annex = w
        .create(
            "manager",
            "org_unit",
            unit(Some(east.parse().unwrap()), "East annex"),
        )
        .await;
    let (st, j) = w.get("manager", "org_unit", &annex).await;
    assert_eq!(
        (st, j["parent_id"].as_str(), j["name"].as_str()),
        (StatusCode::OK, Some(east.as_str()), Some("East annex")),
        "{j}"
    );
    // The coordinator of north does not see the east units (outside their scope).
    for id in [&east, &annex] {
        let (st, j) = w.get("coord", "org_unit", id).await;
        assert_eq!(
            st,
            StatusCode::NOT_FOUND,
            "coordinator of north reads {id}: {j}"
        );
    }
    // A unit under the new one is under north too (ancestors copied, not only the parent).
    let deeper = w
        .create(
            "narrow",
            "org_unit",
            unit(Some(north_annex.parse().unwrap()), "North annex room"),
        )
        .await;
    let (st, j) = w.get("coord", "org_unit", &deeper).await;
    assert_eq!(st, StatusCode::OK, "two levels under north: {j}");
    // Outside the narrow manager's scope: the network itself, the south site, the east units.
    for parent in [w.net, w.south, east.parse().unwrap()] {
        let (st, j) = w
            .post("narrow", "org_unit", unit(Some(parent), "Elsewhere"))
            .await;
        assert_eq!(
            (st, W::code(&j)),
            (StatusCode::FORBIDDEN, Some("access.forbidden")),
            "narrow manager creates under {parent}: {j}"
        );
    }
    // No root, whatever the manager's scope; no unit for a manager without a scope.
    for who in ["manager", "narrow"] {
        let (st, j) = w.post(who, "org_unit", unit(None, "Second network")).await;
        assert_eq!(
            (st, W::code(&j)),
            (StatusCode::FORBIDDEN, Some("access.forbidden")),
            "{who} creates a root: {j}"
        );
    }
    let (st, j) = w
        .post("scopeless", "org_unit", unit(Some(w.north), "Nowhere"))
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "a manager without a scope: {j}");
    // Every other role is refused, its own site included.
    for who in NOT_KEEPERS {
        let (st, j) = w.post(who, "org_unit", unit(Some(w.north), "Mine")).await;
        assert_eq!(
            (st, W::code(&j)),
            (StatusCode::FORBIDDEN, Some("access.forbidden")),
            "{who} creates a unit: {j}"
        );
    }
    // An unknown parent and another agency's unit: one answer.
    let (st_unknown, j_unknown) = w
        .post("manager", "org_unit", unit(Some(Uuid::new_v4()), "Ghost"))
        .await;
    let (st_other, j_other) = w
        .post("manager", "org_unit", unit(Some(w.other_root), "Ghost"))
        .await;
    assert_eq!(st_unknown, StatusCode::NOT_FOUND, "{j_unknown}");
    assert_eq!(
        (st_other, W::code(&j_other)),
        (st_unknown, W::code(&j_unknown)),
        "another agency's unit as a parent answers like an unknown one: {j_other}"
    );
    // Another agency's manager cannot hang a unit under ours: the same 404 as an unknown parent. So does their
    // coordinator.
    let (st, j) = w
        .post("other", "org_unit", unit(Some(w.north), "Intruder"))
        .await;
    assert_eq!(
        (st, W::code(&j)),
        (st_unknown, W::code(&j_unknown)),
        "another agency's manager under our unit: {j}"
    );
    let (st, j) = w
        .post("other_coord", "org_unit", unit(Some(w.north), "Intruder"))
        .await;
    assert_eq!(
        (st, W::code(&j)),
        (st_unknown, W::code(&j_unknown)),
        "another agency's coordinator: {j}"
    );
    // Nothing was created by any refusal: the units are as the successes left them (their closure rows are read
    // above, through the coordinator's view of the north units).
    let names: Vec<String> = {
        let (_, j) = w
            .call("GET", "/v1/records/org_unit?limit=100", "manager", None)
            .await;
        j["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["name"].as_str().unwrap().to_string())
            .collect()
    };
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(
        sorted,
        [
            "East annex",
            "East site",
            "Network",
            "North annex",
            "North annex room",
            "North site",
            "South site"
        ],
        "{names:?}"
    );
}

/// D10: nobody moves a unit (the parent is fixed for every writer); a manager renames the units inside their scope,
/// nobody else; another agency gets 404.
#[tokio::test]
async fn nobody_moves_a_unit_and_managers_rename_inside_their_scope() {
    let Some(w) = world().await else { return };
    let annex = w
        .create("narrow", "org_unit", unit(Some(w.north), "North annex"))
        .await;
    let (st, j) = w
        .patch(
            "narrow",
            "org_unit",
            &annex,
            json!({ "name": "North annex (new)" }),
        )
        .await;
    assert_eq!(
        (st, j["name"].as_str()),
        (StatusCode::OK, Some("North annex (new)")),
        "{j}"
    );
    let (st, j) = w
        .patch(
            "manager",
            "org_unit",
            &w.north.to_string(),
            json!({ "name": "North" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // Moves: refused for every manager, wherever the new parent is.
    for (who, id, to) in [
        ("manager", annex.clone(), w.south),
        ("manager", w.south.to_string(), w.north),
        ("narrow", annex.clone(), w.north),
        ("manager", w.net.to_string(), w.north),
    ] {
        let (st, j) = w
            .patch(who, "org_unit", &id, json!({ "parent_id": to.to_string() }))
            .await;
        assert_eq!(
            (st, W::code(&j)),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Some("field.not_updatable")
            ),
            "{who} moves {id} under {to}: {j}"
        );
    }
    let (st, j) = w.get("manager", "org_unit", &annex).await;
    assert_eq!(
        j["parent_id"].as_str(),
        Some(w.north.to_string().as_str()),
        "{st} {j}"
    );
    // Renames outside the narrow manager's scope; by a coordinator (north, which they manage, and no other).
    let (st, j) = w
        .patch(
            "narrow",
            "org_unit",
            &w.south.to_string(),
            json!({ "name": "Mine now" }),
        )
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "narrow renames south: {j}");
    let (st, j) = w
        .patch(
            "coord",
            "org_unit",
            &w.north.to_string(),
            json!({ "name": "North site" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "A COORDINATOR NAMES THEIR SITE: {j}");
    let south = w.south.to_string();
    for who in ["coord", "remote_n", "remote"] {
        let body = json!({ "name": "Mine now" });
        let (st, j) = w.patch(who, "org_unit", &south, body).await;
        assert!(st.is_client_error(), "{who} RENAMES ANOTHER SITE: {st} {j}");
        let under = unit(Some(w.south), "Not here");
        let (st, j) = w.post(who, "org_unit", under).await;
        assert!(
            st.is_client_error(),
            "{who} ADDS A SITE BEYOND THEIR UNITS: {st} {j}"
        );
        let (st, j) = w.post(who, "org_unit", unit(None, "A root")).await;
        assert!(st.is_client_error(), "{who} ADDS A ROOT: {st} {j}");
    }
    for who in ["coord", "remote_n"] {
        let under = unit(Some(w.north), &format!("Annex of {who}"));
        let (st, j) = w.post(who, "org_unit", under).await;
        assert_eq!(
            st,
            StatusCode::CREATED,
            "A COORDINATOR ADDS A SITE: {who} {j}"
        );
    }
    for who in UNREACHED.iter().chain(["other"].iter()) {
        let (st, j) = w
            .patch(
                who,
                "org_unit",
                &w.north.to_string(),
                json!({ "name": "Mine now" }),
            )
            .await;
        // A parent sees the unit of their own parent membership (G41: their family's site by name), view only.
        let want = if *who == "parent" {
            StatusCode::FORBIDDEN
        } else {
            StatusCode::NOT_FOUND
        };
        assert_eq!(st, want, "{who} renames north: {j}");
    }
    let (_, j) = w.get("manager", "org_unit", &w.south.to_string()).await;
    assert_eq!(j["name"], "South site", "{j}");
}

/// D10: a second root is refused by the blueprint's rule even where a tenant's own policies would let a manager create
/// one (a root would leave every tenant-wide membership short of the new branch); the tenant-wide admin stays
/// tenant-wide after the units managers create.
#[tokio::test]
async fn a_new_root_is_refused_even_where_the_policies_allow_it() {
    let Some(w) = world().await else { return };
    let base = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packs/tutoring/access/policies.cedar"),
    )
    .unwrap();
    let open = format!(
        "{base}\n@id(\"test-open-unit-create\")\npermit (principal in Role::\"manager\", action == Action::\"create\", resource is OrgUnitRecord)\nwhen {{ resource.tenant == principal.tenant }};\n"
    );
    w.s.kernel
        .publish_policies(&w.ctx("admin"), &open)
        .await
        .expect("the tenant-wide admin publishes");
    // The positive case on the same policies: a unit under a parent.
    w.create("scopeless", "org_unit", unit(Some(w.south), "South annex"))
        .await;
    let (st, j) = w
        .post("manager", "org_unit", unit(None, "Second network"))
        .await;
    assert_eq!(
        (st, W::code(&j)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("org_unit.parent_required")
        ),
        "ROOT: a second root accepted: {j}"
    );
    // The admin still manages every unit: they publish again.
    w.s.kernel
        .publish_policies(&w.ctx("admin"), &base)
        .await
        .expect("still tenant-wide after the units managers created");
}

fn profile(unit: Uuid) -> J {
    json!({
        "org_unit_id": unit.to_string(),
        "category": "school",
        "code": "N-01",
        "registry_code": "R-123",
        "address_line1": "1 Main Street",
        "address_line2": "Building B",
        "postal_code": "75001",
        "city": "Paris",
        "region": "Île-de-France",
        "country": "France",
        "phone": "+33 1 00 00 00 00",
        "email": "office@example.test",
        "website": "https://school.example.test",
        "head_name": "A. Head",
        "head_title": "Head teacher",
        "head_email": "head@example.test",
        "head_phone": "+33 1 00 00 00 01",
        "opening_hours": "Mon-Fri 8:00-18:00",
        "access_notes": "Side gate, ask the caretaker",
        "public_transport": "Bus 21",
        "accessible": true,
        "parking": false,
        "capacity": 0,
        "rooms_count": 12,
        "pupils_count": 100000,
        "zone": "North",
        "priority_area": true,
        "equipment": "Projector",
        "agreement_signed_on": "2026-09-01",
        "agreement_ends_on": "2026-09-01",
        "notes": "Demo"
    })
}

/// D10: a site's profile and contacts are read by whoever sees the unit (managers and remote coordinators every
/// unit, a coordinator the units they manage) and by nobody else; only managers create and change them; the unit's
/// name is copied and follows a rename.
#[tokio::test]
async fn site_records_follow_the_unit_reach() {
    let Some(w) = world().await else { return };
    let north = w.create("manager", "site_profile", profile(w.north)).await;
    let mut south_body = profile(w.south);
    south_body["code"] = json!("S-01");
    let south = w.create("manager", "site_profile", south_body).await;
    let contact = w
        .create(
            "manager",
            "site_contact",
            json!({ "org_unit_id": w.north.to_string(), "name": "C. Caretaker", "job_title": "Caretaker", "email": "caretaker@example.test", "phone": "+33 1 00 00 00 02", "main": true }),
        )
        .await;
    let south_contact = w
        .create(
            "manager",
            "site_contact",
            json!({ "org_unit_id": w.south.to_string(), "name": "S. Secretary", "sort_order": 1 }),
        )
        .await;
    let (st, j) = w.get("manager", "site_profile", &north).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    for (k, v) in profile(w.north).as_object().unwrap() {
        assert_eq!(&j[k], v, "{k}: {j}");
    }
    assert_eq!(j["org_unit_label"], "North site", "{j}");
    // Writes first (so a write policy opened to everyone fails here, on its own message): nobody creates a
    // profile or a contact for a unit they see and do not manage.
    let annex = w
        .create("manager", "org_unit", unit(Some(w.north), "North annex"))
        .await;
    for who in NOT_KEEPERS {
        let (st, j) = w
            .post(who, "site_profile", json!({ "org_unit_id": annex }))
            .await;
        assert_eq!(
            st,
            StatusCode::FORBIDDEN,
            "WRITE: {who} creates a site_profile: {j}"
        );
    }
    for who in NOT_KEEPERS {
        let (st, j) = w
            .post(
                who,
                "site_contact",
                json!({ "org_unit_id": annex, "name": "Me" }),
            )
            .await;
        assert_eq!(
            st,
            StatusCode::FORBIDDEN,
            "WRITE: {who} creates a site_contact: {j}"
        );
    }
    // Readers by reach.
    for (who, entity, id, seen) in [
        ("remote", "site_profile", &north, true),
        ("remote", "site_profile", &south, true),
        ("coord", "site_profile", &north, true),
        ("coord", "site_profile", &south, false),
        ("remote", "site_contact", &contact, true),
        ("coord", "site_contact", &contact, true),
        ("coord", "site_contact", &south_contact, false),
        ("narrow", "site_profile", &south, false),
        ("narrow", "site_profile", &north, true),
        ("narrow", "site_contact", &south_contact, false),
        ("scopeless", "site_profile", &north, false),
    ] {
        let (st, j) = w.get(who, entity, id).await;
        let want = if seen {
            StatusCode::OK
        } else {
            StatusCode::NOT_FOUND
        };
        assert_eq!(st, want, "{who} reads {entity} {id}: {j}");
        assert_eq!(
            w.listed(who, entity).await.contains(id),
            seen,
            "{who} lists {entity}"
        );
    }
    for who in UNREACHED.iter().chain(["other"].iter()) {
        for (entity, id) in [("site_profile", &north), ("site_contact", &contact)] {
            let (st, j) = w.get(who, entity, id).await;
            assert_eq!(st, StatusCode::NOT_FOUND, "{who} reads {entity}: {j}");
            assert!(
                w.listed(who, entity).await.is_empty(),
                "{who} lists {entity}"
            );
            let (st, j) = w.patch(who, entity, id, json!({ "notes": "x" })).await;
            assert_eq!(st, StatusCode::NOT_FOUND, "{who} edits {entity}: {j}");
        }
    }
    // A hidden row answers like an unknown id on every read route: history (status and body), search, count (filtered
    // on its unit, grouped by unit) and export. Each reader below sees no row of that unit.
    let unknown = Uuid::new_v4().to_string();
    let mut hidden: Vec<(&str, &str, &String, Uuid, &str)> = vec![
        ("coord", "site_profile", &south, w.south, "S-01"),
        (
            "coord",
            "site_contact",
            &south_contact,
            w.south,
            "S. Secretary",
        ),
        ("narrow", "site_profile", &south, w.south, "S-01"),
        (
            "narrow",
            "site_contact",
            &south_contact,
            w.south,
            "S. Secretary",
        ),
        ("scopeless", "site_profile", &north, w.north, "N-01"),
        (
            "scopeless",
            "site_contact",
            &contact,
            w.north,
            "C. Caretaker",
        ),
    ];
    for who in UNREACHED.iter().chain(["other"].iter()) {
        hidden.push((who, "site_profile", &north, w.north, "N-01"));
        hidden.push((who, "site_contact", &contact, w.north, "C. Caretaker"));
    }
    for (who, entity, id, unit, term) in hidden {
        let (st_u, j_u) = w
            .call("GET", &format!("/v1/history/{entity}/{unknown}"), who, None)
            .await;
        let (st, j) = w
            .call("GET", &format!("/v1/history/{entity}/{id}"), who, None)
            .await;
        assert_eq!(
            st_u,
            StatusCode::NOT_FOUND,
            "{who} {entity} unknown history: {j_u}"
        );
        assert_eq!(
            (st, &j),
            (st_u, &j_u),
            "HIDDEN: {who} reads the history of {entity}"
        );
        // The search for the hidden row's own term answers exactly like a search for a term nothing holds.
        let q: String = term.replace(' ', "%20");
        let (st_u, j_u) = w
            .call(
                "GET",
                &format!("/v1/records/{entity}?q=Nothing%20holds%20this"),
                who,
                None,
            )
            .await;
        assert_eq!(st_u, StatusCode::OK, "{who} searches {entity}: {j_u}");
        let (st, j) = w
            .call("GET", &format!("/v1/records/{entity}?q={q}"), who, None)
            .await;
        assert_eq!(
            (st, &j),
            (st_u, &j_u),
            "HIDDEN: {who} finds {entity} by search"
        );
        let (st, j) = w
            .call(
                "GET",
                &format!("/v1/records/{entity}/count?f.org_unit_id={unit}"),
                who,
                None,
            )
            .await;
        assert_eq!(
            (st, &j["total"]),
            (StatusCode::OK, &json!(0)),
            "HIDDEN: {who} counts {entity} of a hidden unit: {j}"
        );
        let (st, j) = w
            .call(
                "GET",
                &format!("/v1/records/{entity}/count?by=org_unit_id"),
                who,
                None,
            )
            .await;
        // Grouped by unit (a reference, G-PCA2-9): only the reader's own rows are counted, so the hidden unit is
        // no category at all.
        assert_eq!(
            st,
            StatusCode::OK,
            "{who} groups {entity} by unit (a reference is groupable): {j}"
        );
        assert!(
            j["by"]["org_unit_id"]
                .get(unit.to_string().as_str())
                .is_none(),
            "HIDDEN: {who} groups {entity} by unit: {j}"
        );
        // The export answers 200 with the reader's own rows only: neither the hidden row's id nor its term.
        let (st, csv) = w
            .raw(&format!("/v1/records/{entity}/export.csv"), who)
            .await;
        assert_eq!(st, StatusCode::OK, "{who} exports {entity}: {csv}");
        assert!(
            !csv.contains(id.as_str()) && !csv.contains(term),
            "HIDDEN: {who} exports {entity}: {csv}"
        );
    }
    // The manager who sees every unit counts the north unit's profile under its id.
    let (st, j) = w
        .call(
            "GET",
            "/v1/records/site_profile/count?by=org_unit_id",
            "manager",
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert!(
        j["by"]["org_unit_id"][w.north.to_string()].as_i64() >= Some(1),
        "the manager counts the north unit: {j}"
    );
    // The same count, filtered on a unit the reader sees, does count it (the probes above compare with this).
    let (st, j) = w
        .call(
            "GET",
            &format!("/v1/records/site_profile/count?f.org_unit_id={}", w.north),
            "coord",
            None,
        )
        .await;
    assert_eq!((st, &j["total"]), (StatusCode::OK, &json!(1)), "{j}");
    // A code is unique in the agency, so the north manager who reuses the south profile's code learns that the code
    // is taken (409), but nothing about the row: not its id, its unit or its name.
    let (st, j) = w
        .post(
            "narrow",
            "site_profile",
            json!({ "org_unit_id": annex, "code": "S-01" }),
        )
        .await;
    assert_eq!(
        (st, W::code(&j)),
        (StatusCode::CONFLICT, Some("record.duplicate")),
        "{j}"
    );
    let body = j.to_string();
    for v in [south.as_str(), &w.south.to_string(), "South"] {
        assert!(
            !body.contains(v),
            "CODE: the duplicate names the hidden row ({v}): {body}"
        );
    }
    // Writes: managers only. A coordinator who sees the north profile may not change it.
    let (st, j) = w
        .patch(
            "manager",
            "site_profile",
            &north,
            json!({ "city": "Lyon", "capacity": 100000 }),
        )
        .await;
    assert_eq!(
        (st, j["city"].as_str()),
        (StatusCode::OK, Some("Lyon")),
        "{j}"
    );
    let (st, j) = w
        .patch(
            "manager",
            "site_contact",
            &contact,
            json!({ "phone": "+33 1 00 00 00 03" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // A manager writes only inside their manager scope: the north manager neither reads nor edits the south site's
    // records (404, like any record outside the reader's view) and creates none there (403).
    for (entity, id) in [("site_profile", &south), ("site_contact", &south_contact)] {
        let (st, j) = w.patch("narrow", entity, id, json!({ "notes": "x" })).await;
        assert_eq!(
            st,
            StatusCode::NOT_FOUND,
            "narrow edits south {entity}: {j}"
        );
    }
    let (st, j) = w
        .post(
            "narrow",
            "site_contact",
            json!({ "org_unit_id": w.south.to_string(), "name": "Mine" }),
        )
        .await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "narrow creates a south contact: {j}"
    );
    let (st, j) = w
        .patch(
            "narrow",
            "site_contact",
            &contact,
            json!({ "notes": "north" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "narrow edits a north contact: {j}");
    // So do the coordinators of north, on north only (access/grants.d/site.yaml); `remote` manages no unit.
    for (entity, id, beyond) in [
        ("site_profile", &north, &south),
        ("site_contact", &contact, &south_contact),
    ] {
        for who in ["coord", "remote_n"] {
            let (st, j) = w.patch(who, entity, id, json!({ "notes": "x" })).await;
            assert_eq!(
                st,
                StatusCode::OK,
                "A COORDINATOR'S SITE: {who} {entity}: {j}"
            );
            let (st, j) = w.patch(who, entity, beyond, json!({ "notes": "x" })).await;
            assert!(
                st.is_client_error(),
                "{who} CHANGED ANOTHER SITE: {entity} {st} {j}"
            );
        }
        let (st, j) = w.patch("remote", entity, id, json!({ "notes": "x" })).await;
        assert_eq!(
            (st, W::code(&j)),
            (StatusCode::FORBIDDEN, Some("access.forbidden")),
            "remote edits {entity}: {j}"
        );
    }
    // A minimal profile: every field but the unit is optional.
    let annex_profile = w
        .create("manager", "site_profile", json!({ "org_unit_id": annex }))
        .await;
    let (_, j) = w.get("coord", "site_profile", &annex_profile).await;
    assert_eq!(j["org_unit_label"], "North annex", "{j}");
    // The unit's name follows a rename (H8).
    let (st, j) = w
        .patch(
            "manager",
            "org_unit",
            &w.north.to_string(),
            json!({ "name": "North school" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (_, j) = w.get("coord", "site_profile", &north).await;
    assert_eq!(j["org_unit_label"], "North school", "{j}");
    let (_, j) = w.get("coord", "site_contact", &contact).await;
    assert_eq!(j["org_unit_label"], "North school", "{j}");
}

/// D10: one profile per unit, the unit fixed once created, an https website, an agreement that does not end before it
/// is signed (one day is a range), the declared bounds; another agency can neither read, write nor reference ours, and
/// reuses our codes.
#[tokio::test]
async fn profiles_hold_their_rules_and_stay_in_their_agency() {
    let Some(w) = world().await else { return };
    let north = w.create("manager", "site_profile", profile(w.north)).await;
    let (st, j) = w
        .post(
            "manager",
            "site_profile",
            json!({ "org_unit_id": w.north.to_string() }),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT, "a second profile for north: {j}");
    let (st, j) = w
        .patch(
            "manager",
            "site_profile",
            &north,
            json!({ "org_unit_id": w.south.to_string() }),
        )
        .await;
    assert_eq!(
        (st, W::code(&j)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("field.not_updatable")
        ),
        "{j}"
    );
    // Each case names itself, so a mutation is proved on its own case (tests/mutations.d/sites.yaml).
    for (body, code, wall) in [
        (
            json!({ "website": "http://school.example.test" }),
            "site_profile.website",
            "WEBSITE: plain http accepted",
        ),
        (
            json!({ "website": "javascript:alert(1)" }),
            "site_profile.website",
            "WEBSITE: a script address accepted",
        ),
        // A user part sends the browser to another host; `https:` without `//` is no https address.
        (
            json!({ "website": "https://school.example.test@evil.example.test/" }),
            "site_profile.website",
            "WEBSITE: a user part accepted",
        ),
        (
            json!({ "website": "https:x" }),
            "site_profile.website",
            "WEBSITE: https without // accepted",
        ),
        (
            json!({ "agreement_signed_on": "2026-09-02", "agreement_ends_on": "2026-09-01" }),
            "site_profile.agreement_dates",
            "AGREEMENT: an end before the signature accepted",
        ),
    ] {
        let (st, j) = w
            .patch("manager", "site_profile", &north, body.clone())
            .await;
        assert_eq!(
            (st, W::code(&j)),
            (StatusCode::UNPROCESSABLE_ENTITY, Some(code)),
            "{wall}: {body}: {j}"
        );
    }
    for body in [
        json!({ "capacity": 100001 }),
        json!({ "capacity": -1 }),
        json!({ "email": "not an address" }),
        json!({ "head_email": "a@b" }),
    ] {
        let (st, j) = w
            .patch("manager", "site_profile", &north, body.clone())
            .await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{body}: {j}");
    }
    let (st, j) = w
        .patch(
            "manager",
            "site_profile",
            &north,
            json!({ "website": null, "agreement_signed_on": null }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "clearing is allowed: {j}");
    // Another agency: references to our unit answer like an unknown unit; it reuses our code for its own site.
    for entity in ["site_profile", "site_contact"] {
        let mut ours = json!({ "org_unit_id": w.north.to_string(), "name": "X" });
        let mut unknown = json!({ "org_unit_id": Uuid::new_v4().to_string(), "name": "X" });
        if entity == "site_profile" {
            ours = json!({ "org_unit_id": w.north.to_string() });
            unknown = json!({ "org_unit_id": Uuid::new_v4().to_string() });
        }
        let (st_o, j_o) = w.post("other", entity, ours).await;
        let (st_u, j_u) = w.post("other", entity, unknown).await;
        assert_eq!(st_u, StatusCode::NOT_FOUND, "{j_u}");
        assert_eq!(
            (st_o, W::code(&j_o)),
            (st_u, W::code(&j_u)),
            "{entity}: our unit answers like an unknown one: {j_o}"
        );
        // And our own managers cannot reference the other agency's unit.
        let (st, j) = w
            .post(
                "manager",
                entity,
                json!({ "org_unit_id": w.other_root.to_string(), "name": "X" })
                    .as_object()
                    .unwrap()
                    .iter()
                    .filter(|(k, _)| entity == "site_contact" || *k != "name")
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect::<serde_json::Map<_, _>>()
                    .into(),
            )
            .await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{entity}: {j}");
    }
    let mut theirs = profile(w.other_root);
    theirs["code"] = json!("N-01");
    w.create("other", "site_profile", theirs).await;
}

/// G103: the school details on a site profile. Every one is optional, kept at its bounds, refused past them with the
/// field's exact code, cleared by null, and the marked ones filter the list.
#[tokio::test]
async fn school_details_keep_their_bounds_and_filter() {
    let Some(w) = world().await else { return };
    let mut body = json!({ "org_unit_id": w.north.to_string() });
    let details = json!({
        "school_type": "lower_secondary",
        "next_prospect_meeting": "2027-01-15",
        "target_volunteers": 1000,
        "target_pupils": 0,
        "target_service_volunteers": 12,
        "backdating_days": 365,
        "calendar_type": "ab",
        "renewal_next_year": true,
        "homework_scheme": false,
        "boarding": true,
        "involvement_level": 5,
        "relationship_quality": "average",
        "social_index": "103.5",
        "priority_neighbourhood": true
    });
    for (k, v) in details.as_object().unwrap() {
        body[k] = v.clone();
    }
    let north = w.create("manager", "site_profile", body).await;
    let (st, j) = w.get("manager", "site_profile", &north).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    for (k, v) in details.as_object().unwrap() {
        assert_eq!(&j[k], v, "{k} kept: {j}");
    }
    // A profile with none of them: every one is optional.
    let south = w
        .create(
            "manager",
            "site_profile",
            json!({ "org_unit_id": w.south.to_string(), "involvement_level": 1, "backdating_days": 0 }),
        )
        .await;
    let (_, j) = w.get("manager", "site_profile", &south).await;
    for k in [
        "school_type",
        "renewal_next_year",
        "boarding",
        "social_index",
        "priority_neighbourhood",
    ] {
        assert_eq!(j[k], J::Null, "{k} unset: {j}");
    }
    // Each case names itself, so a mutation is proved on its own case (tests/mutations.d/site-education.yaml).
    for (body, code, wall) in [
        (
            json!({ "school_type": "university" }),
            "field.not_an_option",
            "SCHOOL TYPE: an unknown type accepted",
        ),
        (
            json!({ "prospection_status": "partner" }),
            "field.not_updatable",
            "PROSPECTION: moved without a step",
        ),
        (
            json!({ "relationship_quality": "great" }),
            "field.not_an_option",
            "RELATIONSHIP: an unknown quality accepted",
        ),
        (
            json!({ "target_volunteers": 1001 }),
            "field.too_large",
            "TARGET: over 1000 volunteers accepted",
        ),
        (
            json!({ "target_pupils": -1 }),
            "field.too_small",
            "TARGET: a negative pupil target accepted",
        ),
        (
            json!({ "target_service_volunteers": 1001 }),
            "field.too_large",
            "TARGET: over 1000 service volunteers accepted",
        ),
        (
            json!({ "backdating_days": 366 }),
            "field.too_large",
            "BACKDATING: over 365 days accepted",
        ),
        (
            json!({ "backdating_days": -1 }),
            "field.too_small",
            "BACKDATING: negative days accepted",
        ),
        (
            json!({ "calendar_type": "monthly" }),
            "field.not_an_option",
            "CALENDAR: an unknown calendar accepted",
        ),
        (
            json!({ "involvement_level": 0 }),
            "field.too_small",
            "INVOLVEMENT: level 0 accepted",
        ),
        (
            json!({ "involvement_level": 6 }),
            "field.too_large",
            "INVOLVEMENT: level 6 accepted",
        ),
        (
            json!({ "boarding": "yes" }),
            "field.wrong_type",
            "BOARDING: a text accepted as yes or no",
        ),
        (
            json!({ "social_index": "300.1" }),
            "field.too_large",
            "SOCIAL INDEX: over 300 accepted",
        ),
        (
            json!({ "social_index": -1 }),
            "field.too_small",
            "SOCIAL INDEX: a negative index accepted",
        ),
        (
            json!({ "social_index": "99.95" }),
            "field.decimal_scale",
            "SOCIAL INDEX: two decimal places accepted",
        ),
        (
            json!({ "priority_neighbourhood": "yes" }),
            "field.wrong_type",
            "PRIORITY NEIGHBOURHOOD: a text accepted as yes or no",
        ),
        (
            json!({ "next_prospect_meeting": "soon" }),
            "field.wrong_type",
            "MEETING: a text accepted as a date",
        ),
    ] {
        let (st, j) = w
            .patch("manager", "site_profile", &north, body.clone())
            .await;
        assert_eq!(
            (st, W::code(&j)),
            (StatusCode::UNPROCESSABLE_ENTITY, Some(code)),
            "{wall}: {body}: {j}"
        );
    }
    // Null clears each of them.
    let cleared: serde_json::Map<String, J> = details
        .as_object()
        .unwrap()
        .keys()
        .map(|k| (k.clone(), J::Null))
        .collect();
    let (st, j) = w
        .patch(
            "manager",
            "site_profile",
            &north,
            J::Object(cleared.clone()),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "clearing is allowed: {j}");
    for k in cleared.keys() {
        assert_eq!(j[k], J::Null, "{k} cleared: {j}");
    }
    // The marked fields filter the list: each filter keeps the matching profile and drops the other.
    let (st, j) = w
        .patch(
            "manager",
            "site_profile",
            &north,
            json!({ "school_type": "primary", "renewal_next_year": true,
                    "involvement_level": 4, "relationship_quality": "good", "social_index": "88",
                    "priority_neighbourhood": false }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    for q in [
        "f.school_type=primary",
        "f.renewal_next_year=true",
        "f.involvement_level=4",
        "f.relationship_quality=good",
        "f.social_index=88",
        "f.priority_neighbourhood=false",
    ] {
        let (st, j) = w
            .call(
                "GET",
                &format!("/v1/records/site_profile?{q}"),
                "manager",
                None,
            )
            .await;
        assert_eq!(st, StatusCode::OK, "{q}: {j}");
        let ids: Vec<&str> = j["items"]
            .as_array()
            .unwrap_or_else(|| panic!("{q}: {j}"))
            .iter()
            .filter_map(|r| r["id"].as_str())
            .collect();
        assert_eq!(ids, vec![north.as_str()], "{q} keeps north only: {j}");
    }
}

/// G103: a site profile is active, suspended or closed. Managers of the profile's unit suspend, reactivate and close
/// it on both command routes; a coordinator who reads it is refused, a manager outside the unit's scope and a reader
/// who does not see it get the unknown id's answer. A suspended or closed profile refuses every change with
/// `lifecycle.read_only` and reads as before; closed is final.
#[tokio::test]
async fn site_profiles_suspend_reactivate_and_close() {
    let Some(w) = world().await else { return };
    let north = w
        .create(
            "manager",
            "site_profile",
            json!({ "org_unit_id": w.north.to_string() }),
        )
        .await;
    let south = w
        .create(
            "manager",
            "site_profile",
            json!({ "org_unit_id": w.south.to_string() }),
        )
        .await;
    let (_, j) = w.get("manager", "site_profile", &north).await;
    assert_eq!(j["status"], "active", "a new profile is active: {j}");
    let cmd = |route: &str, id: &str, name: &str| match route {
        "records" => format!("/v1/records/site_profile/{id}/{name}"),
        _ => format!("/v1/commands/site_profiles/{id}/{name}"),
    };
    let status = |j: &J| {
        let r = if j.get("record").is_some() {
            &j["record"]
        } else {
            j
        };
        r["status"].as_str().map(str::to_string)
    };
    // Who may not: a coordinator keeps north, and a remote one reads it, but neither closes it; the narrow manager (north
    // only) gets the unknown id's answer on south, and so do a tutor, a parent and another agency's manager on north.
    // Each command is tried where it is a valid transition (the state check comes first for a reader of the record,
    // who sees the state anyway): suspend and close on active north, reactivate once north is suspended.
    let unknown = Uuid::new_v4().to_string();
    macro_rules! refused {
        ($names:expr) => {
            for route in ["records", "commands"] {
                for name in $names {
                    let body = match name {
                        "prospection_step" => json!({ "inputs": { "step": "contacted" } }),
                        _ => json!({}),
                    };
                    for who in ["coord", "remote"] {
                        if (who, name) == ("coord", "prospection_step") {
                            continue;
                        }
                        let (st, j) = w
                            .call("POST", &cmd(route, &north, name), who, Some(body.clone()))
                            .await;
                        assert_eq!(
                            (st, W::code(&j)),
                            (StatusCode::FORBIDDEN, Some("access.forbidden")),
                            "LIFECYCLE WRITE: {who} runs {name} on {route}: {j}"
                        );
                    }
                    for (who, id) in [
                        ("narrow", &south),
                        ("tutor", &north),
                        ("parent", &north),
                        ("other", &north),
                    ] {
                        let (st_u, j_u) = w
                            .call("POST", &cmd(route, &unknown, name), who, Some(body.clone()))
                            .await;
                        let (st, j) = w
                            .call("POST", &cmd(route, id, name), who, Some(body.clone()))
                            .await;
                        assert_eq!(st_u, StatusCode::NOT_FOUND, "{who} {name} unknown: {j_u}");
                        assert_eq!(
                            (st, &j),
                            (st_u, &j_u),
                            "LIFECYCLE SCOPE: {who} runs {name} on {route} outside their reach: {j}"
                        );
                    }
                }
            }
        };
    }
    refused!(["suspend", "close", "prospection_step"]);
    let (_, j) = w.get("manager", "site_profile", &north).await;
    assert_eq!(
        status(&j).as_deref(),
        Some("active"),
        "nothing changed: {j}"
    );

    // Suspend (records route): read-only, reads unchanged.
    let (st, j) = w
        .call(
            "POST",
            &cmd("records", &north, "suspend"),
            "narrow",
            Some(json!({})),
        )
        .await;
    assert_eq!(
        (st, status(&j).as_deref()),
        (StatusCode::OK, Some("suspended")),
        "{j}"
    );
    let (st, j) = w
        .patch("manager", "site_profile", &north, json!({ "city": "Lyon" }))
        .await;
    assert_eq!(
        (st, W::code(&j)),
        (StatusCode::CONFLICT, Some("lifecycle.read_only")),
        "READ ONLY: a suspended profile changed: {j}"
    );
    refused!(["reactivate"]);
    for who in ["manager", "coord", "remote"] {
        let (st, j) = w.get(who, "site_profile", &north).await;
        assert_eq!(
            (st, status(&j).as_deref()),
            (StatusCode::OK, Some("suspended")),
            "{who} still reads a suspended profile: {j}"
        );
    }
    // Suspending again is no transition.
    let (st, j) = w
        .call(
            "POST",
            &cmd("records", &north, "suspend"),
            "manager",
            Some(json!({})),
        )
        .await;
    assert_eq!(
        (st, W::code(&j)),
        (
            StatusCode::CONFLICT,
            Some("lifecycle.transition_not_allowed")
        ),
        "SUSPENDED: suspend runs on a suspended profile: {j}"
    );
    // Reactivate (commands route): writable again.
    let (st, j) = w
        .call(
            "POST",
            &cmd("commands", &north, "reactivate"),
            "manager",
            Some(json!({})),
        )
        .await;
    assert_eq!(
        (st, status(&j).as_deref()),
        (StatusCode::OK, Some("active")),
        "{j}"
    );
    let (st, j) = w
        .patch("manager", "site_profile", &north, json!({ "city": "Lyon" }))
        .await;
    assert_eq!(st, StatusCode::OK, "an active profile changes again: {j}");
    // Close from active (north) and from suspended (south): final.
    let (st, j) = w
        .call(
            "POST",
            &cmd("records", &north, "close"),
            "manager",
            Some(json!({})),
        )
        .await;
    assert_eq!(
        (st, status(&j).as_deref()),
        (StatusCode::OK, Some("closed")),
        "{j}"
    );
    let (st, j) = w
        .call(
            "POST",
            &cmd("records", &south, "suspend"),
            "manager",
            Some(json!({})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = w
        .call(
            "POST",
            &cmd("commands", &south, "close"),
            "manager",
            Some(json!({})),
        )
        .await;
    assert_eq!(
        (st, status(&j).as_deref()),
        (StatusCode::OK, Some("closed")),
        "CLOSE: a suspended profile does not close: {j}"
    );
    for id in [&north, &south] {
        let (st, j) = w
            .patch("manager", "site_profile", id, json!({ "city": "Nice" }))
            .await;
        assert_eq!(
            (st, W::code(&j)),
            (StatusCode::CONFLICT, Some("lifecycle.read_only")),
            "READ ONLY: a closed profile changed: {j}"
        );
        for name in ["reactivate", "suspend", "close"] {
            let (st, j) = w
                .call(
                    "POST",
                    &cmd("records", id, name),
                    "manager",
                    Some(json!({})),
                )
                .await;
            assert_eq!(
                (st, W::code(&j)),
                (
                    StatusCode::CONFLICT,
                    Some("lifecycle.transition_not_allowed")
                ),
                "CLOSED: {name} leaves a closed profile: {j}"
            );
        }
        let (st, j) = w.get("coord", "site_profile", &north).await;
        assert_eq!(st, StatusCode::OK, "a closed profile reads as before: {j}");
    }
    // The list filters by state.
    let (st, j) = w
        .call(
            "GET",
            "/v1/records/site_profile?f.status=closed",
            "manager",
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(j["items"].as_array().map(Vec::len), Some(2), "{j}");
}

/// Blanket readers: the timer principal reads every record of its own agency by design (`system-timer-read`; site
/// records are agency data, not private rows), and nothing of another agency: another agency's timer lists none of
/// our profiles or contacts, and neither lists nor reads one by id.
#[tokio::test]
async fn the_timer_reads_site_records_of_its_own_agency_only() {
    let Some(w) = world().await else { return };
    let profile_id = w.create("manager", "site_profile", profile(w.north)).await;
    let contact_id = w
        .create(
            "manager",
            "site_contact",
            json!({ "org_unit_id": w.north.to_string(), "name": "C. Caretaker" }),
        )
        .await;
    let other_tenant = w.other_tenant();
    let ours = RequestCtx::system(w.tenant, Cause::Timer);
    let theirs = RequestCtx::system(other_tenant, Cause::Timer);
    for (table, id) in [
        ("site_profiles", &profile_id),
        ("site_contacts", &contact_id),
    ] {
        let seen =
            w.s.kernel
                .list(&ours, table, ListQuery::default())
                .await
                .expect("own timer");
        assert_eq!(seen.len(), 1, "our timer lists {table}");
        let seen =
            w.s.kernel
                .list(&theirs, table, ListQuery::default())
                .await
                .unwrap_or_default();
        assert!(
            seen.is_empty(),
            "another agency's timer lists {table}: {seen:?}"
        );
        let got =
            w.s.kernel
                .get(&theirs, table, kernel_api::RecordId(id.parse().unwrap()))
                .await;
        assert!(
            got.is_err(),
            "another agency's timer reads {table} {id}: {got:?}"
        );
    }
    let _ = &w.db;
}

/// One-step school create (`create.with`): a manager creates a unit and its site profile in one write; the profile
/// is linked to the new unit by the kernel. A refusal of either write keeps neither (a profile rule, a chosen link,
/// a chosen id), and a writer refused the unit (a coordinator, a manager outside the parent's scope, another agency)
/// gets the same answer as for the unit alone.
#[tokio::test]
async fn a_unit_and_its_profile_are_created_in_one_step_or_not_at_all() {
    let Some(w) = world().await else { return };
    let (_, meta) = w.call("GET", "/v1/meta/org_unit", "manager", None).await;
    assert_eq!(
        meta["create_with"],
        json!([{ "entity": "site_profile", "by": "org_unit_id" }]),
        "one step: the meta names the child and its link"
    );
    let with = |parent: Uuid, name: &str, p: J| {
        let mut b = unit(Some(parent), name);
        b["site_profile"] = p;
        b
    };
    let (st, j) = w
        .post(
            "manager",
            "org_unit",
            with(
                w.north,
                "North annex",
                json!({ "city": "Lyon", "rooms_count": 9 }),
            ),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "one step: {j}");
    let id = j["id"].as_str().unwrap().to_string();
    assert_eq!(
        (
            &j["site_profile"]["org_unit_id"],
            &j["site_profile"]["city"]
        ),
        (&json!(id), &json!("Lyon")),
        "one step: the profile is the new unit's: {j}"
    );
    let pid = j["site_profile"]["id"].as_str().unwrap().to_string();
    assert!(
        w.listed("manager", "site_profile").await.contains(&pid),
        "one step: the profile is kept"
    );
    let units = w.listed("manager", "org_unit").await.len();
    let profiles = w.listed("manager", "site_profile").await.len();
    // A profile rule refuses: neither is kept, and the refusal names the profile's write.
    let (st, j) = w
        .post(
            "manager",
            "org_unit",
            with(
                w.north,
                "Refused",
                json!({ "website": "http://x.example.test" }),
            ),
        )
        .await;
    assert_eq!(
        (st, W::code(&j)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("site_profile.website")
        ),
        "one step: the profile's rule answers: {j}"
    );
    assert_eq!(
        units_and_profiles(&w).await,
        (units, profiles),
        "one step: a refused profile keeps no unit"
    );
    assert_eq!(j["params"]["write"], json!(1), "the profile's write: {j}");
    // The client never names the link nor an id.
    for (p, field) in [
        (
            json!({ "org_unit_id": w.south.to_string() }),
            "site_profile.org_unit_id",
        ),
        (
            json!({ "id": Uuid::new_v4().to_string() }),
            "site_profile.id",
        ),
    ] {
        let (st, j) = w
            .post("manager", "org_unit", with(w.north, "Chosen", p))
            .await;
        assert_eq!(
            (st, W::code(&j), j["params"]["field"].as_str()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Some("field.not_creatable"),
                Some(field)
            ),
            "one step: a chosen link or id is refused: {j}"
        );
    }
    // Nor the unit's own id when it carries a profile.
    let mut b = with(w.north, "Chosen", json!({ "city": "Lyon" }));
    b["id"] = json!(Uuid::new_v4().to_string());
    let (st, j) = w.post("manager", "org_unit", b).await;
    assert_eq!(
        (st, W::code(&j), j["params"]["field"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("field.not_creatable"),
            Some("id")
        ),
        "one step: a chosen unit id is refused with its profile: {j}"
    );
    assert_eq!(
        units_and_profiles(&w).await,
        (units, profiles),
        "one step: nothing kept"
    );
    // Refused the unit: the same answer as without the profile, and nothing kept.
    for (who, parent) in [("remote", w.north), ("narrow", w.south), ("other", w.north)] {
        let alone = w.post(who, "org_unit", unit(Some(parent), "Alone")).await;
        let both = w
            .post(
                who,
                "org_unit",
                with(parent, "Alone", json!({ "city": "Lyon" })),
            )
            .await;
        assert_eq!(
            (both.0, W::code(&both.1)),
            (alone.0, W::code(&alone.1)),
            "one step: {who} gets the unit's own answer: {both:?} against {alone:?}"
        );
        assert_ne!(both.0, StatusCode::CREATED, "{who} may not create here");
    }
    assert_eq!(
        units_and_profiles(&w).await,
        (units, profiles),
        "one step: nothing kept for a refused writer"
    );
}

/// How many units and site profiles a manager lists: what a refused one-step create must leave unchanged.
async fn units_and_profiles(w: &W) -> (usize, usize) {
    (
        w.listed("manager", "org_unit").await.len(),
        w.listed("manager", "site_profile").await.len(),
    )
}

/// G-PCW-24: the schools list's metadata names the operators of its looked-up fields (the school sheet's city,
/// category, priority area, region), the ones the list answers and the generated operator table lists: the meta and
/// the table the compiler reads are one rule.
#[tokio::test]
async fn the_meta_names_the_operators_of_looked_up_fields() {
    let Some(w) = world().await else { return };
    let (st, meta) = w.call("GET", "/v1/meta/org_unit", "manager", None).await;
    assert_eq!(st, StatusCode::OK, "{meta}");
    let ops = &meta["list"]["operators"];
    for f in [
        "site_city",
        "site_category",
        "site_priority_area",
        "site_region",
    ] {
        assert!(
            ops[f].as_array().is_some_and(|o| !o.is_empty()),
            "META OPS: no operators for the looked-up {f}: {ops}"
        );
    }
    let generated: J = serde_json::from_str(
        &std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../packs/tutoring/generated/filter-operators.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        ops, &generated["org_unit"],
        "META OPS: the meta and the generated table differ"
    );
}

/// ADR 039 decision 7: a filter offers what a list looks up (a school's city, from its sheet), as this reader is shown
/// it: a sheet they do not read gives no value and no count. A looked-up code is worded by the metadata, not searched.
#[tokio::test]
async fn a_filter_offers_what_a_list_looks_up() {
    let Some(w) = world().await else { return };
    for (site, city) in [(w.north, "Lyon"), (w.south, "Lille")] {
        let body = json!({ "org_unit_id": site.to_string(), "city": city });
        w.create("manager", "site_profile", body).await;
    }
    let ask = async |who: &str, q: &str| {
        let path = format!("/v1/records/org_unit/values?field=site_city{q}");
        let (st, j) = w.call("GET", &path, who, None).await;
        assert_eq!(st, StatusCode::OK, "{who} {q}: {j}");
        let all = j["values"].as_array().unwrap().iter();
        all.map(|v| {
            (
                v["value"].as_str().unwrap().to_string(),
                v["count"].as_i64().unwrap(),
            )
        })
        .collect::<Vec<_>>()
    };
    let (lyon, lille) = (("Lyon".to_string(), 1), ("Lille".to_string(), 1));
    assert_eq!(ask("manager", "").await, [lille.clone(), lyon.clone()]);
    assert_eq!(
        ask("manager", "&find=yon").await,
        std::slice::from_ref(&lyon),
        "FOUND"
    );
    assert_eq!(
        ask("coord", "").await,
        [lyon],
        "A SHEET OUT OF REACH IS OFFERED"
    );
    // A pupil reads their own school by its name alone: its sheet is refused, not read as empty.
    let path = "/v1/records/org_unit/values?field=site_city";
    let (st, j) = w.call("GET", path, "child", None).await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("list.summary_only")
        ),
        "A SHEET NOBODY SHOWED THEM: {j}"
    );
    // A parent reads theirs, and no sheet of it.
    assert_eq!(ask("parent", "").await, [], "A SHEET OFFERED TO A PARENT");
    let (_, j) = w
        .call(
            "GET",
            "/v1/records/org_unit/values?field=site_rooms",
            "manager",
            None,
        )
        .await;
    assert_eq!(j["code"], "list.not_filterable", "A NUMBER IS OFFERED: {j}");

    let path = "/v1/records/participation/values?field=occurrence_mode";
    let (st, j) = w.call("GET", path, "manager", None).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (_, j) = w
        .call("GET", &format!("{path}&find=rem"), "manager", None)
        .await;
    assert_eq!(
        j["code"], "filter.not_searchable",
        "A CODE IS SEARCHED: {j}"
    );
    let (_, meta) = w
        .call("GET", "/v1/meta/participation", "manager", None)
        .await;
    let of = |f: &str| {
        let all = meta["read_model"].as_array().unwrap().iter();
        let c = all.clone().find(|c| c["name"] == f).unwrap();
        c["options"].as_array().unwrap().clone()
    };
    for (f, v) in [("occurrence_mode", "remote"), ("occurrence_status", "done")] {
        let o = of(f).into_iter().find(|o| o["value"] == v).unwrap();
        let word = o["label"].as_str().unwrap();
        assert!(
            !word.is_empty() && !word.contains('.'),
            "NO WORDS for {f}: {o}"
        );
    }
    assert!(
        of("occurrence_label").is_empty(),
        "a display has no closed list"
    );
}

/// A site's department is read from its postal code (blueprint `coded`, k-school-core): Corsica in two halves, three
/// digits overseas, a zero a spreadsheet dropped. Another code is refused, and a number that says nothing gives none.
#[tokio::test]
async fn a_sites_department_is_read_from_its_postal_code() {
    let Some(w) = world().await else { return };
    let body =
        json!({ "org_unit_id": w.north.to_string(), "postal_code": "75011", "department": "93" });
    let (st, j) = w
        .call("POST", "/v1/records/site_profile", "manager", Some(body))
        .await;
    assert_eq!(
        st,
        StatusCode::UNPROCESSABLE_ENTITY,
        "ANOTHER CODE KEPT: {j}"
    );
    assert_eq!(j["code"], "site_profile.department_mismatch", "{j}");
    let body = json!({ "org_unit_id": w.north.to_string(), "postal_code": "75011" });
    let id = w.create("manager", "site_profile", body).await;
    let put = async |mut body: J| {
        let (_, j) = w.get("manager", "site_profile", &id).await;
        body["version"] = j["version"].clone();
        let path = format!("/v1/records/site_profile/{id}");
        w.call("PATCH", &path, "manager", Some(body)).await
    };
    let now = async || w.get("manager", "site_profile", &id).await.1["department"].clone();
    assert_eq!(now().await, "75", "A NEW SITE'S DEPARTMENT");
    for (number, code) in [
        ("1000", json!("01")),
        ("69 003", json!("69")),
        ("20090", json!("2A")),
        ("20200", json!("2B")),
        ("97100", json!("971")),
        ("97133", json!("977")),
        ("97150", json!("978")),
        ("98800", json!("988")),
        // Nobody's: the code the last number gave goes with it.
        ("20700", J::Null),
        ("33000", json!("33")),
        ("NW1 6XE", J::Null),
    ] {
        let (st, j) = put(json!({ "postal_code": number })).await;
        assert_eq!(st, StatusCode::OK, "{number}: {j}");
        assert_eq!(now().await, code, "THE DEPARTMENT OF {number}");
    }
}

/// Beside the number a code is typed only where the number says nothing: a code the table reads is never another, goes
/// with its country, and an agency that uses no table types it. (A world of its own: one person's writes are limited.)
#[tokio::test]
async fn a_department_is_typed_only_where_the_postal_code_says_nothing() {
    let Some(w) = world().await else { return };
    let body = json!({ "org_unit_id": w.north.to_string(), "postal_code": "NW1 6XE" });
    let id = w.create("manager", "site_profile", body).await;
    let put = async |mut body: J| {
        let (_, j) = w.get("manager", "site_profile", &id).await;
        body["version"] = j["version"].clone();
        let path = format!("/v1/records/site_profile/{id}");
        w.call("PATCH", &path, "manager", Some(body)).await
    };
    let now = async || w.get("manager", "site_profile", &id).await.1["department"].clone();
    assert_eq!(now().await, J::Null);
    // A number that says nothing leaves it to be typed, and typed it stays.
    let (st, j) = put(json!({ "department": "Camden" })).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, _) = put(json!({ "city": "London" })).await;
    assert_eq!(
        (st, now().await),
        (StatusCode::OK, json!("Camden")),
        "TYPED BY HAND"
    );
    let (st, _) = put(json!({ "postal_code": "NW1 6XF" })).await;
    assert_eq!(
        (st, now().await),
        (StatusCode::OK, json!("Camden")),
        "A TYPED CODE LOST"
    );
    // A form sends back the code it read beside the new number.
    let (st, j) = put(json!({ "postal_code": "13001", "department": "Camden" })).await;
    assert_eq!(
        (st, now().await),
        (StatusCode::OK, json!("13")),
        "A FORM SENT BACK: {j}"
    );
    let (st, j) = put(json!({ "department": "75" })).await;
    assert_eq!(
        st,
        StatusCode::UNPROCESSABLE_ENTITY,
        "A CODE CHANGED ALONE: {j}"
    );
    assert_eq!(j["params"]["expected"], "13", "THE CODE EXPECTED: {j}");
    let (st, _) = put(json!({ "department": null })).await;
    assert_eq!(
        (st, now().await),
        (StatusCode::OK, json!("13")),
        "THE CODE TAKEN OUT"
    );
    // Five digits in another country are another country's.
    let (st, _) = put(json!({ "country": "Italy" })).await;
    assert_eq!(
        (st, now().await),
        (StatusCode::OK, J::Null),
        "ANOTHER COUNTRY'S NUMBER"
    );
    for (country, code) in [
        ("france", json!("13")),
        ("Italy", J::Null),
        (" FRANCE ", json!("13")),
    ] {
        let (_, _) = put(json!({ "country": country })).await;
        assert_eq!(now().await, code, "IN {country}");
    }
    // The list filters on it.
    let q = "/v1/records/site_profile?f.department=";
    for (code, n) in [("13", 1), ("75", 0)] {
        let (_, j) = w.call("GET", &format!("{q}{code}"), "manager", None).await;
        assert_eq!(j["items"].as_array().map(Vec::len), Some(n), "{code}: {j}");
    }
    // An agency that uses no table types it.
    w.s.kernel
        .set_tenant_setting(&w.ctx("admin"), "site.department_table", json!("none"))
        .await
        .unwrap();
    let (st, j) = put(json!({ "postal_code": "69001", "department": "North" })).await;
    assert_eq!(
        (st, now().await),
        (StatusCode::OK, json!("North")),
        "NO TABLE: {j}"
    );
}

/// A site saved before its agency used the table: turning it on changes nothing until its address is sent again.
#[tokio::test]
async fn an_older_site_takes_its_department_when_its_address_is_sent() {
    let Some(w) = world().await else { return };
    let table = async |v: &str| {
        let (ctx, key) = (w.ctx("admin"), "site.department_table");
        let set = w.s.kernel.set_tenant_setting(&ctx, key, json!(v)).await;
        set.unwrap();
    };
    table("none").await;
    let body = json!({ "org_unit_id": w.north.to_string(), "postal_code": "69001" });
    let id = w.create("manager", "site_profile", body).await;
    table("fr_departments").await;
    let put = async |body: J| w.patch("manager", "site_profile", &id, body).await;
    let now = async || w.get("manager", "site_profile", &id).await.1["department"].clone();
    let (_, _) = put(json!({ "city": "Lyon" })).await;
    assert_eq!(now().await, J::Null, "ANOTHER FIELD ALONE");
    let (_, _) = put(json!({ "postal_code": "69001", "city": "Lyon" })).await;
    assert_eq!(now().await, "69", "AN OLD SITE'S ADDRESS SENT BACK");
    // However its letter is typed, the code is kept as the table writes it.
    let (st, j) = put(json!({ "postal_code": "20090", "department": "2a" })).await;
    assert_eq!(
        (st, now().await),
        (StatusCode::OK, json!("2A")),
        "THE SAME CODE: {j}"
    );
    let (st, j) = put(json!({ "postal_code": "20090", "department": " 2a " })).await;
    assert_eq!(
        (st, now().await),
        (StatusCode::OK, json!("2A")),
        "SPACES AROUND THE CODE: {j}"
    );
}

/// k-school-core: prospection goes by the steps the agency allows. A new profile starts at the first, the dates keep
/// the first time, and a stage nothing leaves is final.
#[tokio::test]
async fn prospection_goes_by_the_agencys_steps() {
    let Some(w) = world().await else { return };
    let new = async |unit: Uuid| {
        let body = json!({ "org_unit_id": unit.to_string() });
        w.create("manager", "site_profile", body).await
    };
    let step = async |id: &str, who: &str, to: &str| {
        let path = format!("/v1/records/site_profile/{id}/prospection_step");
        w.call(
            "POST",
            &path,
            who,
            Some(json!({ "inputs": { "step": to } })),
        )
        .await
    };
    let get = async |id: &str| w.get("manager", "site_profile", id).await.1;
    let north = new(w.north).await;
    let j = get(&north).await;
    assert_eq!(j["prospection_status"], "none", "WHERE A SITE STARTS: {j}");
    let refused = (
        StatusCode::CONFLICT,
        Some("site_profile.prospection_move".to_string()),
    );
    let answer = |(st, j): (StatusCode, J)| (st, W::code(&j).map(str::to_string));
    let moved = (StatusCode::OK, None);
    // The staff who only read it run no step.
    assert_eq!(
        step(&north, "remote", "contacted").await.0,
        StatusCode::FORBIDDEN
    );
    let (st, j) = step(&north, "manager", "won").await;
    assert_eq!(
        (st, W::code(&j)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("field.not_an_option")
        ),
        "AN UNKNOWN STEP: {j}"
    );
    assert_eq!(
        j["params"]["field"], "step",
        "AN UNKNOWN STEP, SAID OF THE INPUT: {j}"
    );
    assert_eq!(answer(step(&north, "manager", "contacted").await), moved);
    // The talks began 1,500 days and an hour ago: a long year is inside.
    let began = "UPDATE site_profiles SET prospection_started_at = prospection_started_at - interval '36001 hours'";
    w.db.exec(began).await;
    let started = get(&north).await["prospection_started_at"].clone();
    assert!(started.is_string(), "WHEN THE TALKS BEGAN: {started}");
    for (to, want) in [
        ("none", &refused),
        ("contacted", &refused),
        ("declined", &moved),
        ("contacted", &refused),
        ("partner", &moved),
    ] {
        let was = get(&north).await["prospection_status"].clone();
        let got = answer(step(&north, "manager", to).await);
        assert_eq!(&got, want, "STEP {was} TO {to}");
    }
    let j = get(&north).await;
    assert_eq!(j["prospection_started_at"], started, "THE FIRST TALKS: {j}");
    assert!(j["partner_at"].is_string(), "PARTNER SINCE: {j}");
    assert_eq!(j["opening_delay_days"], 1500, "DAYS TO OPEN: {j}");
    for to in ["none", "contacted", "meeting_planned", "declined"] {
        let got = answer(step(&north, "manager", to).await);
        assert_eq!(got, refused, "A FINAL STAGE LEFT FOR {to}");
    }
    // The list filters on it, and each step is a line of the history.
    for (q, n) in [("partner", 1), ("contacted", 0)] {
        let path = format!("/v1/records/site_profile?f.prospection_status={q}");
        let (_, j) = w.call("GET", &path, "manager", None).await;
        assert_eq!(j["items"].as_array().map(Vec::len), Some(n), "{q}: {j}");
    }
    let path = format!("/v1/history/site_profile/{north}");
    let (_, h) = w.raw(&path, "manager").await;
    assert_eq!(
        h.matches("\"prospection_step\"").count(),
        3,
        "THE HISTORY: {h}"
    );
    // Won at once: no talks, so no days to count. A profile from before the steps is one not started.
    let south = new(w.south).await;
    w.db.exec("UPDATE site_profiles SET prospection_status = NULL WHERE partner_at IS NULL")
        .await;
    let got = answer(step(&south, "manager", "partner").await);
    assert_eq!(got, moved, "FROM BEFORE THE STEPS");
    let j = get(&south).await;
    assert_eq!(
        (&j["prospection_started_at"], &j["opening_delay_days"]),
        (&J::Null, &J::Null),
        "WON AT ONCE: {j}"
    );
    // The figure averages the days of the sites that have some, and says how many they are (k-metrics-domain).
    let path = "/v1/metrics/site_profile/days_to_open";
    let (st, j) = w.call("GET", path, "manager", None).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let days = j["value"].as_str().and_then(|v| v.parse::<f64>().ok());
    assert_eq!(days, Some(1500.0), "THE AVERAGE DELAY: {j}");
    assert_eq!(j["whole"], json!(1), "OF HOW MANY SITES: {j}");
    // A route value not set yet reads nothing.
    let (st, j) = w
        .call("GET", &format!("{path}?f.org_unit_id="), "manager", None)
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        (&j["value"], &j["whole"]),
        (&J::Null, &json!(0)),
        "OF NO SITE: {j}"
    );
    // The agency's own steps: a partner may be lost, and back again without a new date.
    let moves = json!([
        "partner:declined",
        "declined:partner",
        "partner:contacted",
        "contacted:partner"
    ]);
    w.s.kernel
        .set_tenant_setting(&w.ctx("admin"), "site.prospection_moves", moves)
        .await
        .unwrap();
    // Ten days on, so a date taken again would show.
    let ago = "UPDATE site_profiles SET prospection_started_at = prospection_started_at - interval '10 days', \
               partner_at = partner_at - interval '10 days'";
    w.db.exec(ago).await;
    let j = get(&north).await;
    let (started, since) = (j["prospection_started_at"].clone(), j["partner_at"].clone());
    for to in ["declined", "partner", "contacted", "partner"] {
        let got = answer(step(&north, "manager", to).await);
        assert_eq!(got, moved, "THE AGENCY'S OWN STEP: {to}");
    }
    let j = get(&north).await;
    assert_eq!(
        j["prospection_started_at"], started,
        "TALKS BEGUN AGAIN: {j}"
    );
    assert_eq!(j["partner_at"], since, "THE FIRST PARTNERSHIP: {j}");
    assert_eq!(j["opening_delay_days"], 1500, "THE DAYS IT TOOK: {j}");
}

/// The talks are dated when they begin: not for a site whose talks are older than the dates, nor for one that never
/// had any, and a meeting planned at once begins them too.
#[tokio::test]
async fn the_talks_are_dated_when_they_begin() {
    let Some(w) = world().await else { return };
    let body = json!({ "org_unit_id": w.south.to_string() });
    let id = w.create("manager", "site_profile", body).await;
    for (from, steps, dated, what) in [
        (
            "contacted",
            &["meeting_planned", "partner"][..],
            false,
            "TALKS FROM BEFORE THE DATES",
        ),
        ("none", &["declined", "partner"], false, "NO TALKS"),
        (
            "none",
            &["meeting_planned", "partner"],
            true,
            "A MEETING BEGINS THE TALKS",
        ),
    ] {
        w.db.exec(&format!(
            "UPDATE site_profiles SET prospection_status = '{from}', partner_at = NULL"
        ))
        .await;
        for to in steps {
            let path = format!("/v1/records/site_profile/{id}/prospection_step");
            let body = json!({ "inputs": { "step": to } });
            let (st, j) = w.call("POST", &path, "manager", Some(body)).await;
            assert_eq!(st, StatusCode::OK, "{from} TO {to}: {j}");
        }
        let (_, j) = w.get("manager", "site_profile", &id).await;
        assert!(j["partner_at"].is_string(), "ITS PARTNERSHIP: {j}");
        assert_eq!(
            (
                j["prospection_started_at"].is_string(),
                j["opening_delay_days"].as_i64()
            ),
            (dated, dated.then_some(0)),
            "{what}: {j}"
        );
    }
}

/// k-offline-queue: a one-step create sent again with its replay key answers the unit and its profile it made first
/// (200) and makes neither again; the same key with the same unit and another profile is refused, never answered
/// as the first create with the new profile dropped.
#[tokio::test]
async fn a_unit_and_its_profile_sent_again_with_their_key_are_made_once() {
    let Some(w) = world().await else { return };
    let with = |city: &str| {
        let mut b = unit(Some(w.north), "North annex");
        b["site_profile"] = json!({ "city": city, "rooms_count": 9 });
        b
    };
    let path = "/v1/records/org_unit";
    let (st, first) = w
        .keyed("POST", path, "manager", Some("unit-1"), Some(with("Lyon")))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{first}");
    let profiles = w.listed("manager", "site_profile").await.len();
    let (st, again) = w
        .keyed("POST", path, "manager", Some("unit-1"), Some(with("Lyon")))
        .await;
    assert_eq!(
        (st, &again["id"], &again["site_profile"]["id"]),
        (StatusCode::OK, &first["id"], &first["site_profile"]["id"]),
        "OFFLINE: A RESENT ONE-STEP CREATE IS NOT ITS FIRST: {again}"
    );
    let (st, j) = w
        .keyed("POST", path, "manager", Some("unit-1"), Some(with("Nice")))
        .await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("command.replay_mismatch")
        ),
        "OFFLINE: ANOTHER PROFILE UNDER ONE KEY: {j}"
    );
    assert_eq!(
        w.listed("manager", "site_profile").await.len(),
        profiles,
        "a replay or a refused key makes no profile"
    );
    // A manager of the north site only makes a unit and its profile there; the profile then moves to the south site
    // (seeded as the database owner: no route moves it), out of their view. They still see the unit, but their replay
    // is `record.not_found`: never the profile's stored copy.
    let (st, mine) = w
        .keyed("POST", path, "narrow", Some("unit-2"), Some(with("Lyon")))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{mine}");
    w.db.exec(&format!(
        "UPDATE site_profiles SET org_unit_id = '{}' WHERE tenant_id = '{}' AND id = '{}'",
        w.south,
        w.tenant.0,
        mine["site_profile"]["id"].as_str().unwrap()
    ))
    .await;
    let (st, j) = w
        .keyed("POST", path, "narrow", Some("unit-2"), Some(with("Lyon")))
        .await;
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::NOT_FOUND, &json!("record.not_found")),
        "OFFLINE: A REPLAYED CHILD IS ANSWERED OUT OF VIEW: {j}"
    );
}

/// A picker of schools asks the units' list for a name, a department and, for those that take people, the last stage;
/// each reader finds only the units they see, and nothing of a profile hidden from them.
#[tokio::test]
async fn schools_are_picked_by_name_department_and_stage() {
    let Some(w) = world().await else { return };
    for (unit, postal_code) in [(w.north, "75011"), (w.south, "69001")] {
        let body = json!({ "org_unit_id": unit.to_string(), "postal_code": postal_code });
        w.create("manager", "site_profile", body).await;
    }
    w.db.exec(&format!(
        "UPDATE site_profiles SET prospection_status = 'partner' WHERE org_unit_id = '{}'",
        w.north
    ))
    .await;
    let found = async |who: &str, filter: &str| {
        let path = format!("/v1/records/org_unit?sort=name&{filter}");
        let (st, j) = w.call("GET", &path, who, None).await;
        assert_eq!(st, StatusCode::OK, "{filter}: {j}");
        let rows = j["items"].as_array().unwrap().iter();
        rows.map(|r| r["id"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    let (north, south) = (w.north.to_string(), w.south.to_string());
    for (who, filter, want, wall) in [
        (
            "manager",
            "f.site_department=75",
            vec![&north],
            "BY DEPARTMENT",
        ),
        (
            "manager",
            "f.site_department=69",
            vec![&south],
            "BY DEPARTMENT",
        ),
        (
            "manager",
            "f.site_prospection=partner",
            vec![&north],
            "THOSE THAT TAKE PEOPLE",
        ),
        (
            "manager",
            "f.site_department=69&f.site_prospection=partner",
            vec![],
            "BOTH",
        ),
        (
            "manager",
            "q=no&f.site_department=75",
            vec![&north],
            "WITH A NAME",
        ),
        (
            "manager",
            "q=no&f.site_department=69",
            vec![],
            "WITH A NAME",
        ),
        (
            "coord",
            "f.site_department=69",
            vec![],
            "OUTSIDE THE READER'S SITES",
        ),
        (
            "parent",
            "f.site_department=75",
            vec![],
            "A PROFILE HIDDEN FROM THE READER",
        ),
        (
            "parent",
            "f.site_prospection=partner",
            vec![],
            "A PROFILE HIDDEN FROM THE READER",
        ),
        (
            "coord",
            "f.site_department=75",
            vec![&north],
            "A READER'S OWN SITE",
        ),
    ] {
        assert_eq!(
            found(who, filter).await.iter().collect::<Vec<_>>(),
            want,
            "{wall}: {who} {filter}"
        );
    }
}

/// Who is assigned to a site depends on where the agency stands with it (k-school-core): its people once it is a
/// partner, its coordinator from the first contact on. A site without a profile, or whose profile has no stage, is open.
#[tokio::test]
async fn people_come_to_a_site_at_the_stages_the_agency_allows() {
    let Some(w) = world().await else { return };
    let mut n = 0u128;
    let mut seat = async |who: &str, unit: Uuid, role: &str, scope: J| {
        n += 1;
        let rec: kernel_api::Record = [
            (
                "actor_id",
                kernel_api::Value::Uuid(Uuid::from_u128(0xA551 + n)),
            ),
            ("org_unit_id", kernel_api::Value::Uuid(unit)),
            ("role", kernel_api::Value::Text(role.into())),
            ("scope", kernel_api::Value::Json(scope)),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        let made = w.s.kernel.create(&w.ctx(who), "memberships", rec).await;
        match made {
            Ok(_) => "ok".to_string(),
            Err(e) => e.to_string(),
        }
    };
    macro_rules! assign {
        ($who:expr, $unit:expr, $role:expr) => {{
            let scope = match $role {
                "coordinator" => json!([$unit]),
                _ => json!([]),
            };
            seat($who, $unit, $role, scope).await
        }};
    }
    let body = json!({ "org_unit_id": w.north.to_string() });
    let north = w.create("manager", "site_profile", body).await;
    assert_eq!(assign!("manager", w.south, "tutor"), "ok", "NO PROFILE");
    for (stage, tutor, coordinator) in [
        ("none", false, false),
        ("contacted", false, true),
        ("meeting_planned", false, true),
        ("declined", false, false),
        ("partner", true, true),
    ] {
        w.db.exec(&format!(
            "UPDATE site_profiles SET prospection_status = '{stage}' WHERE id = '{north}'"
        ))
        .await;
        for (role, open) in [("tutor", tutor), ("coordinator", coordinator)] {
            let got = assign!("manager", w.north, role);
            assert!(
                (got == "ok") == open && (open || got.contains("site_profile.not_open")),
                "A {role} AT STAGE {stage}: {got}"
            );
        }
    }
    w.db.exec("UPDATE site_profiles SET prospection_status = 'none'")
        .await;
    let got = assign!("coord", w.north, "learner");
    assert!(got.contains("not_open"), "BY ITS COORDINATOR: {got}");
    // Given through the scope of a seat elsewhere, alone or among open sites, it is held back the same; a scope over
    // the whole agency covers its sites whatever their stage.
    for scope in [json!([w.north]), json!([w.south, w.north])] {
        let got = seat("manager", w.south, "coordinator", scope).await;
        assert!(got.contains("not_open"), "THROUGH THE SCOPE: {got}");
    }
    for (who, scope, what) in [
        ("manager", json!([w.south]), "AN OPEN SCOPE"),
        ("admin", json!([w.net]), "THE WHOLE AGENCY"),
    ] {
        let got = seat(who, w.south, "coordinator", scope).await;
        assert_eq!(got, "ok", "{what}");
    }
    // A scope names as many sites as the agency has: more of them than one relation reads is no refusal.
    let many: Vec<Uuid> = (0..51).map(|i| Uuid::from_u128(0x5CE0 + i)).collect();
    let (nodes, tenant) = (
        many.iter().map(|u| (*u, Some(w.net))),
        w.ctx("manager").tenant,
    );
    w.db.add_org(tenant, &nodes.collect::<Vec<_>>()).await;
    for site in &many {
        w.db.exec(&format!(
            "INSERT INTO org_closure (tenant_id, ancestor, descendant) VALUES ('{}', '{}', '{site}')",
            tenant.0, w.net
        ))
        .await;
        let unit = [("org_unit_id".to_string(), kernel_api::Value::Uuid(*site))];
        let ctx = w.ctx("manager");
        let made = w.s.kernel.create(&ctx, "site_profiles", unit.into()).await;
        made.unwrap();
    }
    for (stage, open) in [("partner", true), ("none", false)] {
        w.db.exec(&format!(
            "UPDATE site_profiles SET prospection_status = '{stage}'"
        ))
        .await;
        let got = seat("manager", w.south, "coordinator", json!(many)).await;
        assert!(
            (got == "ok") == open && (open || got.contains("not_open")),
            "FIFTY-ONE SITES AT STAGE {stage}: {got}"
        );
    }
    w.db.exec("UPDATE site_profiles SET prospection_status = NULL")
        .await;
    let got = assign!("coord", w.north, "learner");
    assert_eq!(got, "ok", "A PROFILE FROM BEFORE THE STEPS");
    // The agency's own list: a role it does not name is never held back, and an empty one holds nobody.
    w.db.exec("UPDATE site_profiles SET prospection_status = 'none'")
        .await;
    for (list, tutor, learner) in [
        (json!(["learner:partner"]), true, false),
        (json!(["tutor:none", "learner:partner"]), true, false),
        (json!([]), true, true),
    ] {
        w.s.kernel
            .set_tenant_setting(&w.ctx("admin"), "site.assign_steps", list.clone())
            .await
            .unwrap();
        for (who, role, open) in [("manager", "tutor", tutor), ("coord", "learner", learner)] {
            let got = assign!(who, w.north, role);
            assert!(
                (got == "ok") == open && (open || got.contains("site_profile.not_open")),
                "A {role} UNDER {list}: {got}"
            );
        }
    }
}

/// Who is at a site now, beside its targets (k-school-core): active pupils, tutors and civic service volunteers, and
/// the meetings held or planned there, in the list, its order and its export, under each reader's own view.
#[tokio::test]
async fn a_site_counts_its_people_and_meetings() {
    let Some(w) = world().await else { return };
    let new = async |who: &str, table: &str, fields: Vec<(&str, kernel_api::Value)>| {
        let rec: kernel_api::Record = (fields.into_iter())
            .map(|(k, v)| (k.to_string(), v))
            .collect();
        w.s.kernel
            .create(&w.ctx(who), table, rec)
            .await
            .expect(table);
    };
    let text = |s: &str| kernel_api::Value::Text(s.into());
    for unit in [w.north, w.south] {
        let body = json!({ "org_unit_id": unit.to_string(), "target_pupils": 5 });
        w.create("manager", "site_profile", body).await;
    }
    for (n, unit, kind, status, roles) in [
        (1, w.north, "learner", "active", json!([])),
        (2, w.north, "learner", "active", json!([])),
        (3, w.north, "learner", "archived", json!([])),
        (4, w.north, "learner", "pre_registered", json!([])),
        (
            5,
            w.north,
            "tutor",
            "active",
            json!(["civic_service", "other"]),
        ),
        (6, w.north, "tutor", "active", json!(["teacher"])),
        (7, w.north, "tutor", "suspended", json!(["civic_service"])),
        (8, w.north, "tutor", "active", J::Null),
        (9, w.south, "learner", "active", json!([])),
    ] {
        let mut fields = vec![
            ("site_id", kernel_api::Value::Uuid(unit)),
            ("first_name", text("Person")),
            ("last_name", text(&format!("Number {n}"))),
            ("kind", text(kind)),
            ("status", text("active")),
        ];
        if kind == "tutor" && !roles.is_null() {
            fields.push(("volunteer_roles", kernel_api::Value::Json(roles)));
        }
        new("manager", "individuals", fields).await;
        w.db.exec(&format!(
            "UPDATE individuals SET status = '{status}' WHERE last_name = 'Number {n}'"
        ))
        .await;
    }
    let at = |d: i64| kernel_api::Value::Time(chrono::Utc::now() + chrono::TimeDelta::days(d));
    for (day, status) in [(2, "planned"), (3, "cancelled"), (4, "done")] {
        let end = kernel_api::Value::Time(
            chrono::Utc::now() + chrono::TimeDelta::days(day) + chrono::TimeDelta::hours(1),
        );
        let title = format!("Meeting {day}");
        let fields = vec![
            ("site_id", kernel_api::Value::Uuid(w.north)),
            ("kind", text("meeting")),
            ("title", text(&title)),
            (
                "provider_id",
                kernel_api::Value::Uuid(Uuid::from_u128(0xF001)),
            ),
            (
                "beneficiary_id",
                kernel_api::Value::Uuid(Uuid::from_u128(0xF002)),
            ),
            ("starts_at", at(day)),
            ("ends_at", end),
            ("time_zone", text("Europe/Paris")),
        ];
        new("coord", "occurrences", fields).await;
        w.db.exec(&format!(
            "UPDATE occurrences SET status = '{status}' WHERE title = '{title}'"
        ))
        .await;
    }
    let counts = |r: &J| {
        [
            "learners_active",
            "tutors_active",
            "service_volunteers_active",
            "meeting_count",
        ]
        .map(|k| r[k].as_i64().unwrap_or(-1))
    };
    let list = "/v1/records/site_profile";
    let (_, j) = w
        .call(
            "GET",
            &format!("{list}?sort=-learners_active"),
            "manager",
            None,
        )
        .await;
    let rows: Vec<_> = j["items"].as_array().unwrap().iter().map(counts).collect();
    for (k, want, wall) in [
        (0, [2, 1], "ACTIVE PUPILS"),
        (1, [3, 0], "ACTIVE TUTORS"),
        (2, [1, 0], "SERVICE VOLUNTEERS"),
        (3, [2, 0], "MEETINGS"),
    ] {
        let got: Vec<i64> = rows.iter().map(|r| r[k]).collect();
        assert_eq!(got, want, "{wall} OF EACH SITE: {j}");
    }
    let fields =
        "learners_active,tutors_active,service_volunteers_active,meeting_count,target_pupils";
    let (st, csv) = w
        .raw(
            &format!("{list}/export.csv?fields={fields}&sort=-learners_active"),
            "manager",
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{csv}");
    let lines: Vec<String> = (csv.lines().skip(1))
        .map(|l| l.trim().replace('"', ""))
        .collect();
    assert_eq!(lines, ["2,3,1,2,5", "1,0,0,0,5"], "THE EXPORT: {csv}");
    // The coordinator of one site reads that one.
    let (_, j) = w.call("GET", list, "coord", None).await;
    let rows: Vec<_> = j["items"].as_array().unwrap().iter().map(counts).collect();
    assert_eq!(rows, [[2, 3, 1, 2]], "THE COORDINATOR'S SITE: {j}");
}

impl W {
    async fn item(&self, who: &str, kind: &str, code: &str) -> String {
        let item = json!({ "kind": kind, "code": code, "label": format!("Item {code}") });
        self.create(who, "ref_item", item).await
    }

    async fn year(&self, who: &str, unit: Uuid, name: &str) -> String {
        let y = json!({ "org_unit_id": unit, "kind": "school_year", "name": name, "time_zone": "Europe/Paris",
            "starts_on": "2026-09-01", "ends_on": "2027-07-05" });
        self.create(who, "period", y).await
    }

    /// The ids `who` finds of `entity` with `query`, sorted.
    async fn found(&self, who: &str, entity: &str, query: &str) -> Vec<String> {
        let path = format!("/v1/records/{entity}?{query}");
        let (st, j) = self.call("GET", &path, who, None).await;
        assert_eq!(st, StatusCode::OK, "{who} {path}: {j}");
        let rows = j["items"].as_array().unwrap().iter();
        let mut ids: Vec<_> = rows
            .map(|r| r["id"].as_str().unwrap().to_string())
            .collect();
        ids.sort();
        ids
    }
}

/// A choice the field may not hold, whatever it is.
fn unknown() -> (StatusCode, Option<&'static str>) {
    (StatusCode::NOT_FOUND, Some("field.ref_not_found"))
}

fn sorted(ids: &[&String]) -> Vec<String> {
    let mut v: Vec<String> = ids.iter().map(|s| s.to_string()).collect();
    v.sort();
    v
}

/// A class is one per school, school year and name, also when two people add it at once; the same name is free at another
/// school, in another year and in another agency, and an archived class keeps its own.
#[tokio::test]
async fn a_class_is_one_per_school_year_and_name() {
    let Some(w) = world().await else { return };
    let y26 = w.year("manager", w.net, "2026-2027").await;
    let y27 = w.year("manager", w.net, "2027-2028").await;
    let level = w.item("manager", "level", "L6").await;
    let class = |site: Uuid, year: &str, name: &str| json!({ "site_id": site, "school_year_id": year, "name": name, "level_id": level });
    let first = w
        .create("coord", "school_class", class(w.north, &y26, "3B"))
        .await;
    w.create("manager", "school_class", class(w.south, &y26, "3B"))
        .await;
    w.create("manager", "school_class", class(w.north, &y27, "3B"))
        .await;
    let theirs = w.year("other", w.other_root, "2026-2027").await;
    let mut own = class(w.other_root, &theirs, "3B");
    own["level_id"] = json!(w.item("other", "level", "L6").await);
    w.create("other", "school_class", own).await;
    let taken = (StatusCode::CONFLICT, Some("record.duplicate"));
    for same in ["3B", "3b", " 3B "] {
        let (st, j) = w
            .post("manager", "school_class", class(w.north, &y26, same))
            .await;
        assert_eq!(
            (st, W::code(&j)),
            taken,
            "THE SAME CLASS TWICE: {same:?} {j}"
        );
    }
    let second = w
        .create("coord", "school_class", class(w.north, &y26, " 3 C "))
        .await;
    let name = async || w.get("coord", "school_class", &second).await.1["name"].clone();
    assert_eq!(name().await, "3 C", "SPACES KEPT on a create");
    let rename = async |name: &str| {
        let body = json!({ "name": name });
        let (st, j) = w.patch("coord", "school_class", &second, body).await;
        (st.as_u16(), W::code(&j).map(str::to_string))
    };
    assert_eq!(rename("3b ").await, (409, Some("record.duplicate".into())));
    assert_eq!(rename("3C ").await, (200, None));
    assert_eq!(name().await, "3C", "SPACES KEPT on a change");
    assert_eq!(rename("  ").await, (422, Some("field.too_short".into())));
    // Its length is that of the text stored, not of the spaces typed around it.
    let long = "x".repeat(80);
    let sent = class(w.north, &y26, &format!(" {long} "));
    let (st, j) = w.post("coord", "school_class", sent).await;
    assert_eq!(st, StatusCode::CREATED, "SPACES COUNTED: {j}");
    let sent = format!("  {} ", "y".repeat(80));
    assert_eq!(rename(&sent).await, (200, None), "SPACES COUNTED");
    assert_eq!(rename(&"y".repeat(81)).await.0, 422);
    assert_eq!(rename("3C").await, (200, None));

    let archive = format!("/v1/commands/school_classes/{first}/archive");
    let body = json!({});
    let (st, j) = w.call("POST", &archive, "coord", Some(body)).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = w
        .post("coord", "school_class", class(w.north, &y26, "3B"))
        .await;
    assert_eq!((st, W::code(&j)), taken, "an archived class: {j}");
    let body = json!({ "name": "3D" });
    let (st, j) = w.patch("coord", "school_class", &first, body).await;
    let kept = (StatusCode::CONFLICT, Some("lifecycle.read_only"));
    assert_eq!((st, W::code(&j)), kept, "AN ARCHIVED CLASS CHANGED: {j}");

    // Whoever does not read the class cannot run its commands: it is not there for them.
    let back = format!("/v1/commands/school_classes/{first}/reactivate");
    let body = json!({});
    for who in ["tutor", "parent", "child", "other"] {
        for path in [&archive, &back] {
            let (st, j) = w.call("POST", path, who, Some(body.clone())).await;
            assert_eq!(st, StatusCode::NOT_FOUND, "{who} {path}: {j}");
        }
    }
    let (st, _) = w.call("POST", &back, "remote", Some(body.clone())).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "a reader runs a command");
    let (st, j) = w.call("POST", &back, "coord", Some(body)).await;
    assert_eq!(st, StatusCode::OK, "{j}");

    let at_once = || w.post("manager", "school_class", class(w.north, &y26, "4A"));
    let (a, b) = tokio::join!(at_once(), at_once());
    let mut got = [a.0.as_u16(), b.0.as_u16()];
    got.sort();
    assert_eq!(got, [201, 409], "TWO AT ONCE: {} {}", a.1, b.1);

    // The school and its year are fixed; a year is a school year, of the caller's own agency, not an archived one.
    for (body, to) in [
        (json!({ "school_year_id": y27 }), "YEAR"),
        (json!({ "site_id": w.south }), "SCHOOL"),
    ] {
        let (st, j) = w.patch("manager", "school_class", &second, body).await;
        let refused = st == StatusCode::UNPROCESSABLE_ENTITY;
        assert!(refused, "MOVED TO ANOTHER {to}: {st} {j}");
    }
    let holiday = json!({ "org_unit_id": w.net, "kind": "holiday", "name": "Winter", "time_zone": "Europe/Paris",
        "starts_on": "2026-12-19", "ends_on": "2027-01-03" });
    let holiday = w.create("manager", "period", holiday).await;
    let gone = w.year("manager", w.net, "2020-2021").await;
    let path = format!("/v1/commands/periods/{gone}/archive");
    let body = json!({});
    let (st, j) = w.call("POST", &path, "manager", Some(body)).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    for (year, why) in [
        (&holiday, "a holiday"),
        (&gone, "an archived year"),
        (&theirs, "another agency's year"),
    ] {
        let (st, j) = w
            .post("manager", "school_class", class(w.north, year, "5A"))
            .await;
        assert_eq!((st, W::code(&j)), unknown(), "{why}: {j}");
    }
}

/// Classes filter by school, year and level; a level is one of the agency's own. Managers keep every class, coordinators
/// those of their sites, remote coordinators read them, and nobody else learns that one exists.
#[tokio::test]
async fn classes_filter_by_level_and_stay_with_the_staff_of_the_school() {
    let Some(w) = world().await else { return };
    let year = w.year("manager", w.net, "2026-2027").await;
    let (l6, l7) = (
        w.item("manager", "level", "L6").await,
        w.item("manager", "level", "L7").await,
    );
    let class = |site: Uuid, name: &str, level: &String| json!({ "site_id": site, "school_year_id": year, "name": name, "level_id": level });
    let a = w
        .create("manager", "school_class", class(w.north, "6A", &l6))
        .await;
    let b = w
        .create("manager", "school_class", class(w.north, "7A", &l7))
        .await;
    let c = w
        .create("manager", "school_class", class(w.south, "6A", &l6))
        .await;
    let d = w
        .create("manager", "school_class", class(w.south, "7A", &l7))
        .await;
    let (north, one, two) = (
        w.north,
        format!("f.level_id={l6}"),
        format!("f.level_id={l7}"),
    );
    for (who, query, want) in [
        ("manager", one.clone(), vec![&a, &c]),
        ("manager", two.clone(), vec![&b, &d]),
        ("manager", format!("{one}&f.site_id={north}"), vec![&a]),
        (
            "manager",
            format!("f.school_year_id={year}"),
            vec![&a, &b, &c, &d],
        ),
        ("manager", "f.name=6A".into(), vec![&a, &c]),
        ("remote", one.clone(), vec![&a, &c]),
        ("narrow", one.clone(), vec![&a]),
        ("scopeless", one.clone(), vec![]),
        ("coord", one.clone(), vec![&a]),
        ("coord", two, vec![&b]),
    ] {
        let got = w.found(who, "school_class", &query).await;
        assert_eq!(got, sorted(&want), "BY LEVEL: {who} {query}");
    }
    let (_, j) = w.get("manager", "school_class", &a).await;
    let labels = (&j["level_label"], &j["school_year_label"], &j["site_label"]);
    let want = (&json!("Item L6"), &json!("2026-2027"), &json!("North site"));
    assert_eq!(labels, want, "{j}");

    for who in ["tutor", "parent", "child", "other", "other_coord"] {
        let (st, j) = w.get(who, "school_class", &a).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{who} reads a class: {j}");
        assert!(
            w.listed(who, "school_class").await.is_empty(),
            "{who} lists"
        );
    }
    for (who, site) in [
        ("coord", w.south),
        ("narrow", w.south),
        ("scopeless", w.north),
        ("remote", w.north),
        ("remote_n", w.south),
        ("tutor", w.north),
        ("other", w.north),
    ] {
        let (st, j) = w.post(who, "school_class", class(site, "8A", &l6)).await;
        assert!(st.is_client_error(), "{who} ADDED A CLASS: {st} {j}");
    }
    let archive = format!("/v1/commands/school_classes/{c}/archive");
    for who in ["coord", "narrow", "scopeless"] {
        let (st, _) = w.get(who, "school_class", &c).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{who} reads another site's");
        let body = json!({ "name": "6Z" });
        let (st, _) = w.patch(who, "school_class", &c, body).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{who} changes another site's");
        let (st, _) = w.call("POST", &archive, who, Some(json!({}))).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{who} archives another site's");
    }
    w.create("narrow", "school_class", class(w.north, "6B", &l6))
        .await;
    // A remote coordinator keeps the classes of the units they manage (access/grants.d/school_class.yaml).
    let own = w
        .create("remote_n", "school_class", class(w.north, "6C", &l6))
        .await;
    let body = json!({ "name": "6D" });
    let (st, j) = w.patch("remote_n", "school_class", &own, body).await;
    assert_eq!(st, StatusCode::OK, "A REMOTE COORDINATOR'S CLASS: {j}");
    let body = json!({ "name": "6Z" });
    let (st, j) = w.patch("remote_n", "school_class", &c, body).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "A CLASS BEYOND THEIR UNITS: {j}");
    let mut none = class(w.north, "9A", &l6);
    none.as_object_mut().unwrap().remove("level_id");
    let (st, j) = w.post("manager", "school_class", none).await;
    assert_eq!(st.as_u16(), 422, "a class of no level: {j}");
    let subject = w.item("manager", "subject", "maths").await;
    let their_level = w.item("other", "level", "L6").await;
    let old = w.item("manager", "level", "L0").await;
    let path = format!("/v1/commands/ref_items/{old}/archive");
    let (st, j) = w.call("POST", &path, "manager", Some(json!({}))).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    for (level, why) in [
        (&subject, "a subject"),
        (&their_level, "another agency's"),
        (&old, "A LEVEL NO LONGER USED"),
    ] {
        let (st, j) = w
            .post("manager", "school_class", class(w.north, "9A", level))
            .await;
        assert_eq!((st, W::code(&j)), unknown(), "{why}: {j}");
    }
}

/// A specialty names the levels it is taught at, active ones of upper secondary schools, from the
/// agency's own list, whatever the agency calls their cycle; a filter.
#[tokio::test]
async fn specialties_go_by_level() {
    let Some(w) = world().await else { return };
    let l11 = w.item("manager", "level", "L11").await;
    let l12 = w.item("manager", "level", "L12").await;
    let l13 = w.item("manager", "level", "L13").await;
    let l7 = w.item("manager", "level", "L7").await;
    let bac = w.item("manager", "level", "bac").await;
    for (id, cycle, of) in [
        (&l11, "Lycée", "upper_secondary"),
        (&l12, "Sixth form", "upper_secondary"),
        (&l13, "Lycée", "upper_secondary"),
        (&l7, "high", "lower_secondary"),
    ] {
        let body = json!({ "cycle": cycle, "school_type": of });
        let (st, j) = w.patch("manager", "ref_item", id, body).await;
        assert_eq!(st, StatusCode::OK, "{j}");
    }
    let path = format!("/v1/commands/ref_items/{l13}/archive");
    let (st, j) = w.call("POST", &path, "manager", Some(json!({}))).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let maths = w.item("manager", "specialty", "maths").await;
    let arts = w.item("manager", "specialty", "arts").await;
    let levels = async |id: &str, l: &[&String]| {
        w.patch("manager", "ref_item", id, json!({ "level_ids": l }))
            .await
    };
    for (id, l) in [(&maths, vec![&l12, &l11]), (&arts, vec![&l12])] {
        let (st, j) = levels(id, &l).await;
        assert_eq!(st, StatusCode::OK, "{j}");
    }
    let at = async |l: &String| {
        let term = format!(
            "%7B%22field%22:%22level_ids%22,%22op%22:%22contains_any%22,%22values%22:[%22{l}%22]%7D"
        );
        let q = format!("f.kind=specialty&filter={term}");
        w.found("coord", "ref_item", &q).await
    };
    assert_eq!(at(&l11).await, sorted(&[&maths]), "BY LEVEL");
    assert_eq!(at(&l12).await, sorted(&[&maths, &arts]), "BY LEVEL");
    let (_, j) = w.get("manager", "ref_item", &maths).await;
    assert_eq!(j["level_ids"], json!([l12, l11]), "the order sent: {j}");
    let names = json!([{ "id": l12, "label": "Item L12" }, { "id": l11, "label": "Item L11" }]);
    assert_eq!(j["level_labels"], names, "THE NAMES OF ITS LEVELS: {j}");
    for (id, level, why) in [
        (&l11, &l12, "A LEVEL OF LEVELS"),
        (&maths, &l7, "ANOTHER TYPE OF SCHOOL"),
        (&maths, &bac, "A LEVEL OF NO TYPE"),
        (&maths, &l13, "AN ARCHIVED LEVEL"),
    ] {
        let (st, j) = levels(id, &[level]).await;
        assert_eq!((st, W::code(&j)), unknown(), "{why}: {j}");
    }
    let (st, j) = levels(&maths, &[&arts]).await;
    assert_eq!((st, W::code(&j)), unknown(), "not a level: {j}");

    // The type is one of a school's own words, said when the level is added too, and a filter.
    let options = |entity: &str| {
        let b = manifest::tutoring().blueprint(entity).unwrap();
        b.field("school_type").unwrap().rules.options.clone()
    };
    assert_eq!(options("ref_item"), options("site_profile"), "TWO LISTS");
    let level =
        |of: &str| json!({ "kind": "level", "code": "V1", "label": "V1", "school_type": of });
    let (st, j) = w.post("manager", "ref_item", level("Lycée")).await;
    let got = (st.as_u16(), W::code(&j));
    assert_eq!(
        got,
        (422, Some("field.not_an_option")),
        "A WORD OF ITS OWN: {j}"
    );
    let v1 = w.create("manager", "ref_item", level("vocational")).await;
    let found = w
        .found("coord", "ref_item", "f.school_type=vocational")
        .await;
    assert_eq!(found, sorted(&[&v1]), "BY TYPE OF SCHOOL");
}

/// An upper secondary school names the specialties it teaches, active ones of the agency's own list, and no other school
/// does; a filter.
#[tokio::test]
async fn specialties_go_by_school() {
    let Some(w) = world().await else { return };
    let level = w.item("manager", "level", "L11").await;
    let maths = w.item("manager", "specialty", "maths").await;
    let arts = w.item("manager", "specialty", "arts").await;
    let school = |unit: Uuid, s: &[&String]| json!({ "org_unit_id": unit, "school_type": "upper_secondary", "specialty_ids": s });
    let north = w
        .create("manager", "site_profile", school(w.north, &[&maths, &arts]))
        .await;
    let south = w
        .create("manager", "site_profile", school(w.south, &[&arts]))
        .await;
    let teaches = async |s: &String| {
        let term = format!(
            "%7B%22field%22:%22specialty_ids%22,%22op%22:%22contains_any%22,%22values%22:[%22{s}%22]%7D"
        );
        w.found("manager", "site_profile", &format!("filter={term}"))
            .await
    };
    assert_eq!(teaches(&maths).await, sorted(&[&north]), "BY SPECIALTY");
    assert_eq!(teaches(&arts).await, sorted(&[&north, &south]));
    let (_, j) = w.get("manager", "site_profile", &north).await;
    let names =
        json!([{ "id": maths, "label": "Item maths" }, { "id": arts, "label": "Item arts" }]);
    assert_eq!(j["specialty_labels"], names, "THE NAMES OF WHAT IT TEACHES");
    let theirs = w.item("other", "specialty", "maths").await;
    let old = w.item("manager", "specialty", "latin").await;
    let path = format!("/v1/commands/ref_items/{old}/archive");
    let (st, j) = w.call("POST", &path, "manager", Some(json!({}))).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    for (id, why) in [
        (&level, "a level"),
        (&theirs, "another agency's"),
        (&old, "A SPECIALTY NO LONGER TAUGHT"),
    ] {
        let body = json!({ "specialty_ids": [id] });
        let (st, j) = w.patch("manager", "site_profile", &south, body).await;
        assert_eq!((st, W::code(&j)), unknown(), "{why}: {j}");
    }

    // Only an upper secondary school teaches them: a change of type clears them, and none sent beside another
    // type is stored.
    let set = async |body: J| w.patch("manager", "site_profile", &south, body).await;
    let (st, j) = set(json!({ "school_type": "lower_secondary" })).await;
    assert_eq!(
        (st, &j["specialty_ids"]),
        (StatusCode::OK, &J::Null),
        "SPECIALTIES of another type: {j}"
    );
    let kept = teaches(&arts).await;
    assert_eq!(kept, sorted(&[&north]), "KEPT by a school of another type");
    let (st, j) = set(json!({ "specialty_ids": [arts] })).await;
    assert_eq!((st, &j["specialty_ids"]), (StatusCode::OK, &J::Null), "{j}");
}

/// The agency names the roles it gives at a site only to staff whose active record says its department, at the seat as
/// through the scope. A record the giver cannot see and no record answer alike; by default nobody is asked.
#[tokio::test]
async fn some_roles_go_to_staff_of_the_sites_department() {
    let Some(w) = world().await else { return };
    for (unit, code) in [(w.north, "75011"), (w.south, "NW1 6XE")] {
        let body = json!({ "org_unit_id": unit.to_string(), "postal_code": code });
        w.create("manager", "site_profile", body).await;
    }
    w.db.exec("UPDATE site_profiles SET prospection_status = 'partner'")
        .await;
    let record = async |actor: Uuid, kind: &str, status: &str, site: Uuid, department: &str| {
        w.db.exec(&format!(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, status, actor_id, department) \
             VALUES ('{}', '{}', '{site}', 'Ana', 'Martin', '{kind}', '{status}', '{actor}', {department})",
            w.tenant.0,
            Uuid::new_v4(),
        ))
        .await;
        actor
    };
    let new = Uuid::new_v4;
    let give = async |who: &str, to: Uuid, unit: Uuid, role: &str, scope: J| {
        let rec: kernel_api::Record = [
            ("actor_id", kernel_api::Value::Uuid(to)),
            ("org_unit_id", kernel_api::Value::Uuid(unit)),
            ("role", kernel_api::Value::Text(role.into())),
            ("scope", kernel_api::Value::Json(scope)),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        let made = w.s.kernel.create(&w.ctx(who), "memberships", rec).await;
        made.map_or_else(|e| e.to_string(), |_| "ok".into())
    };
    let near_roles = async |roles: J| {
        let (ctx, key) = (w.ctx("admin"), "site.near_roles");
        let set = w.s.kernel.set_tenant_setting(&ctx, key, roles).await;
        set.unwrap();
    };
    // North's coordinator reads nobody of the other site: a record there answers as none does, asked or not.
    for (roles, asked) in [
        (None, false),
        (Some(json!(["coordinator"])), false),
        (Some(json!(["referent"])), true),
    ] {
        if let Some(r) = roles {
            near_roles(r).await;
        }
        let hidden = record(new(), "staff", "active", w.south, "'75'").await;
        for (to, what) in [
            (hidden, "A RECORD THE GIVER CANNOT SEE"),
            (new(), "NO RECORD"),
        ] {
            let got = give("coord", to, w.north, "referent", json!([])).await;
            let as_said = if asked {
                got.contains("site_profile.other_department")
            } else {
                got == "ok"
            };
            assert!(as_said, "{what}, ASKED {asked}: {got}");
        }
        let shown = record(new(), "staff", "active", w.north, "'75'").await;
        let got = give("coord", shown, w.north, "referent", json!([])).await;
        assert_eq!(got, "ok", "A RECORD THE GIVER SEES, ASKED {asked}");
    }
    near_roles(json!(["coordinator"])).await;
    let near = record(new(), "staff", "active", w.south, "'75'").await;
    record(near, "staff", "archived", w.north, "'69'").await;
    let far = record(new(), "staff", "active", w.south, "'69'").await;
    let left = record(new(), "staff", "archived", w.south, "'75'").await;
    let unsaid = record(new(), "staff", "active", w.south, "NULL").await;
    let pupil = record(new(), "learner", "active", w.south, "'75'").await;
    let (north, both) = (json!([w.north]), json!([w.south, w.north]));
    for (to, unit, role, scope, open, wall) in [
        (
            near,
            w.north,
            "coordinator",
            &north,
            true,
            "THEIR OWN DEPARTMENT",
        ),
        (
            far,
            w.north,
            "coordinator",
            &json!([]),
            false,
            "ANOTHER DEPARTMENT'S SEAT",
        ),
        (
            far,
            w.south,
            "coordinator",
            &both,
            false,
            "ANOTHER DEPARTMENT'S SCOPE",
        ),
        (
            far,
            w.south,
            "coordinator",
            &json!([w.south]),
            true,
            "A SITE WITHOUT ONE",
        ),
        (
            far,
            w.north,
            "referent",
            &json!([]),
            true,
            "A ROLE NOT NAMED",
        ),
        (
            left,
            w.north,
            "coordinator",
            &north,
            false,
            "A RECORD PUT AWAY",
        ),
        (
            unsaid,
            w.north,
            "coordinator",
            &north,
            false,
            "NO DEPARTMENT ON THEIR RECORD",
        ),
        (
            pupil,
            w.north,
            "coordinator",
            &north,
            false,
            "A RECORD THAT IS NOT STAFF'S",
        ),
    ] {
        let got = give("manager", to, unit, role, scope.clone()).await;
        let as_said = if open {
            got == "ok"
        } else {
            got.contains("site_profile.other_department")
        };
        assert!(as_said, "{wall}: {got}");
    }
}

/// A site is followed by a member of staff the writer can see; whoever reads the site and that person reads who, and lists by
/// them; another reader gets no name.
#[tokio::test]
async fn a_site_is_followed_by_a_member_of_staff() {
    let Some(w) = world().await else { return };
    let person = async |kind: &str, status: &str, site: Uuid, last: &str| {
        let id = Uuid::new_v4();
        w.db.exec(&format!(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, status) \
             VALUES ('{}', '{id}', '{site}', 'Ana', '{last}', '{kind}', '{status}')",
            w.tenant.0
        ))
        .await;
        id
    };
    let staff = person("staff", "active", w.north, "Martin").await;
    let pupil = person("learner", "active", w.north, "Petit").await;
    let left = person("staff", "archived", w.north, "Durand").await;
    let body = json!({ "org_unit_id": w.north.to_string() });
    let site = w.create("manager", "site_profile", body).await;
    for (who, code, what) in [
        (pupil, "site_profile.manager_not_staff", "A PUPIL"),
        (left, "site_profile.manager_not_staff", "STAFF PUT AWAY"),
        (Uuid::new_v4(), "field.ref_not_found", "NOBODY"),
    ] {
        let (_, j) = w
            .patch(
                "manager",
                "site_profile",
                &site,
                json!({ "managed_by": who }),
            )
            .await;
        assert_eq!(j["code"], code, "FOLLOWED BY {what}: {j}");
    }
    let (st, j) = w
        .patch(
            "manager",
            "site_profile",
            &site,
            json!({ "managed_by": staff }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let path = format!("/v1/records/site_profile?f.managed_by={staff}&sort=managed_by_label");
    let (_, j) = w.call("GET", &path, "coord", None).await;
    let row = &j["items"][0];
    assert_eq!(
        (&row["id"], j["items"].as_array().map(Vec::len)),
        (&json!(site), Some(1)),
        "{j}"
    );
    assert!(
        row["managed_by_label"]
            .as_str()
            .is_some_and(|l| l.contains("Martin")),
        "WHO FOLLOWS IT: {row}"
    );
    // Followed by someone of another site, whom this coordinator does not read.
    let afar = person("staff", "active", w.south, "Bernard").await;
    let b = json!({ "managed_by": afar });
    let (st, j) = w.patch("manager", "site_profile", &site, b).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (_, j) = w.get("coord", "site_profile", &site).await;
    assert!(
        !j.to_string().contains("Bernard"),
        "A NAME THE READER MAY NOT SEE: {j}"
    );
}

/// A file holds the rows its reader's list shows, for each list the agency keeps: whole for the network's staff, their
/// own site's for a coordinator, and nothing of ours for another agency.
#[tokio::test]
async fn a_file_holds_what_its_readers_list_shows() {
    let Some(w) = world().await else { return };
    let year = w.year("manager", w.net, "2026-2027").await;
    let level = w.item("manager", "level", "L6").await;
    w.item("manager", "sport", "judo").await;
    let named = json!({ "label": "Homework club" });
    w.create("manager", "programme", named).await;
    for kind in ["partner", "sport_club"] {
        let body = json!({ "kind": kind, "name": format!("A {kind}") });
        w.create("manager", "partner", body).await;
    }
    let mut at: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for site in [w.north, w.south] {
        let class =
            json!({ "site_id": site, "school_year_id": year, "name": "3B", "level_id": level });
        let contact = json!({ "org_unit_id": site, "name": "Kit Reed" });
        for (entity, body) in [("school_class", class), ("site_contact", contact)] {
            let id = w.create("manager", entity, body).await;
            at.entry(entity).or_default().push(id);
        }
    }
    at.insert("org_unit", vec![w.north.to_string(), w.south.to_string()]);
    for entity in [
        "ref_item",
        "programme",
        "partner",
        "period",
        "org_unit",
        "school_class",
        "site_contact",
    ] {
        let mut ours = vec![];
        for who in PEOPLE {
            let mut list = w.listed(who, entity).await;
            list.sort();
            let path = format!("/v1/records/{entity}/export.csv?fields=id");
            let (st, csv) = w.raw(&path, who).await;
            let mut file: Vec<String> = match st {
                StatusCode::OK => csv.lines().skip(1).map(|l| l.replace('"', "")).collect(),
                _ => vec![],
            };
            file.sort();
            assert_eq!(
                file, list,
                "THE FILE IS NOT THE LIST: {who}, {entity}: {csv}"
            );
            if who == "manager" {
                assert!(!file.is_empty(), "nothing to compare: {entity}");
                ours = file;
            } else if who.starts_with("other") {
                let shared = file.iter().any(|id| ours.contains(id));
                assert!(!shared, "ANOTHER AGENCY'S ROWS: {who}, {entity}: {csv}");
            } else if let ("coord", Some(ids)) = (who, at.get(entity)) {
                let seen: Vec<bool> = ids.iter().map(|id| file.contains(id)).collect();
                assert_eq!(
                    seen,
                    [true, false],
                    "THE COORDINATOR'S SITE: {entity}: {csv}"
                );
            }
        }
    }
}
