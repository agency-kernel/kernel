//! A list column through a declared 1:1 link (G-PCC-PW1): an org unit reads its site's city and area from its profile
//! (`read_model.lookups` with `field`), sorts and filters on them like on its own fields. Each value is read under the
//! reader's own view of the profiles, in the filter too, so a profile the reader may not see reads null and matches no
//! value: the filter never tells what a hidden profile holds.
#![cfg(feature = "testkit")]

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
    s: Shared,
    db: TestDb,
    tenant: TenantId,
    net: Uuid,
    site_a: Uuid,
    site_b: Uuid,
    manager: String,
    manager_a: String,
    coord_a: String,
    other_manager: String,
}

async fn world() -> Option<W> {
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
    let (m, ma, c) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.bootstrap_member(tenant, ActorId(m), net, "manager", &[net])
        .await;
    // a manager of the North site only: sees every unit, but only North's profile
    db.bootstrap_member(tenant, ActorId(ma), site_a, "manager", &[site_a])
        .await;
    db.bootstrap_member(tenant, ActorId(c), site_a, "coordinator", &[site_a])
        .await;
    let other = TenantId(Uuid::new_v4());
    db.add_tenant(other, true).await;
    let (other_site, om) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org(other, &[(other_site, None)]).await;
    db.bootstrap_member(other, ActorId(om), other_site, "manager", &[])
        .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let man = manifest::tutoring();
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
    let tok = |t: TenantId, a: Uuid| s.auth.issue(t, ActorId(a), 3600).unwrap();
    let (manager, manager_a, coord_a, other_manager) = (
        tok(tenant, m),
        tok(tenant, ma),
        tok(tenant, c),
        tok(other, om),
    );
    Some(W {
        s,
        db,
        tenant,
        net,
        site_a,
        site_b,
        manager,
        manager_a,
        coord_a,
        other_manager,
    })
}

