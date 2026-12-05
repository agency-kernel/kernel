//! A reference item's typed link to an item of another kind (lane KG-CFG, G101: `packs/tutoring/blueprints/ref_item.yaml`
//! `link_id`) over HTTP on a real database. An activity names its activity type: the list shows the type's label and
//! filters by it for every reader. The rules refuse a link to the wrong kind (a subject, another activity, any link
//! from a kind that declares none) and a link to an archived item, on create and on change; a link made before the
//! target's archive stays. Another agency's item is an unknown reference.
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

/// `coord`, `tutor`, `parent` and `child` are at the site, the manager on the network; `other` manages another agency.
const PEOPLE: [&str; 6] = ["manager", "coord", "tutor", "parent", "child", "other"];
/// Every member who may read but not write.
const READERS: [&str; 4] = ["coord", "tutor", "parent", "child"];

struct W {
    s: Shared,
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
    Some(W { s, _db: db, tok })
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

impl W {
    async fn refused(&self, method: &str, path: &str, body: J, code: &str) {
        let (st, j) = self.call(method, path, "manager", Some(body.clone())).await;
        assert_eq!(
            (st, W::code(&j)),
            (StatusCode::UNPROCESSABLE_ENTITY, Some(code)),
            "{code} must refuse {method} {path} {body}: {j}"
        );
    }