impl W {
    async fn call(&self, path: &str, tok: &str) -> (StatusCode, J) {
        let req = Request::builder()
            .method("GET")
            .uri(path)
            .header("authorization", format!("Bearer {tok}"))
            .body(Body::empty())
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    /// The profile of `unit` with its city and area, written straight to the table.
    async fn profile(&self, unit: Uuid, city: &str, zone: &str) {
        self.db
            .exec(&format!(
                "INSERT INTO site_profiles (tenant_id, id, org_unit_id, city, zone) VALUES ('{}', '{}', '{unit}', \
                 '{city}', '{zone}');",
                self.tenant.0,
                Uuid::new_v4(),
            ))
            .await;
    }

    /// `(total, [(unit id, site_city)])` of an org unit list, asserting it answered.
    async fn units(&self, tok: &str, q: &str) -> (i64, Vec<(String, J)>) {
        let (st, j) = self.call(&format!("/v1/records/org_unit{q}"), tok).await;
        assert_eq!(st, StatusCode::OK, "{q}: {j}");
        let items = j["items"].as_array().unwrap();
        let rows = items
            .iter()
            .map(|x| {
                (
                    x["id"].as_str().unwrap().to_string(),
                    x["site_city"].clone(),
                )
            })
            .collect();
        (j["total"].as_i64().unwrap(), rows)
    }
}

/// A typed filter, percent-encoded for the query string.
fn enc(j: J) -> String {
    let mut out = String::new();
    for b in j.to_string().bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// G-PCC-PW1: a unit list reads its site's city from the unit's profile (a declared 1:1 link), sorts by it and filters
/// on it: `f.site_city` (eq), a typed `in` and `is_empty` (a unit without a profile), with totals that agree.
#[tokio::test]
async fn units_sort_and_filter_by_their_sites_city() {
    let Some(w) = world().await else { return };
    w.profile(w.site_a, "Lyon", "East").await;
    w.profile(w.site_b, "Brest", "West").await;
    let (a, b, net) = (
        w.site_a.to_string(),
        w.site_b.to_string(),
        w.net.to_string(),
    );

    let (_, rows) = w.units(&w.manager, "?sort=site_city").await;
    assert_eq!(
        rows,
        vec![
            (b.clone(), json!("Brest")),
            (a.clone(), json!("Lyon")),
            (net.clone(), J::Null)
        ],
        "G-PCC-PW1: each unit shows its site's city, sorted by it (no profile: null, last)"
    );
    let (st, j) = w
        .call("/v1/records/org_unit?f.site_city=Lyon", &w.manager)
        .await;
    assert_eq!(
        st,
        StatusCode::OK,
        "G-PCC-PW1: a unit list filters on its site's city: {j}"
    );
    let (total, rows) = w.units(&w.manager, "?f.site_city=Lyon").await;
    assert_eq!(
        (total, rows),
        (1, vec![(a.clone(), json!("Lyon"))]),
        "G-PCC-PW1: a unit list filters on its site's city"
    );
    let (total, rows) = w
        .units(
            &w.manager,
            &format!(
                "?sort=site_zone&filter={}",
                enc(json!({ "field": "site_zone", "op": "in", "values": ["East", "West"] }))
            ),
        )
        .await;
    assert_eq!(
        (total, rows.iter().map(|r| r.0.clone()).collect::<Vec<_>>()),
        (2, vec![a.clone(), b.clone()]),
        "G-PCC-PW1: a typed `in` on the site's area"
    );
    let (total, rows) = w
        .units(
            &w.manager,
            &format!(
                "?filter={}",
                enc(json!({ "field": "site_city", "op": "is_empty" }))
            ),
        )
        .await;
    assert_eq!(
        (total, rows),
        (1, vec![(net, J::Null)]),
        "a unit without a profile has no city"
    );
    // another agency's list reads none of ours, whatever it filters on
    let (total, _) = w.units(&w.other_manager, "?f.site_city=Lyon").await;
    assert_eq!(total, 0, "another tenant matches none of our profiles");
}

/// G-PCC-PW1: the city is read under the reader's own view of the profiles. A manager of North sees every unit but only
/// North's profile: South reads null, and a filter on South's city matches nothing, in the items and the total, so the
/// filter never tells a hidden profile's value. A coordinator sees only their unit.
#[tokio::test]
async fn a_profile_the_reader_cannot_see_matches_no_filter() {
    let Some(w) = world().await else { return };
    w.profile(w.site_a, "Lyon", "East").await;
    w.profile(w.site_b, "Brest", "West").await;
    let (a, b) = (w.site_a.to_string(), w.site_b.to_string());

    let (_, rows) = w.units(&w.manager_a, "?sort=name").await;
    let south = rows
        .iter()
        .find(|r| r.0 == b)
        .expect("the North manager sees the South unit");
    assert_eq!(
        south.1,
        J::Null,
        "G-PCC-PW1: a hidden profile's city reads null"
    );
    let (total, rows) = w.units(&w.manager_a, "?f.site_city=Brest").await;
    assert_eq!(
        (total, rows),
        (0, vec![]),
        "G-PCC-PW1: a filter on a hidden profile's city matches no unit"
    );
    let (total, _) = w
        .units(
            &w.manager_a,
            &format!(
                "?filter={}",
                enc(json!({ "field": "site_zone", "op": "in", "values": ["West"] }))
            ),
        )
        .await;
    assert_eq!(total, 0, "G-PCC-PW1: nor a typed term on its area");
    // the count endpoint (paging totals, tiles) answers alike
    let (st, j) = w
        .call("/v1/records/org_unit/count?f.site_city=Brest", &w.manager_a)
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        j["total"],
        json!(0),
        "G-PCC-PW1: a count over a hidden profile's city is 0"
    );
    let (_, j) = w
        .call("/v1/records/org_unit/count?f.site_city=Brest", &w.manager)
        .await;
    assert_eq!(j["total"], json!(1), "the network manager counts South");
    let (total, rows) = w.units(&w.manager_a, "?f.site_city=Lyon").await;
    assert_eq!(
        (total, rows),
        (1, vec![(a.clone(), json!("Lyon"))]),
        "their own site's city still matches"
    );
    let (total, rows) = w.units(&w.coord_a, "?f.site_city=Lyon").await;
    assert_eq!(
        (total, rows),
        (1, vec![(a, json!("Lyon"))]),
        "the coordinator filters within their unit"
    );
    let (total, _) = w.units(&w.coord_a, "?f.site_city=Brest").await;
    assert_eq!(total, 0, "nor does the coordinator match South");
}

/// G-PCC-PW1: a lookup reads its field's own type. Rooms are a number: 9 sorts before 10 (as text "10" would come
/// first), read as 9 not "9", and a range filters on the number; a flag reads as true or false and filters by `eq`. A
/// manager of North, who may not see South's profile, finds no South value whatever the range.
#[tokio::test]
async fn a_lookup_sorts_and_filters_as_its_fields_type() {
    let Some(w) = world().await else { return };
    w.profile(w.site_a, "Lyon", "East").await;
    w.profile(w.site_b, "Brest", "West").await;
    w.db.exec(&format!(
        "UPDATE site_profiles SET rooms_count = CASE org_unit_id WHEN '{a}' THEN 9 ELSE 10 END, \
         priority_area = (org_unit_id = '{a}') WHERE tenant_id = '{t}';",
        a = w.site_a,
        t = w.tenant.0,
    ))
    .await;
    let (a, b) = (w.site_a.to_string(), w.site_b.to_string());
    let read = |tok: String, q: String| {
        let w = &w;
        async move {
            let (st, j) = w.call(&format!("/v1/records/org_unit{q}"), &tok).await;
            assert_eq!(st, StatusCode::OK, "{q}: {j}");
            let rows = j["items"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|x| !x["site_rooms"].is_null())
                .map(|x| {
                    (
                        x["id"].as_str().unwrap().to_string(),
                        x["site_rooms"].clone(),
                        x["site_priority_area"].clone(),
                    )
                })
                .collect::<Vec<_>>();
            (j["total"].as_i64().unwrap(), rows)
        }
    };
    assert_eq!(
        read(w.manager.clone(), "?sort=site_rooms".into()).await.1,
        vec![
            (a.clone(), json!(9), json!(true)),
            (b.clone(), json!(10), json!(false))
        ],
        "G-PCC-PW1 a number lookup sorts as a number and reads its type"
    );
    let range = |from: i64| {
        format!(
            "?filter={}",
            enc(json!({ "field": "site_rooms", "op": "range", "from": from }))
        )
    };
    assert_eq!(
        read(w.manager.clone(), range(10)).await,
        (1, vec![(b.clone(), json!(10), json!(false))]),
        "G-PCC-PW1 a range filters on the number"
    );
    assert_eq!(
        read(w.manager.clone(), "?f.site_priority_area=true".into()).await,
        (1, vec![(a.clone(), json!(9), json!(true))]),
        "G-PCC-PW1 a flag lookup filters by eq"
    );
    assert_eq!(
        read(w.manager_a.clone(), range(0)).await,
        (1, vec![(a, json!(9), json!(true))]),
        "G-PCC-PW1 a hidden profile's number matches no range"
    );
}