    async fn archive(&self, id: &str) {
        let (st, j) = self
            .call(
                "POST",
                &format!("/v1/records/ref_item/{id}/archive"),
                "manager",
                Some(json!({})),
            )
            .await;
        assert_eq!(st, StatusCode::OK, "archive {id}: {j}");
    }
}

fn item(kind: &str, code: &str, link: Option<&str>) -> J {
    let mut b = json!({ "kind": kind, "code": code, "label": format!("{code} label") });
    if let Some(l) = link {
        b["link_id"] = json!(l);
    }
    b
}

/// G101 acceptance: activities linked to their activity type are listed with the type's label, filtered by the type
/// and sorted by its label, for the manager and every reader alike; the label follows a rename of the type.
#[tokio::test]
async fn an_activity_is_listed_and_filtered_by_its_type() {
    let Some(w) = world().await else { return };
    let water = w
        .create("manager", "ref_item", item("activity_type", "WATER", None))
        .await;
    let field = w
        .create("manager", "ref_item", item("activity_type", "FIELD", None))
        .await;
    let swim = w
        .create(
            "manager",
            "ref_item",
            item("activity", "SWIM", Some(&water)),
        )
        .await;
    w.create("manager", "ref_item", item("activity", "ROW", Some(&water)))
        .await;
    w.create("manager", "ref_item", item("activity", "RUN", Some(&field)))
        .await;
    w.create("manager", "ref_item", item("activity", "CHESS", None))
        .await;

    let by_type = fq(&json!({ "and": [
        { "field": "kind", "op": "eq", "value": "activity" },
        { "field": "link_id", "op": "eq", "value": water }
    ] }));
    let untyped = fq(&json!({ "and": [
        { "field": "kind", "op": "eq", "value": "activity" },
        { "field": "link_id", "op": "is_empty" }
    ] }));
    for who in std::iter::once("manager").chain(READERS) {
        let (st, j) = w
            .call(
                "GET",
                &format!("/v1/records/ref_item?{by_type}&sort=code"),
                who,
                None,
            )
            .await;
        assert_eq!(st, StatusCode::OK, "{who}: {j}");
        assert_eq!(codes(&j), ["ROW", "SWIM"], "{who}: the water activities");
        assert!(
            j["items"]
                .as_array()
                .unwrap()
                .iter()
                .all(|r| r["link_label"] == "WATER label"),
            "{who}: the type's label in the read model: {j}"
        );
        let (_, j) = w
            .call("GET", &format!("/v1/records/ref_item?{untyped}"), who, None)
            .await;
        assert_eq!(codes(&j), ["CHESS"], "{who}: activities with no type");
    }
    // Sorted by the type's label: FIELD before WATER.
    let typed = fq(&json!({ "and": [
        { "field": "kind", "op": "eq", "value": "activity" },
        { "field": "link_id", "op": "is_not_empty" }
    ] }));
    let (_, j) = w
        .call(
            "GET",
            &format!("/v1/records/ref_item?{typed}&sort=link_label"),
            "manager",
            None,
        )
        .await;
    let labels: Vec<&str> = j["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| r["link_label"].as_str())
        .collect();
    assert_eq!(labels, ["FIELD label", "WATER label", "WATER label"], "{j}");
    // The label follows a rename of the type.
    let (st, j) = w
        .patch(
            "manager",
            "ref_item",
            &water,
            json!({ "label": "Water sports" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (_, j) = w
        .call(
            "GET",
            &format!("/v1/records/ref_item/{swim}"),
            "coord",
            None,
        )
        .await;
    assert_eq!(j["link_label"], "Water sports", "{j}");
}

/// G101 rule: a link goes to the kind its own kind declares, never to another (a subject, another activity), and a
/// kind that declares none takes no link; on create and on change. The kind check is the protection the mutation
/// `ref-item-link-kind` removes.
#[tokio::test]
async fn a_link_goes_only_to_the_declared_kind() {
    let Some(w) = world().await else { return };
    let water = w
        .create("manager", "ref_item", item("activity_type", "WATER", None))
        .await;
    let maths = w
        .create("manager", "ref_item", item("subject", "MATHS", None))
        .await;
    let swim = w
        .create(
            "manager",
            "ref_item",
            item("activity", "SWIM", Some(&water)),
        )
        .await;
    let post = "/v1/records/ref_item";
    // An activity linked to a subject, or to another activity: refused with the declared reason.
    w.refused(
        "POST",
        post,
        item("activity", "QUIZ", Some(&maths)),
        "ref_item.link_kind",
    )
    .await;
    w.refused(
        "POST",
        post,
        item("activity", "DIVE", Some(&swim)),
        "ref_item.link_kind",
    )
    .await;
    // A kind that declares no link takes none, even to an activity type.
    w.refused(
        "POST",
        post,
        item("subject", "PHYSICS", Some(&water)),
        "ref_item.link_kind",
    )
    .await;
    w.refused(
        "POST",
        post,
        item("activity_type", "AIR", Some(&water)),
        "ref_item.link_kind",
    )
    .await;
    // On change too: the activity keeps its type.
    let (st, j) = w
        .patch("manager", "ref_item", &swim, json!({ "link_id": maths }))
        .await;
    assert_eq!(
        (st, W::code(&j)),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("ref_item.link_kind")),
        "{j}"
    );
    let (_, j) = w
        .call(
            "GET",
            &format!("/v1/records/ref_item/{swim}"),
            "manager",
            None,
        )
        .await;
    assert_eq!(j["link_id"].as_str(), Some(water.as_str()), "{j}");
    let (st, j) = w
        .patch("manager", "ref_item", &maths, json!({ "link_id": water }))
        .await;
    assert_eq!(
        (st, W::code(&j)),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("ref_item.link_kind")),
        "{j}"
    );
    // Clearing a link is always allowed.
    let (st, j) = w
        .patch("manager", "ref_item", &swim, json!({ "link_id": null }))
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // Readers never write a link.
    for who in READERS {
        let (st, j) = w
            .call(
                "POST",
                post,
                who,
                Some(item("activity", "HIKE", Some(&water))),
            )
            .await;
        assert!(
            st.is_client_error() && st != StatusCode::CREATED,
            "{who}: {st} {j}"
        );
    }
}

/// G101 rule: an archived item is never chosen as a new link; a link made before its target's archive stays, with
/// its label. Another agency's activity type is an unknown reference, and its own activities never see ours.
#[tokio::test]
async fn a_link_names_a_live_item_of_this_agency() {
    let Some(w) = world().await else { return };
    let water = w
        .create("manager", "ref_item", item("activity_type", "WATER", None))
        .await;
    let old = w
        .create("manager", "ref_item", item("activity_type", "OLD", None))
        .await;
    let swim = w
        .create("manager", "ref_item", item("activity", "SWIM", Some(&old)))
        .await;
    w.archive(&old).await;
    let post = "/v1/records/ref_item";
    w.refused(
        "POST",
        post,
        item("activity", "ROW", Some(&old)),
        "ref_item.link_archived",
    )
    .await;
    // The activity linked before the archive keeps its link and label; it can move to a live type, not back.
    let (_, j) = w
        .call(
            "GET",
            &format!("/v1/records/ref_item/{swim}"),
            "tutor",
            None,
        )
        .await;
    assert_eq!(
        (j["link_id"].as_str(), j["link_label"].as_str()),
        (Some(old.as_str()), Some("OLD label")),
        "{j}"
    );
    let (st, j) = w
        .patch("manager", "ref_item", &swim, json!({ "link_id": water }))
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = w
        .patch("manager", "ref_item", &swim, json!({ "link_id": old }))
        .await;
    assert_eq!(
        (st, W::code(&j)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("ref_item.link_archived")
        ),
        "{j}"
    );
    // Another agency: our type is an unknown reference to them, and their list holds none of ours.
    let (st, j) = w
        .call(
            "POST",
            post,
            "other",
            Some(item("activity", "SWIM", Some(&water))),
        )
        .await;
    assert_eq!(
        (st, W::code(&j)),
        (StatusCode::NOT_FOUND, Some("field.ref_not_found")),
        "{j}"
    );
    let by_type = fq(&json!({ "field": "link_id", "op": "eq", "value": water }));
    let (st, j) = w
        .call(
            "GET",
            &format!("/v1/records/ref_item?{by_type}"),
            "other",
            None,
        )
        .await;
    assert_eq!((st, codes(&j).len()), (StatusCode::OK, 0), "{j}");
}
