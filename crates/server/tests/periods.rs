//! Periods and holidays on the generic records edge (back office lane KD2: `packs/tutoring/blueprints/period.yaml`,
//! D7 + D8) over HTTP on a real database. Every member reads periods; managers write them everywhere, coordinators in
//! their scope; nobody else. One school year is current per org unit (also under concurrent writes); only school years
//! are current; a current year is unset before it is deleted; an archived period is read-only; the kind and the org
//! unit are fixed. Holidays filter by zone and dates. Another agency reads, writes and deletes none of ours. Every
//! refusal follows the positive case on the same data.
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

/// `coord_a`, `tutor`, `parent` and `child` are at site A, `coord_b` manages site B, `coord_n` coordinates the
/// whole network, the manager the network; `other` manages another agency.
const PEOPLE: [&str; 9] = [
    "manager", "coord_a", "coord_b", "coord_n", "remote_a", "tutor", "parent", "child", "other",
];
const READERS: [&str; 3] = ["tutor", "parent", "child"];

struct W {
    s: Shared,
    _db: TestDb,
    tenant: TenantId,
    net: Uuid,
    site_a: Uuid,
    site_b: Uuid,
    id: BTreeMap<&'static str, Uuid>,
    tok: BTreeMap<&'static str, String>,
}

async fn world() -> Option<W> {
    world_on(manifest::tutoring()).await
}

/// The tutoring pack with `(path, from, to)` replacements (each `from` must occur).
fn pack_with(edits: &[(&str, &str, &str)]) -> &'static manifest::Manifest {
    let src = manifest::tutoring_sources();
    let files: Vec<(&str, String)> = src
        .files
        .iter()
        .map(|(p, t)| {
            let mut t = t.to_string();
            for (path, from, to) in edits {
                if p == path {
                    assert!(t.contains(from), "{path} has no {from:?}");
                    t = t.replacen(from, to, 1);
                }
            }
            (*p, t)
        })
        .collect();
    let m = manifest::Manifest::from_sources(&manifest::Sources {
        files: files.iter().map(|(p, t)| (*p, t.as_str())).collect(),
    })
    .expect("patched pack");
    Box::leak(Box::new(m))
}

async fn world_on(man: &'static manifest::Manifest) -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site_a, site_b) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_org_named(
        tenant,
        &[
            (net, None, "Network"),
            (site_a, Some(net), "North"),
            (site_b, Some(net), "South"),
        ],
    )
    .await;
    let id: BTreeMap<&'static str, Uuid> = PEOPLE.iter().map(|k| (*k, Uuid::new_v4())).collect();
    for (who, unit, role, scope) in [
        ("manager", net, "manager", vec![]),
        ("coord_a", site_a, "coordinator", vec![site_a]),
        ("coord_b", site_b, "coordinator", vec![site_b]),
        ("remote_a", net, "remote_coordinator", vec![site_a]),
        ("coord_n", net, "coordinator", vec![net]),
        ("tutor", site_a, "tutor", vec![]),
        ("parent", site_a, "parent", vec![]),
        ("child", site_a, "learner", vec![]),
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
    // the settings are for the roles of `admin.roles`: the pack's coordinators
    let admins = [
        ("admin", tenant, net, Uuid::new_v4()),
        ("other_admin", other_tenant, other_site, Uuid::new_v4()),
    ];
    for (_, t, unit, a) in admins {
        db.bootstrap_member(t, ActorId(a), unit, "coordinator", &[unit])
            .await;
    }
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let s = Arc::new(AppState {
        kernel: Arc::new(db.kernel_on(clock.clone(), man)),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        test_clock,
        edge: Default::default(),
    });
    let mut tok = BTreeMap::new();
    for (who, t, _, a) in admins {
        tok.insert(who, s.auth.issue(t, ActorId(a), 3600).unwrap());
    }
    for who in PEOPLE {
        let t = if who == "other" { other_tenant } else { tenant };
        tok.insert(who, s.auth.issue(t, ActorId(id[who]), 3600).unwrap());
    }
    Some(W {
        s,
        _db: db,
        tenant,
        net,
        site_a,
        site_b,
        id,
        tok,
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

fn code(j: &J) -> Option<&str> {
    j["code"].as_str()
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

    async fn create(&self, who: &str, body: J) -> String {
        let (st, j) = self
            .call("POST", "/v1/records/period", who, Some(body.clone()))
            .await;
        assert_eq!(st, StatusCode::CREATED, "{who} creates {body}: {j}");
        j["id"].as_str().expect("id").to_string()
    }

    /// A PATCH with the version the manager reads first.
    async fn patch(&self, who: &str, id: &str, mut body: J) -> (StatusCode, J) {
        let path = format!("/v1/records/period/{id}");
        let (_, cur) = self.call("GET", &path, "manager", None).await;
        body["version"] = cur["version"].clone();
        self.call("PATCH", &path, who, Some(body)).await
    }

    fn year(&self, unit: Uuid, name: &str, starts: &str, ends: &str) -> J {
        json!({ "org_unit_id": unit, "kind": "school_year", "name": name, "code": name, "starts_on": starts,
                "ends_on": ends, "time_zone": "Europe/Paris" })
    }

    fn holiday(&self, unit: Uuid, name: &str, zone: &str, starts: &str, ends: &str) -> J {
        json!({ "org_unit_id": unit, "kind": "holiday", "name": name, "description": "School holiday",
                "starts_on": starts, "ends_on": ends, "time_zone": "Europe/Paris", "zone": zone,
                "scope": "national", "recurring": true })
    }
}

/// D7/D8 access: every member reads, managers write everywhere, a coordinator in their scope only, nobody else; the
/// archive command (the pages' delete) follows the same walls on the edge and on the command route.
#[tokio::test]
async fn who_writes_periods_and_holidays() {
    let Some(w) = world().await else { return };
    let year = w
        .create(
            "manager",
            w.year(w.net, "2026-2027", "2026-09-01", "2027-06-30"),
        )
        .await;
    let winter = w
        .create(
            "manager",
            w.holiday(w.net, "Winter", "A", "2027-02-06", "2027-02-21"),
        )
        .await;
    let site_term = w
        .create("coord_a", json!({ "org_unit_id": w.site_a, "kind": "term", "name": "Autumn", "starts_on": "2026-09-01", "ends_on": "2026-12-18", "time_zone": "Europe/Paris" }))
        .await;
    for who in ["manager", "coord_a", "coord_b", "tutor", "parent", "child"] {
        for id in [&year, &winter, &site_term] {
            let (st, j) = w
                .call("GET", &format!("/v1/records/period/{id}"), who, None)
                .await;
            assert_eq!(st, StatusCode::OK, "{who} reads {id}: {j}");
        }
    }
    // Nobody but a manager, or a coordinator in their scope, creates, edits or deletes.
    for who in READERS {
        let (st, j) = w
            .call(
                "POST",
                "/v1/records/period",
                who,
                Some(w.holiday(w.site_a, "Mine", "A", "2027-04-01", "2027-04-02")),
            )
            .await;
        assert_eq!(
            (st, code(&j)),
            (StatusCode::FORBIDDEN, Some("access.forbidden")),
            "period: {who} create: {j}"
        );
        let (st, j) = w.patch(who, &site_term, json!({ "name": "Renamed" })).await;
        assert_eq!(
            (st, code(&j)),
            (StatusCode::FORBIDDEN, Some("access.forbidden")),
            "{who} edit: {j}"
        );
        for path in [
            format!("/v1/records/period/{site_term}/archive"),
            format!("/v1/commands/periods/{site_term}/archive"),
        ] {
            let (st, j) = w.call("POST", &path, who, Some(json!({}))).await;
            assert_eq!(
                (st, code(&j)),
                (StatusCode::FORBIDDEN, Some("access.forbidden")),
                "{who} POST {path}: {j}"
            );
        }
    }
    // Coordinator B: outside site A, which they cannot name (an unknown reference) nor change.
    let (st, j) = w
        .call(
            "POST",
            "/v1/records/period",
            "coord_b",
            Some(w.holiday(w.site_a, "Theirs", "A", "2027-04-01", "2027-04-02")),
        )
        .await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::NOT_FOUND, Some("field.ref_not_found")),
        "coord_b creates at A: {j}"
    );
    let (st, j) = w
        .patch("coord_b", &site_term, json!({ "name": "Renamed" }))
        .await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::FORBIDDEN, Some("access.forbidden")),
        "coord_b edits A's: {j}"
    );
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/commands/periods/{site_term}/archive"),
            "coord_b",
            Some(json!({})),
        )
        .await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::FORBIDDEN, Some("access.forbidden")),
        "coord_b deletes A's: {j}"
    );
    w.create(
        "coord_b",
        w.holiday(w.site_b, "South fair", "B", "2027-05-01", "2027-05-01"),
    )
    .await;
    // A remote coordinator keeps those of the units they manage, and no others (access/grants.d/period.yaml).
    let theirs = w
        .create(
            "remote_a",
            w.holiday(w.site_a, "Remote fair", "A", "2027-05-03", "2027-05-03"),
        )
        .await;
    let (st, j) = w
        .patch("remote_a", &theirs, json!({ "name": "Renamed" }))
        .await;
    assert_eq!(st, StatusCode::OK, "A REMOTE COORDINATOR'S PERIOD: {j}");
    let body = w.holiday(w.site_b, "Not theirs", "B", "2027-05-04", "2027-05-04");
    let (st, j) = w
        .call("POST", "/v1/records/period", "remote_a", Some(body))
        .await;
    assert!(
        st.is_client_error(),
        "A PERIOD BEYOND THEIR UNITS: {st} {j}"
    );
    let (st, j) = w.patch("remote_a", &year, json!({ "name": "Mine" })).await;
    assert!(st.is_client_error(), "THE AGENCY'S YEAR CHANGED: {st} {j}");
    // The writers' own edits and delete pass; an archived period is read-only and keeps its row.
    let (st, j) = w
        .patch(
            "coord_a",
            &site_term,
            json!({ "description": "First term" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/commands/periods/{site_term}/archive"),
            "coord_a",
            Some(json!({})),
        )
        .await;
    assert_eq!(
        (st, j["record"]["status"].as_str()),
        (StatusCode::OK, Some("archived")),
        "{j}"
    );
    let (st, _) = w
        .patch("manager", &site_term, json!({ "name": "Back" }))
        .await;
    assert!(
        st.is_client_error(),
        "an archived period is read-only: {st}"
    );
    let (st, j) = w
        .call(
            "GET",
            &format!("/v1/records/period/{site_term}"),
            "tutor",
            None,
        )
        .await;
    assert_eq!(
        (st, j["status"].as_str()),
        (StatusCode::OK, Some("archived")),
        "{j}"
    );
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/records/period/{winter}/archive"),
            "manager",
            Some(json!({})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "manager archives on the edge: {j}");
    // The kind and the org unit are fixed.
    let (st, j) = w
        .patch("manager", &year, json!({ "kind": "holiday" }))
        .await;
    assert!(st.is_client_error(), "kind is fixed: {st} {j}");
    let (st, j) = w
        .patch("manager", &year, json!({ "org_unit_id": w.site_b }))
        .await;
    assert!(st.is_client_error(), "org unit is fixed: {st} {j}");
}

/// One current school year per org unit; only school years are current; a current year is unset before deletion.
#[tokio::test]
async fn one_current_school_year_per_unit() {
    let Some(w) = world().await else { return };
    let y1 = w
        .create(
            "manager",
            w.year(w.site_a, "2025-2026", "2025-09-01", "2026-06-30"),
        )
        .await;
    let y2 = w
        .create(
            "manager",
            w.year(w.site_a, "2026-2027", "2026-09-01", "2027-06-30"),
        )
        .await;
    let other_site = w
        .create(
            "manager",
            w.year(w.site_b, "South 2026-2027", "2026-09-01", "2027-06-30"),
        )
        .await;
    let (st, j) = w.patch("manager", &y1, json!({ "is_current": true })).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = w.patch("coord_a", &y2, json!({ "is_current": true })).await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::CONFLICT, Some("period.current_taken")),
        "a second current year set by update answers period.current_taken: {j}"
    );
    // Another unit has its own current year; the same year again is fine.
    let (st, j) = w
        .patch("manager", &other_site, json!({ "is_current": true }))
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = w
        .patch(
            "manager",
            &y1,
            json!({ "is_current": true, "name": "2025-2026 (current)" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // Created current while another is: refused too.
    let mut b = w.year(w.site_a, "2027-2028", "2027-09-01", "2028-06-30");
    b["is_current"] = json!(true);
    let (st, j) = w
        .call("POST", "/v1/records/period", "manager", Some(b))
        .await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::CONFLICT, Some("period.current_taken")),
        "{j}"
    );
    // Only a school year is current.
    let mut h = w.holiday(w.site_a, "Spring", "A", "2026-04-04", "2026-04-19");
    h["is_current"] = json!(true);
    let (st, j) = w
        .call("POST", "/v1/records/period", "manager", Some(h))
        .await;
    assert_eq!(
        (st, code(&j)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("period.current_kind")
        ),
        "a current holiday must be refused (only a school year is current): {j}"
    );
    // A current year is not deleted; unset, it is.
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/commands/periods/{y1}/archive"),
            "manager",
            Some(json!({})),
        )
        .await;
    assert_eq!(
        (st, code(&j)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("period.current_archived")
        ),
        "the current year must not be archived before it is unset: {j}"
    );
    let (st, j) = w
        .patch("manager", &y1, json!({ "is_current": false }))
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = w.patch("manager", &y2, json!({ "is_current": true })).await;
    assert_eq!(st, StatusCode::OK, "the year left current now: {j}");
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/commands/periods/{y1}/archive"),
            "manager",
            Some(json!({})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
}

/// Two writers making two different years current at once: at most one ends current (the rule reads and locks the
/// unit's school years, so the second write waits for or fails against the first).
#[tokio::test]
async fn concurrent_current_years_leave_at_most_one() {
    let Some(w) = world().await else { return };
    let mut ids = vec![];
    for (name, s, e) in [
        ("A", "2026-09-01", "2027-06-30"),
        ("B", "2027-09-01", "2028-06-30"),
    ] {
        ids.push(w.create("manager", w.year(w.site_a, name, s, e)).await);
    }
    for _ in 0..5 {
        let (ra, rb) = tokio::join!(
            w.patch("manager", &ids[0], json!({ "is_current": true })),
            w.patch("coord_a", &ids[1], json!({ "is_current": true })),
        );
        let filter = json!({ "and": [
            { "field": "org_unit_id", "op": "eq", "value": w.site_a },
            { "field": "is_current", "op": "eq", "value": true }
        ] });
        let (st, j) = w
            .call(
                "GET",
                &format!("/v1/records/period?{}", fq(&filter)),
                "manager",
                None,
            )
            .await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let current = j["items"].as_array().unwrap().len();
        assert!(
            current <= 1,
            "two current years after concurrent writes ({:?}, {:?}): {j}",
            ra.0,
            rb.0
        );
        // Reset for the next round.
        for id in &ids {
            let (st, j) = w.patch("manager", id, json!({ "is_current": false })).await;
            assert_eq!(st, StatusCode::OK, "{j}");
        }
    }
}

/// Concurrent creates of current school years in one unit: the rule passes for each (none sees the others'
/// uncommitted row), so the partial unique index `periods_one_current` decides: exactly one is created, every other
/// answers `period.current_taken` (409), never a 500 or `record.duplicate`. Another unit is not affected.
#[tokio::test]
async fn concurrent_current_creates_make_exactly_one() {
    let Some(w) = world().await else { return };
    for round in 0..4 {
        let body = |n: usize| {
            let mut b = w.year(
                w.site_a,
                &format!("Y{round}-{n}"),
                "2026-09-01",
                "2027-06-30",
            );
            b["is_current"] = json!(true);
            b
        };
        let post = |who, n| w.call("POST", "/v1/records/period", who, Some(body(n)));
        let (a, b, c, d) = tokio::join!(
            post("manager", 0),
            post("coord_a", 1),
            post("manager", 2),
            post("coord_a", 3)
        );
        let out = [a, b, c, d];
        let created: Vec<&J> = out
            .iter()
            .filter(|(st, _)| *st == StatusCode::CREATED)
            .map(|(_, j)| j)
            .collect();
        assert_eq!(
            created.len(),
            1,
            "round {round}: exactly one current year per unit: {out:?}"
        );
        for (st, j) in out.iter().filter(|(st, _)| *st != StatusCode::CREATED) {
            assert_eq!(
                (*st, code(j)),
                (StatusCode::CONFLICT, Some("period.current_taken")),
                "round {round}: the losing create answers period.current_taken: {j}"
            );
        }
        // The other unit still takes its own current year; then this round's year steps down for the next.
        if round == 0 {
            let mut b = w.year(w.site_b, "South", "2026-09-01", "2027-06-30");
            b["is_current"] = json!(true);
            w.create("manager", b).await;
        }
        let id = created[0]["id"].as_str().unwrap().to_string();
        let (st, j) = w
            .patch("manager", &id, json!({ "is_current": false }))
            .await;
        assert_eq!(st, StatusCode::OK, "{j}");
    }
}

/// Once a series runs in a period, its start and zone are fixed and its end only moves later (`period.in_use`,
/// 409); its other fields still change. Before any series, the same writes pass.
#[tokio::test]
async fn series_fix_a_periods_start_and_zone() {
    let Some(w) = world().await else { return };
    let y = w
        .create(
            "manager",
            w.year(w.site_a, "2026-2027", "2026-09-01", "2027-06-30"),
        )
        .await;
    // No series yet: every date moves.
    for b in [
        json!({ "starts_on": "2026-08-31", "ends_on": "2027-06-29", "time_zone": "Europe/Brussels" }),
        json!({ "starts_on": "2026-09-01", "ends_on": "2027-06-30", "time_zone": "Europe/Paris" }),
    ] {
        let (st, j) = w.patch("manager", &y, b).await;
        assert_eq!(st, StatusCode::OK, "{j}");
    }
    let series = json!({ "site_id": w.site_a, "provider_id": w.id["tutor"], "beneficiary_id": w.id["child"],
        "period_id": y, "title": "Maths", "starts_at": "2026-12-08T15:00:00Z", "time_zone": "Europe/Paris",
        "rrule": "FREQ=WEEKLY", "until_on": "2027-01-12", "duration_minutes": 60 });
    let (st, j) = w.call("POST", "/v1/series", "coord_a", Some(series)).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    for (who, b, field) in [
        ("manager", json!({ "starts_on": "2026-08-31" }), "starts_on"),
        ("coord_a", json!({ "starts_on": "2026-09-02" }), "starts_on"),
        (
            "manager",
            json!({ "time_zone": "Europe/Brussels" }),
            "time_zone",
        ),
        ("manager", json!({ "ends_on": "2027-06-29" }), "ends_on"),
        ("coord_a", json!({ "ends_on": null }), "ends_on"),
    ] {
        let (st, j) = w.patch(who, &y, b.clone()).await;
        let lock = if field == "ends_on" {
            "end lock"
        } else {
            "start and zone lock"
        };
        if field == "ends_on" && b["ends_on"].is_null() {
            // A cleared end is refused before the lock (a period always ends).
            assert_ne!(st, StatusCode::OK, "{b}: {j}");
            continue;
        }
        assert_eq!(
            (st, code(&j)),
            (StatusCode::CONFLICT, Some("period.in_use")),
            "{who} {b} under a series must be refused as period.in_use by the {lock}: {j}"
        );
        assert_eq!(j["params"]["field"], json!(field), "{j}");
    }
    // Widening, the same values again, and the other fields pass.
    for b in [
        json!({ "ends_on": "2027-07-14" }),
        json!({ "starts_on": "2026-09-01", "time_zone": "Europe/Paris", "ends_on": "2027-07-14" }),
        json!({ "name": "2026-2027 (extended)" }),
    ] {
        let (st, j) = w.patch("coord_a", &y, b.clone()).await;
        assert_eq!(
            st,
            StatusCode::OK,
            "{b} widens or keeps the period and passes: {j}"
        );
    }
    let (_, j) = w
        .call("GET", &format!("/v1/records/period/{y}"), "manager", None)
        .await;
    assert_eq!(j["ends_on"], json!("2027-07-14"), "{j}");
}

/// The scheduling module's list (`GET /v1/periods`) leaves archived periods out; the records edge still lists them
/// (the pages filter by status).
#[tokio::test]
async fn module_list_leaves_archived_periods_out() {
    let Some(w) = world().await else { return };
    let kept = w
        .create(
            "manager",
            w.year(w.site_a, "Kept", "2026-09-01", "2027-06-30"),
        )
        .await;
    let gone = w
        .create(
            "manager",
            w.year(w.site_a, "Gone", "2027-09-01", "2028-06-30"),
        )
        .await;
    let ids = |j: &J| -> Vec<String> {
        let items = j.as_array().or_else(|| j["items"].as_array()).unwrap();
        items
            .iter()
            .map(|p| p["id"].as_str().unwrap().to_string())
            .collect()
    };
    let (st, j) = w.call("GET", "/v1/periods", "manager", None).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert!(ids(&j).contains(&gone) && ids(&j).contains(&kept), "{j}");
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/commands/periods/{gone}/archive"),
            "manager",
            Some(json!({})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = w.call("GET", "/v1/periods", "coord_a", None).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // the kept year and its three terms: the archived one took its own along
    assert!(
        ids(&j).contains(&kept) && !ids(&j).contains(&gone),
        "the module list leaves the archived period out: {j}"
    );
    assert_eq!(ids(&j).len(), 4, "an archived year leaves its terms: {j}");
    let (_, j) = w.call("GET", "/v1/records/period", "manager", None).await;
    assert!(ids(&j).contains(&gone), "the edge still lists it: {j}");
}

/// Holidays as the calendar layer reads them: by zone, by date range, recurring ones; a one-day period is valid.
#[tokio::test]
async fn holidays_filter_by_zone_and_dates() {
    let Some(w) = world().await else { return };
    for (name, zone, s, e) in [
        ("Winter A", "A", "2027-02-06", "2027-02-21"),
        ("Winter B", "B", "2027-02-13", "2027-02-28"),
        ("Spring A", "A", "2027-04-03", "2027-04-18"),
        ("Bank holiday", "A", "2027-05-01", "2027-05-01"),
    ] {
        w.create("manager", w.holiday(w.net, name, zone, s, e))
            .await;
    }
    w.create(
        "manager",
        w.year(w.net, "2026-2027", "2026-09-01", "2027-06-30"),
    )
    .await;
    let filter = json!({ "and": [
        { "field": "kind", "op": "eq", "value": "holiday" },
        { "field": "zone", "op": "eq", "value": "A" },
        { "field": "starts_on", "op": "range", "from": "2027-02-01", "to": "2027-05-01" }
    ] });
    let (st, j) = w
        .call(
            "GET",
            &format!("/v1/records/period?{}&sort=starts_on", fq(&filter)),
            "child",
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let names: Vec<&str> = j["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Winter A", "Spring A"], "{j}");
    let (st, j) = w
        .call(
            "GET",
            "/v1/records/period?f.recurring=true&f.scope=national",
            "tutor",
            None,
        )
        .await;
    assert_eq!(
        (st, j["items"].as_array().map(Vec::len)),
        (StatusCode::OK, Some(4)),
        "{j}"
    );
    // An unknown scope or kind is refused.
    let mut bad = w.holiday(w.net, "X", "A", "2027-06-01", "2027-06-02");
    bad["scope"] = json!("galactic");
    let (st, j) = w
        .call("POST", "/v1/records/period", "manager", Some(bad))
        .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{j}");
    let mut bad = w.holiday(w.net, "X", "A", "2027-06-01", "2027-06-02");
    bad["kind"] = json!("semester");
    let (st, j) = w
        .call("POST", "/v1/records/period", "manager", Some(bad))
        .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{j}");
}

/// Another agency reads, edits and deletes none of our periods, lists none, and keeps its own codes.
#[tokio::test]
async fn another_agency_never_reaches_our_periods() {
    let Some(w) = world().await else { return };
    let year = w
        .create(
            "manager",
            w.year(w.net, "2026-2027", "2026-09-01", "2027-06-30"),
        )
        .await;
    let path = format!("/v1/records/period/{year}");
    let (st, j) = w.call("GET", &path, "other", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{j}");
    let (st, j) = w
        .call(
            "PATCH",
            &path,
            "other",
            Some(json!({ "version": 1, "name": "x" })),
        )
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{j}");
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/commands/periods/{year}/archive"),
            "other",
            Some(json!({})),
        )
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{j}");
    let (st, j) = w.call("GET", "/v1/records/period", "other", None).await;
    assert_eq!(
        (st, j["items"].as_array().map(Vec::len)),
        (StatusCode::OK, Some(0)),
        "{j}"
    );
    // Our org unit is not theirs to name (an unknown reference, like an id of none).
    let (st, j) = w
        .call(
            "POST",
            "/v1/records/period",
            "other",
            Some(w.year(w.net, "2026-2027", "2026-09-01", "2027-06-30")),
        )
        .await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::NOT_FOUND, Some("field.ref_not_found")),
        "another agency names our unit: {j}"
    );
    let (st, j) = w
        .call(
            "POST",
            "/v1/records/period",
            "manager",
            Some(w.year(Uuid::new_v4(), "Nowhere", "2026-09-01", "2027-06-30")),
        )
        .await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::NOT_FOUND, Some("field.ref_not_found")),
        "an org unit of none: {j}"
    );
}

/// kd2 #11 MUST: a series sits in a period whose org unit is its site or one of its ancestors, so whoever writes the
/// period sees every series in it and the `period.in_use` locks cannot be bypassed through a series of another
/// branch (a site-A year carrying a site-B series that site A's coordinator cannot see). Refused on create, as site
/// B's coordinator and as the network's coordinator who writes both sites, and on a change of the period or of the site (kernel
/// `ref_covers`, `field.ref_out_of_scope`); a network year takes series of every site.
#[tokio::test]
async fn a_series_sits_in_a_period_of_its_branch() {
    let Some(w) = world().await else { return };
    let ya = w
        .create(
            "manager",
            w.year(w.site_a, "North 2026-2027", "2026-09-01", "2027-06-30"),
        )
        .await;
    let yn = w
        .create(
            "manager",
            w.year(w.net, "Network 2026-2027", "2026-09-01", "2027-06-30"),
        )
        .await;
    // One hour each, so the same tutor and pupil never overlap.
    let series = |site: Uuid, period: &str, hour: u32| {
        json!({ "site_id": site, "provider_id": w.id["tutor"], "beneficiary_id": w.id["child"],
            "period_id": period, "title": "Maths", "starts_at": format!("2026-12-08T{hour:02}:00:00Z"), "time_zone": "Europe/Paris",
            "rrule": "FREQ=WEEKLY", "until_on": "2027-01-12", "duration_minutes": 60 })
    };
    // Positive first: a site's own year and the network's year take a series of that site.
    let mut made = BTreeMap::new();
    for (who, site, period, name, hour) in [
        ("coord_a", w.site_a, &ya, "a_in_a", 9),
        ("coord_b", w.site_b, &yn, "b_in_net", 11),
        ("coord_n", w.site_a, &ya, "a_in_a_by_coord_n", 13),
    ] {
        let (st, j) = w
            .call("POST", "/v1/series", who, Some(series(site, period, hour)))
            .await;
        assert_eq!(st, StatusCode::CREATED, "{name}: {j}");
        made.insert(
            name,
            j["series"]["id"]
                .as_str()
                .or(j["id"].as_str())
                .unwrap_or_else(|| panic!("series id in {j}"))
                .to_string(),
        );
    }
    // A site-B series in site A's year: refused for site B's coordinator (who reads every period) and for the
    // network's (who writes both sites).
    for who in ["coord_b", "coord_n"] {
        let (st, j) = w
            .call("POST", "/v1/series", who, Some(series(w.site_b, &ya, 15)))
            .await;
        assert_eq!(
            (st, code(&j), j["params"]["field"].as_str()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Some("field.ref_out_of_scope"),
                Some("period_id")
            ),
            "{who}: a site-B series in site A's year must be refused: {j}"
        );
    }
    // So site A's year carries only series its coordinator sees: the lock holds for them.
    let (st, j) = w
        .patch("coord_a", &ya, json!({ "starts_on": "2026-09-02" }))
        .await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::CONFLICT, Some("period.in_use")),
        "{j}"
    );
    // A change of the period or of the site is held to the same rule (the module never writes either after create,
    // so the kernel's own update answers here); the refusal names the field that was written.
    let ctx = kernel_api::RequestCtx::user(w.tenant, ActorId(w.id["coord_n"]));
    for (id, field, to) in [
        (
            &made["b_in_net"],
            "period_id",
            Uuid::parse_str(&ya).unwrap(),
        ),
        (&made["a_in_a"], "site_id", w.site_b),
    ] {
        let fields = w.versioned(id, field, to).await;
        let r = kernel_api::Records::update(
            &*w.s.kernel,
            &ctx,
            "series",
            kernel_api::RecordId(Uuid::parse_str(id).unwrap()),
            fields,
        )
        .await;
        assert_out_of_scope(r, field, "update");
    }
}

impl W {
    /// `field: to` with the series' current version (as the manager reads it).
    async fn versioned(&self, id: &str, field: &str, to: Uuid) -> kernel_api::Record {
        let (_, cur) = self
            .call("GET", &format!("/v1/records/series/{id}"), "manager", None)
            .await;
        kernel_api::Record::from([
            (
                "version".to_string(),
                kernel_api::Value::Int(cur["version"].as_i64().expect("version")),
            ),
            (field.to_string(), kernel_api::Value::Uuid(to)),
        ])
    }
}

/// A kernel write that moved a series out of its period's branch answers `field.ref_out_of_scope` naming `field`.
fn assert_out_of_scope(r: kernel_api::PortResult<kernel_api::Record>, field: &str, how: &str) {
    match r {
        Err(kernel_api::PortError::Invalid(r)) => assert_eq!(
            (
                r.code.as_str(),
                r.params.get("field").and_then(|v| v.as_str())
            ),
            ("field.ref_out_of_scope", Some(field)),
            "{field} {how}: a series moved out of its period's branch must be refused: {r:?}"
        ),
        other => panic!(
            "{field} {how}: a series moved out of its period's branch must be refused, got {other:?}"
        ),
    }
}

/// REV S1 (kd2 #11 follow-up): `ref_covers` answers only after the create condition, so a site outside the caller's
/// reach and an id of no unit answer alike (never `field.ref_out_of_scope`, which would tell that a uuid is a unit
/// under the period's unit).
#[tokio::test]
async fn a_series_site_outside_reach_tells_nothing() {
    let Some(w) = world().await else { return };
    let yn = w
        .create(
            "manager",
            w.year(w.net, "Network 2026-2027", "2026-09-01", "2027-06-30"),
        )
        .await;
    let mut answers = vec![];
    for site in [w.site_b, Uuid::new_v4()] {
        let body = json!({ "site_id": site, "provider_id": w.id["tutor"], "beneficiary_id": w.id["child"],
            "period_id": yn, "title": "Maths", "starts_at": "2026-12-08T15:00:00Z", "time_zone": "Europe/Paris",
            "rrule": "FREQ=WEEKLY", "until_on": "2027-01-12", "duration_minutes": 60 });
        let (st, j) = w.call("POST", "/v1/series", "coord_a", Some(body)).await;
        assert_ne!(
            code(&j),
            Some("field.ref_out_of_scope"),
            "a site outside the caller's reach must not answer the branch check: {j}"
        );
        answers.push((st, code(&j).map(str::to_string)));
    }
    assert_eq!(
        answers[0], answers[1],
        "another site and an id of no unit answer alike"
    );
}

/// REV S2 (kd2 #11 follow-up): a command that moves the unit is held to `ref_covers` too. The tutoring pack has no
/// such command, so a patched pack adds one to series (`relocate`, fields: [site_id]).
#[tokio::test]
async fn a_command_keeps_a_series_in_its_periods_branch() {
    const SERIES: &str = "packs/tutoring/blueprints/series.yaml";
    let relocate = pack_with(&[
        (
            "packs/tutoring/modules/scheduling.yaml",
            "  commands: [occurrence.cancel,",
            "  commands: [series.relocate, occurrence.cancel,",
        ),
        (
            SERIES,
            "locks:\n  - { fields: [engagement_id, delivery_mode], when: \"true\" }\n",
            "commands:\n  relocate: { label: command.period.archive, from: [active], to: active, by: [user], fields: [site_id] }\nlocks:\n  - { fields: [engagement_id, delivery_mode], when: \"true\" }\n",
        ),
    ]);
    let Some(w) = world_on(relocate).await else {
        return;
    };
    let ya = w
        .create(
            "manager",
            w.year(w.site_a, "North 2026-2027", "2026-09-01", "2027-06-30"),
        )
        .await;
    let yn = w
        .create(
            "manager",
            w.year(w.net, "Network 2026-2027", "2026-09-01", "2027-06-30"),
        )
        .await;
    let mut ids = vec![];
    for (period, hour) in [(&ya, 9), (&yn, 11)] {
        let body = json!({ "site_id": w.site_a, "provider_id": w.id["tutor"], "beneficiary_id": w.id["child"],
            "period_id": period, "title": "Maths", "starts_at": format!("2026-12-08T{hour:02}:00:00Z"),
            "time_zone": "Europe/Paris", "rrule": "FREQ=WEEKLY", "until_on": "2027-01-12", "duration_minutes": 60 });
        let (st, j) = w.call("POST", "/v1/series", "coord_n", Some(body)).await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        ids.push(j["series"]["id"].as_str().expect("series id").to_string());
    }
    let ctx = kernel_api::RequestCtx::user(w.tenant, ActorId(w.id["coord_n"]));
    let run = |id: &str, fields: kernel_api::Record| {
        let id = kernel_api::RecordId(Uuid::parse_str(id).unwrap());
        let k = w.s.kernel.clone();
        async move {
            kernel_api::Records::command(
                &*k,
                &ctx,
                "series",
                id,
                "relocate",
                kernel_api::Record::new(),
                fields,
            )
            .await
        }
    };
    // Positive first: in the network's year, the series moves to site B.
    let f = w.versioned(&ids[1], "site_id", w.site_b).await;
    run(&ids[1], f)
        .await
        .expect("a series of the network's year moves to another site");
    // In site A's year, it does not.
    let f = w.versioned(&ids[0], "site_id", w.site_b).await;
    assert_out_of_scope(run(&ids[0], f).await, "site_id", "command");
}

/// The tutoring pack ties a series' period to its site's branch (`ref_covers`, kd2 #11): the declaration the
/// kernel's check reads.
#[test]
fn series_period_declares_its_branch() {
    let m = manifest::tutoring();
    let f = m
        .blueprint("series")
        .and_then(|b| b.field("period_id"))
        .expect("series.period_id");
    assert_eq!(
        (
            f.ref_to.as_deref(),
            f.ref_covers
                .as_ref()
                .map(|c| (c.target.as_str(), c.unit.as_str()))
        ),
        (Some("period"), Some(("org_unit_id", "site_id"))),
        "series.period_id must declare ref_covers (period's org_unit_id over the series' site_id)"
    );
}

/// kd2 #11 SHOULD: a row's `edit` flag leaves out a `later` lock (its fields may still move later: the write answers
/// when one moves earlier). With only the dates updatable, a period with a series stays editable: start and zone are
/// locked, the end may still widen, and the widening passes.
#[tokio::test]
async fn a_later_lock_leaves_the_row_editable() {
    const PERIOD: &str = "packs/tutoring/blueprints/period.yaml";
    let only_dates = pack_with(&[(
        PERIOD,
        "update:\n  fields: [name, code, description, starts_on, ends_on, time_zone, closed_days, is_current, target, zone, scope, recurring]",
        "update:\n  fields: [starts_on, ends_on, time_zone]",
    )]);
    let Some(w) = world_on(only_dates).await else {
        return;
    };
    let y = w
        .create(
            "manager",
            w.year(w.site_a, "2026-2027", "2026-09-01", "2027-06-30"),
        )
        .await;
    let series = json!({ "site_id": w.site_a, "provider_id": w.id["tutor"], "beneficiary_id": w.id["child"],
        "period_id": y, "title": "Maths", "starts_at": "2026-12-08T15:00:00Z", "time_zone": "Europe/Paris",
        "rrule": "FREQ=WEEKLY", "until_on": "2027-01-12", "duration_minutes": 60 });
    let (st, j) = w.call("POST", "/v1/series", "coord_a", Some(series)).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let (st, j) = w
        .call("GET", &format!("/v1/records/period/{y}"), "coord_a", None)
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        j["_can"]["edit"],
        json!(true),
        "a later lock keeps the row editable (its end may still widen): {j}"
    );
    let (st, j) = w
        .patch("coord_a", &y, json!({ "ends_on": "2027-07-14" }))
        .await;
    assert_eq!(st, StatusCode::OK, "the end widens: {j}");
}

async fn period_status(w: &W, id: &str) -> String {
    let (_, j) = w
        .call("GET", &format!("/v1/records/period/{id}"), "manager", None)
        .await;
    j["status"].as_str().unwrap_or_default().to_string()
}

/// G-PCC-PW3: a period leaves "planned" by hand. A manager opens a school year, starts its closing and closes it,
/// each step from its one state only; a coordinator does the same within their own site, never another's; a reader
/// may not.
#[tokio::test]
async fn a_period_moves_from_planned_to_closed_by_its_commands() {
    let Some(w) = world().await else { return };
    let year = w
        .create(
            "manager",
            w.year(w.net, "2027-2028", "2027-09-01", "2028-07-05"),
        )
        .await;
    assert_eq!(
        period_status(&w, &year).await,
        "planned",
        "PW3: A NEW YEAR IS PLANNED"
    );
    // a step from another state is refused, and changes nothing
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/commands/periods/{year}/close"),
            "manager",
            Some(json!({})),
        )
        .await;
    assert!(
        st.is_client_error(),
        "PW3: CLOSE BEFORE OPEN REFUSED: {st} {j}"
    );
    assert_eq!(period_status(&w, &year).await, "planned");
    for (cmd, to) in [
        ("open", "open"),
        ("close", "closing"),
        ("conclude", "closed"),
    ] {
        let (st, j) = w
            .call(
                "POST",
                &format!("/v1/commands/periods/{year}/{cmd}"),
                "manager",
                Some(json!({})),
            )
            .await;
        assert!(st.is_success(), "PW3: MANAGER RUNS {cmd}: {st} {j}");
        assert_eq!(
            period_status(&w, &year).await,
            to,
            "PW3: {cmd} MOVES THE YEAR TO {to}"
        );
    }
    // a coordinator opens a period of their own site, not of another site; a reader opens none
    let term = w
        .create(
            "manager",
            w.year(w.site_a, "Site A term", "2027-09-01", "2027-12-20"),
        )
        .await;
    for who in ["coord_b", "tutor"] {
        let (st, j) = w
            .call(
                "POST",
                &format!("/v1/commands/periods/{term}/open"),
                who,
                Some(json!({})),
            )
            .await;
        assert_eq!(
            st,
            StatusCode::FORBIDDEN,
            "PW3: {who} MAY NOT OPEN SITE A's PERIOD: {j}"
        );
    }
    assert_eq!(period_status(&w, &term).await, "planned");
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/commands/periods/{term}/open"),
            "coord_a",
            Some(json!({})),
        )
        .await;
    assert!(
        st.is_success(),
        "PW3: coord_a OPENS ITS SITE's PERIOD: {st} {j}"
    );
    assert_eq!(period_status(&w, &term).await, "open");
}

impl W {
    /// The terms of school year `id`, in order: name, first and last day.
    async fn terms(&self, who: &str, id: &str) -> Vec<(String, String, String)> {
        let path = format!("/v1/records/period?f.school_year_id={id}&sort=starts_on");
        let (st, j) = self.call("GET", &path, who, None).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let t = |r: &J, f: &str| r[f].as_str().unwrap().to_string();
        j["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                assert_eq!(
                    (r["kind"].as_str(), r["time_zone"].as_str()),
                    (Some("term"), Some("Europe/Paris")),
                    "{r}"
                );
                (t(r, "name"), t(r, "starts_on"), t(r, "ends_on"))
            })
            .collect()
    }

    async fn set(&self, who: &str, key: &str, value: J) -> (StatusCode, J) {
        let (_, doc) = self.call("GET", "/v1/settings", who, None).await;
        let body = json!({ "version": doc["version"], "values": { key: value } });
        self.call("PATCH", "/v1/settings", who, Some(body)).await
    }
}

fn terms(v: &[(&str, &str, &str)]) -> Vec<(String, String, String)> {
    v.iter()
        .map(|(n, a, z)| (n.to_string(), a.to_string(), z.to_string()))
        .collect()
}

/// A school year is created with its terms, cut to its own dates, by either route and only then; each agency's own
/// terms apply to its own years.
#[tokio::test]
async fn a_school_year_makes_its_terms_once() {
    let Some(w) = world().await else { return };
    let year = |unit| w.year(unit, "2026-2027", "2026-09-03", "2027-07-05");
    let id = w.create("manager", year(w.net)).await;
    let pack = terms(&[
        ("T1", "2026-09-03", "2026-12-31"),
        ("T2", "2027-01-01", "2027-03-31"),
        ("T3", "2027-04-01", "2027-07-05"),
    ]);
    assert_eq!(
        w.terms("tutor", &id).await,
        pack,
        "a school year is created without its terms"
    );
    // a later write of the year makes none again
    let (st, j) = w
        .patch("manager", &id, json!({ "name": "This year" }))
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(w.terms("manager", &id).await, pack);
    // a term and a holiday have none of their own
    let (_, j) = w
        .call("GET", "/v1/records/period/count", "manager", None)
        .await;
    assert_eq!(j["total"], json!(4), "{j}");
    let hol = w.holiday(w.net, "Winter", "A", "2027-02-06", "2027-02-21");
    let hol = w.create("manager", hol).await;
    assert!(w.terms("manager", &hol).await.is_empty());

    // another agency: two halves, the first over new year; ours is unchanged
    let halves = json!([
        { "name": "First half", "starts": "08-16", "ends": "01-31" },
        { "name": "Second half", "starts": "02-01", "ends": "07-15" },
    ]);
    let (st, j) = w.set("other_admin", "period.terms", halves).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (_, units) = w.call("GET", "/v1/records/org_unit", "other", None).await;
    let unit: Uuid = units["items"][0]["id"].as_str().unwrap().parse().unwrap();
    let theirs = w.create("other", year(unit)).await;
    assert_eq!(
        w.terms("other", &theirs).await,
        terms(&[
            ("First half", "2026-09-03", "2027-01-31"),
            ("Second half", "2027-02-01", "2027-07-05"),
        ]),
        "a new year follows another agency's terms"
    );
    assert_eq!(w.terms("manager", &id).await, pack);

    // the scheduling route makes them too
    let mut body = w.year(w.site_a, "2027-2028", "2027-09-01", "2028-06-30");
    body.as_object_mut().unwrap().remove("code");
    let (st, j) = w.call("POST", "/v1/periods", "coord_a", Some(body)).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    assert_eq!(w.terms("coord_a", j["id"].as_str().unwrap()).await.len(), 3);

    // terms that overlap, that are not days of every year or whose name is over the declared limit are no setting
    for bad in [
        json!([{ "name": "A", "starts": "09-01", "ends": "12-31" }, { "name": "B", "starts": "12-01", "ends": "03-31" }]),
        json!([{ "name": "A", "starts": "02-29", "ends": "12-31" }]),
        json!([{ "name": " ", "starts": "09-01", "ends": "12-31" }]),
        json!([{ "name": "x".repeat(121), "starts": "09-01", "ends": "12-31" }]),
    ] {
        let (st, j) = w.set("admin", "period.terms", bad.clone()).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{bad} is stored: {j}");
    }
}

/// A year refused for its own reasons leaves no term behind, and only a term names a school year.
#[tokio::test]
async fn a_refused_year_leaves_no_term() {
    let Some(w) = world().await else { return };
    let year = w.year(w.net, "2026-2027", "2026-09-01", "2027-06-30");
    let id = w.create("manager", year.clone()).await;
    // the same code again, whatever its unit: one code, one period of the agency
    let again = w.year(w.site_a, "2026-2027", "2026-09-01", "2027-06-30");
    let (st, j) = w
        .call("POST", "/v1/records/period", "manager", Some(again))
        .await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::CONFLICT, Some("record.duplicate")),
        "two periods of an agency share a code: {j}"
    );
    let (_, j) = w
        .call("GET", "/v1/records/period/count", "manager", None)
        .await;
    assert_eq!(j["total"], json!(4), "{j}");
    let (_, units) = w.call("GET", "/v1/records/org_unit", "other", None).await;
    let unit: Uuid = units["items"][0]["id"].as_str().unwrap().parse().unwrap();
    // another agency has its own codes
    w.create(
        "other",
        w.year(unit, "2026-2027", "2026-09-01", "2027-06-30"),
    )
    .await;
    let mut hol = w.holiday(w.net, "Winter", "A", "2027-02-06", "2027-02-21");
    hol["school_year_id"] = json!(id);
    let (st, j) = w
        .call("POST", "/v1/records/period", "manager", Some(hol))
        .await;
    assert_eq!(
        (st, code(&j)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("period.year_of_term")
        ),
        "{j}"
    );
}

/// A term hangs on a school year of its own unit only: its keeper can always archive the year, whatever others wrote.
#[tokio::test]
async fn a_term_joins_a_school_year_of_its_own_unit() {
    let Some(w) = world().await else { return };
    let ours = w
        .create(
            "coord_a",
            w.year(w.site_a, "2026-2027", "2026-09-01", "2027-06-30"),
        )
        .await;
    let term = |unit: Uuid, name: &str, of: &str| {
        let mut t = w.year(unit, name, "2027-07-01", "2027-07-31");
        t["kind"] = json!("term");
        t["school_year_id"] = json!(of);
        t
    };
    let post =
        async |who: &str, body: J| w.call("POST", "/v1/records/period", who, Some(body)).await;
    let (st, j) = post("coord_b", term(w.site_b, "theirs", &ours)).await;
    assert_eq!(
        (st, code(&j)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("period.year_of_unit")
        ),
        "a term hangs on the year of another unit: {j}"
    );
    let hol = w.holiday(w.site_a, "Winter", "A", "2027-02-06", "2027-02-21");
    let hol = w.create("coord_a", hol).await;
    let (st, j) = post("coord_a", term(w.site_a, "of a holiday", &hol)).await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::NOT_FOUND, Some("field.ref_not_found")),
        "a term belongs to a holiday: {j}"
    );
    // one more term of one's own year, by hand; then the year goes with all four
    w.create("coord_a", term(w.site_a, "Summer", &ours)).await;
    assert_eq!(w.terms("coord_a", &ours).await.len(), 4);
    let (_, cur) = w
        .call(
            "GET",
            &format!("/v1/records/period/{ours}"),
            "coord_a",
            None,
        )
        .await;
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/records/period/{ours}/archive"),
            "coord_a",
            Some(json!({ "version": cur["version"] })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
}

/// A term's name fits the period it names, however long a screen label may be: a longer one would refuse every year.
#[tokio::test]
async fn a_term_name_fits_the_period_it_names() {
    let pack = pack_with(&[(
        "packs/tutoring/config.yaml",
        "  admin.roles: [coordinator]\n",
        "  admin.roles: [coordinator]\n  screens.label_max_length: 300\n",
    )]);
    let Some(w) = world_on(pack).await else {
        return;
    };
    let named = |n: usize| json!([{ "name": "x".repeat(n), "starts": "09-01", "ends": "12-31" }]);
    let (st, j) = w.set("admin", "period.terms", named(121)).await;
    assert_eq!(
        st,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a term name longer than a period's is stored: {j}"
    );
    let (st, j) = w.set("admin", "period.terms", named(120)).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let y = w.year(w.net, "2026-2027", "2026-09-03", "2027-07-05");
    w.create("manager", y).await;
}

/// The target is set by the roles the pack names, managers in this one; a coordinator keeps the rest of a period, and
/// sends the target back unchanged without a refusal. Nobody who edits the agency's settings changes who sets it.
#[tokio::test]
async fn only_the_named_roles_set_a_target() {
    let Some(w) = world().await else { return };
    let year = |n: &str| {
        let mut y = w.year(w.site_a, n, "2026-09-01", "2027-06-30");
        y["target"] = json!(120);
        y
    };
    let id = w.create("manager", year("2026-2027")).await;
    let refused = |(st, j): (StatusCode, J)| {
        assert_eq!(
            (st, code(&j), j["params"]["field"].as_str()),
            (
                StatusCode::FORBIDDEN,
                Some("field.role_only"),
                Some("target")
            ),
            "a coordinator sets a target: {j}"
        );
    };
    refused(w.patch("coord_a", &id, json!({ "target": 5 })).await);
    refused(w.patch("coord_a", &id, json!({ "target": null })).await);
    refused(
        w.call("POST", "/v1/records/period", "coord_a", Some(year("b")))
            .await,
    );
    let (st, j) = w
        .patch("coord_a", &id, json!({ "name": "Ours", "target": 120 }))
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = w.patch("manager", &id, json!({ "target": 5 })).await;
    assert_eq!((st, &j["target"]), (StatusCode::OK, &json!(5)), "{j}");
    let roles = json!(["manager", "coordinator"]);
    let (st, j) = w.set("admin", "period.target_roles", roles).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{j}");

    // a pack that names its coordinators too
    let pack = pack_with(&[(
        "packs/tutoring/config.yaml",
        "  admin.roles: [coordinator]\n",
        "  admin.roles: [coordinator]\n  period.target_roles: [manager, coordinator]\n",
    )]);
    let Some(w) = world_on(pack).await else {
        return;
    };
    let mut y = w.year(w.site_a, "2026-2027", "2026-09-01", "2027-06-30");
    y["target"] = json!(7);
    w.create("coord_a", y).await;
}

/// "This term" and "this school year" are the agency's own: the period of its calendar that holds today, the one of
/// the highest unit first, both its days included; with none, nothing matches.
#[tokio::test]
async fn a_relative_span_follows_the_agencys_calendar() {
    let Some(w) = world().await else { return };
    // the agencies keep the default `tenant.time_zone`, UTC
    let today = SystemClock.now(w.tenant).date_naive();
    let day = |n: i64| (today + chrono::TimeDelta::days(n)).to_string();
    let (_, units) = w.call("GET", "/v1/records/org_unit", "other", None).await;
    let theirs: Uuid = units["items"][0]["id"].as_str().unwrap().parse().unwrap();
    for (who, unit) in [("manager", w.net), ("other", theirs)] {
        for (name, n) in [("before", -11), ("first", -10), ("last", 10), ("after", 11)] {
            let h = w.holiday(unit, name, "A", &day(n), &day(n));
            w.create(who, h).await;
        }
    }
    let within = async |who: &str, span: &str| -> Vec<String> {
        let f = json!({ "and": [
            { "field": "kind", "op": "eq", "value": "holiday" },
            { "field": "starts_on", "op": "relative", "span": span },
        ]});
        let path = format!("/v1/records/period?sort=starts_on&filter={}", enc(f));
        let (st, j) = w.call("GET", &path, who, None).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let items = j["items"].as_array().unwrap();
        items
            .iter()
            .map(|r| r["name"].as_str().unwrap().to_string())
            .collect()
    };
    let term = |unit: Uuid, code: &str, a: i64, z: i64| {
        let mut t = w.year(unit, code, &day(a), &day(z));
        t["kind"] = json!("term");
        t
    };
    // no term holds today
    assert!(within("manager", "this_term").await.is_empty());
    w.create("manager", term(w.net, "past", -40, -1)).await;
    assert!(within("manager", "this_term").await.is_empty());
    // a site's own term, then the network's: the network speaks for the agency
    w.create("manager", term(w.site_a, "site", -11, 11)).await;
    assert_eq!(within("tutor", "this_term").await.len(), 4);
    let net = w.create("manager", term(w.net, "net", -10, 10)).await;
    assert_eq!(
        within("tutor", "this_term").await,
        ["first", "last"],
        "the highest unit's term is not the agency's"
    );
    // another agency has its own, and none of ours
    assert!(
        within("other", "this_term").await.is_empty(),
        "another agency's term is read"
    );
    w.create("other", term(theirs, "net", -11, 0)).await;
    assert_eq!(within("other", "this_term").await, ["before", "first"]);
    // a term is no school year
    assert!(within("manager", "this_school_year").await.is_empty());
    // an archived term is out of the calendar
    let path = format!("/v1/records/period/{net}/archive");
    let (_, cur) = w
        .call("GET", &format!("/v1/records/period/{net}"), "manager", None)
        .await;
    let body = json!({ "version": cur["version"] });
    let (st, j) = w.call("POST", &path, "manager", Some(body)).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        within("tutor", "this_term").await.len(),
        4,
        "an archived term is still the agency's"
    );
    let (_, meta) = w.call("GET", "/v1/meta/period", "tutor", None).await;
    let spans = meta["list"]["spans"].as_array().unwrap();
    assert!(spans.contains(&json!("this_term")) && spans.contains(&json!("this_school_year")));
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

/// The holidays a manager enters close their days (k-holidays-close-days): for the units below theirs, in their zone,
/// each year when they recur; for a series and a single session alike, whoever plans it.
#[tokio::test]
async fn holidays_close_the_days_of_the_sites_they_cover() {
    let Some(w) = world().await else { return };
    w.s.test_clock
        .set(w.tenant, "2027-01-02T10:00:00Z".parse().unwrap());
    let year = w.year(w.site_a, "2026-2027", "2026-09-01", "2027-06-30");
    let year = w.create("manager", year).await;
    w._db
        .exec(&format!(
            "INSERT INTO site_profiles (tenant_id, id, org_unit_id, zone) VALUES ('{}', '{}', '{}', 'a ')",
            w.tenant.0,
            Uuid::now_v7(),
            w.site_a
        ))
        .await;
    let day = |unit: Uuid, name: &str, zone: J, on: &str, recurring: bool| {
        let mut h = w.holiday(unit, name, "A", on, on);
        h["zone"] = zone;
        h["recurring"] = json!(recurring);
        h
    };
    let none = J::Null;
    for h in [
        day(w.net, "Each year", none.clone(), "2025-01-11", true),
        day(w.net, "Zone A", json!("A"), "2027-01-18", false),
        day(w.net, "Zone B", json!("B"), "2027-01-25", false),
        day(
            w.site_b,
            "The other school",
            none.clone(),
            "2027-02-01",
            false,
        ),
        day(w.site_a, "Its own", none.clone(), "2027-02-08", false),
    ] {
        w.create("manager", h).await;
    }
    let gone = day(w.net, "Archived", none, "2027-02-15", false);
    let gone = w.create("manager", gone).await;
    let path = format!("/v1/commands/periods/{gone}/archive");
    let (st, j) = w.call("POST", &path, "manager", Some(json!({}))).await;
    assert!(st.is_success(), "{j}");
    // Read one page after the other: here each holds one holiday.
    w._db
        .exec(&format!(
            "INSERT INTO config_values (tenant_id, id, key, value) VALUES ('{}', '{}', 'period.list_max', '1')",
            w.tenant.0,
            Uuid::now_v7()
        ))
        .await;
    // A coordinator of the school alone, who reads neither the network's unit nor anything of the other school.
    let series = async |hour: &str, policy: &str| {
        let b = json!({ "site_id": w.site_a, "provider_id": w.id["tutor"], "beneficiary_id": w.id["child"],
            "period_id": year, "title": "Maths", "starts_at": format!("2027-01-04T{hour}:00:00Z"),
            "time_zone": "Europe/Paris", "rrule": "FREQ=WEEKLY", "duration_minutes": 60,
            "until_on": "2027-02-26", "closed_day_policy": policy });
        let (st, j) = w.call("POST", "/v1/series", "coord_a", Some(b)).await;
        assert_eq!(
            st,
            StatusCode::CREATED,
            "who cannot read the unit above cannot plan: {j}"
        );
        j["occurrences"].as_array().unwrap().clone()
    };
    let days = |all: &[J]| {
        let mut d: Vec<String> = all
            .iter()
            .map(|o| o["starts_at"].as_str().unwrap()[..10].to_string())
            .collect();
        d.sort();
        d
    };
    let planned = series("16", "skip").await;
    let on = days(&planned);
    for (day, runs, why) in [
        (
            "2027-01-11",
            false,
            "a holiday that recurs is forgotten the year after",
        ),
        (
            "2027-01-18",
            false,
            "a holiday of the school's zone is worked",
        ),
        (
            "2027-01-25",
            true,
            "a holiday of another zone closes the school",
        ),
        (
            "2027-02-01",
            true,
            "a holiday of another school closes this one",
        ),
        ("2027-02-08", false, "a school's own holiday is worked"),
        ("2027-02-15", true, "an archived holiday closes its days"),
    ] {
        assert_eq!(on.contains(&day.to_string()), runs, "{why}: {on:?}");
    }
    assert_eq!(on.len(), 5);
    assert_eq!(series("09", "allow").await.len(), 8);
    // A single session, and one moved, the same.
    let one = async |on: &str, allow: bool| {
        let b = json!({ "site_id": w.site_a, "provider_id": w.id["tutor"], "beneficiary_id": w.id["child"],
            "title": "Once", "starts_at": format!("{on}T12:00:00Z"), "ends_at": format!("{on}T13:00:00Z"),
            "delivery_mode": "in_person", "allow_closed_day": allow });
        w.call("POST", "/v1/occurrences", "coord_a", Some(b)).await
    };
    for (on, closed) in [
        ("2027-01-11", true),
        ("2027-01-18", true),
        ("2027-01-25", false),
        ("2027-02-08", true),
        ("2027-02-15", false),
        ("2028-01-11", true),
    ] {
        let (st, j) = one(on, false).await;
        assert_eq!(
            code(&j) == Some("occurrence.closed_day"),
            closed,
            "a session on {on}: {st} {j}"
        );
    }
    let (st, j) = one("2027-01-11", true).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let path = format!(
        "/v1/occurrences/{}/edit",
        planned[0]["id"].as_str().unwrap()
    );
    let to = json!({ "scope": "this", "date": "2027-01-18" });
    let (_, j) = w.call("POST", &path, "coord_a", Some(to)).await;
    assert_eq!(
        code(&j),
        Some("occurrence.closed_day"),
        "a session moves onto a holiday: {j}"
    );
}

/// A closed day is told to whoever may plan there: at a school hidden from them the answer is that of a school that
/// does not exist, on a holiday as on any other day, for a session and for a series.
#[tokio::test]
async fn a_holiday_does_not_tell_a_hidden_school_from_an_unknown_one() {
    let Some(w) = world().await else { return };
    w.s.test_clock
        .set(w.tenant, "2027-01-02T10:00:00Z".parse().unwrap());
    let year = w.year(w.site_a, "2026-2027", "2026-09-01", "2027-06-30");
    let year = w.create("manager", year).await;
    for (unit, name, on) in [
        (w.net, "Everywhere", "2027-02-09"),
        (w.site_b, "The other school", "2027-02-16"),
    ] {
        let mut h = w.holiday(unit, name, "A", on, on);
        h["zone"] = J::Null;
        w.create("manager", h).await;
    }
    let unknown = Uuid::new_v4();
    for who in ["coord_a", "tutor", "parent"] {
        for on in ["2027-02-09", "2027-02-16", "2027-02-10"] {
            let ask = async |site: Uuid| {
                let one = json!({ "site_id": site, "provider_id": w.id["tutor"], "beneficiary_id": w.id["child"],
                    "title": "Once", "starts_at": format!("{on}T12:00:00Z"), "ends_at": format!("{on}T13:00:00Z"),
                    "delivery_mode": "in_person" });
                let series = json!({ "site_id": site, "provider_id": w.id["tutor"], "beneficiary_id": w.id["child"],
                    "period_id": year, "title": "Maths", "starts_at": format!("{on}T12:00:00Z"),
                    "time_zone": "Europe/Paris", "rrule": "FREQ=WEEKLY", "duration_minutes": 60, "until_on": on });
                (
                    w.call("POST", "/v1/occurrences", who, Some(one)).await,
                    w.call("POST", "/v1/series", who, Some(series)).await,
                )
            };
            let (hidden, none) = (ask(w.site_b).await, ask(unknown).await);
            assert!(hidden.0.0.is_client_error() && hidden.1.0.is_client_error());
            assert_eq!(
                hidden.0, none.0,
                "a session tells {who} of a hidden school on {on}"
            );
            assert_eq!(
                hidden.1, none.1,
                "a series tells {who} of a hidden school on {on}"
            );
        }
    }
}

/// k-move-closed-day (ADR 047): the `move` command refuses a closed day of the session's site, whoever runs it and
/// however (the command route and a bulk job here; the batch, cascade, flow and timer paths in the kernel's
/// `command_checks` tests), unless the session or its series allows a closed day. A holiday and the setting's days
/// alike; the refusal names the day only.
#[tokio::test]
async fn the_move_command_refuses_a_closed_day() {
    let Some(w) = world().await else { return };
    w.s.test_clock
        .set(w.tenant, "2027-01-02T10:00:00Z".parse().unwrap());
    let year = w.year(w.site_a, "2026-2027", "2026-09-01", "2027-06-30");
    let year = w.create("manager", year).await;
    let mut h = w.holiday(w.net, "Closed", "A", "2027-01-18", "2027-01-18");
    h["zone"] = J::Null;
    h["recurring"] = json!(false);
    w.create("manager", h).await;
    w._db
        .exec(&format!(
            "INSERT INTO config_values (tenant_id, id, key, value) VALUES ('{}', '{}', 'calendar.closed_days', '[\"2027-01-20\"]'), ('{}', '{}', 'tenant.time_zone', '\"Europe/Paris\"')",
            w.tenant.0,
            Uuid::now_v7(),
            w.tenant.0,
            Uuid::now_v7()
        ))
        .await;
    let one = async |on: &str, allow: bool| {
        let b = json!({ "site_id": w.site_a, "provider_id": w.id["tutor"], "beneficiary_id": w.id["child"],
            "title": "Once", "starts_at": format!("{on}T12:00:00Z"), "ends_at": format!("{on}T13:00:00Z"),
            "delivery_mode": "in_person", "allow_closed_day": allow });
        let (st, j) = w.call("POST", "/v1/occurrences", "coord_a", Some(b)).await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        j["id"].as_str().unwrap().to_string()
    };
    let to = |on: &str| {
        json!({ "inputs": { "starts_at": format!("{on}T12:00:00Z"), "ends_at": format!("{on}T13:00:00Z"),
                "reason": "schedule_change" } })
    };
    let mv = async |id: &str, on: &str| {
        let path = format!("/v1/commands/occurrences/{id}/move");
        w.call("POST", &path, "coord_a", Some(to(on))).await
    };
    let a = one("2027-01-11", false).await;
    let (st, j) = mv(&a, "2027-01-18").await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::CONFLICT, Some("occurrence.closed_day")),
        "MOVE CLOSED DAY: A SESSION MOVES ONTO A HOLIDAY {j}"
    );
    assert_eq!(
        j["params"],
        json!({ "day": "2027-01-18" }),
        "the day alone: {j}"
    );
    let (st, j) = mv(&a, "2027-01-20").await;
    assert_eq!(
        code(&j),
        Some("occurrence.closed_day"),
        "MOVE CLOSED DAY: A SESSION MOVES ONTO A SETTING'S CLOSED DAY {st} {j}"
    );
    let (st, j) = mv(&a, "2027-01-19").await;
    assert!(st.is_success(), "an open day: {j}");
    // The day is the site's: 23:30 UTC on the 17th is the 18th in its zone.
    let late = json!({ "inputs": { "starts_at": "2027-01-17T23:30:00Z", "ends_at": "2027-01-18T00:30:00Z",
        "reason": "schedule_change" } });
    let (_, j) = w
        .call(
            "POST",
            &format!("/v1/commands/occurrences/{a}/move"),
            "coord_a",
            Some(late),
        )
        .await;
    assert_eq!(
        j["params"],
        json!({ "day": "2027-01-18" }),
        "MOVE CLOSED DAY ZONE: the day in UTC {j}"
    );
    // Within its own day a session moves, closed or not since (a holiday entered later cancels nothing planned).
    let d = one("2027-01-22", false).await;
    let mut h = w.holiday(w.net, "Later", "A", "2027-01-22", "2027-01-22");
    h["zone"] = J::Null;
    h["recurring"] = json!(false);
    w.create("manager", h).await;
    let same = json!({ "inputs": { "starts_at": "2027-01-22T15:00:00Z", "ends_at": "2027-01-22T16:00:00Z",
        "reason": "schedule_change" } });
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/commands/occurrences/{d}/move"),
            "coord_a",
            Some(same),
        )
        .await;
    assert!(
        st.is_success(),
        "MOVE CLOSED DAY: A MOVE WITHIN ITS DAY IS REFUSED {j}"
    );
    // A session that allows a closed day moves onto one.
    let b = one("2027-01-12", true).await;
    let (st, j) = mv(&b, "2027-01-18").await;
    assert!(
        st.is_success(),
        "MOVE CLOSED DAY: AN ALLOWED SESSION IS REFUSED {j}"
    );
    // A session of a series: the series' policy decides.
    let series = async |policy: &str, hour: &str| {
        let b = json!({ "site_id": w.site_a, "provider_id": w.id["tutor"], "beneficiary_id": w.id["child"],
            "period_id": year, "title": "Maths", "starts_at": format!("2027-01-05T{hour}:00:00Z"),
            "time_zone": "Europe/Paris", "rrule": "FREQ=WEEKLY", "duration_minutes": 60,
            "until_on": "2027-01-12", "closed_day_policy": policy });
        let (st, j) = w.call("POST", "/v1/series", "coord_a", Some(b)).await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        j["occurrences"][0]["id"].as_str().unwrap().to_string()
    };
    let skip = series("skip", "16").await;
    let (_, j) = mv(&skip, "2027-01-18").await;
    assert_eq!(
        code(&j),
        Some("occurrence.closed_day"),
        "a session of a skipping series: {j}"
    );
    let allow = series("allow", "09").await;
    let (st, j) = mv(&allow, "2027-01-20").await;
    assert!(
        st.is_success(),
        "MOVE CLOSED DAY: A SESSION OF AN ALLOWING SERIES IS REFUSED {j}"
    );
    // A bulk job of moves: each item judged as the single move.
    let c = one("2027-01-13", false).await;
    let items = json!({ "items": [
        { "id": c, "inputs": to("2027-01-18")["inputs"] },
        { "id": a, "inputs": to("2027-01-21")["inputs"] } ] });
    let (st, job) = w
        .call("POST", "/v1/bulk/occurrences/move", "coord_a", Some(items))
        .await;
    assert_eq!(st, StatusCode::ACCEPTED, "{job}");
    let (st, j) = w.call("POST", "/test/timers/run", "manager", None).await;
    assert!(st.is_success(), "{j}");
    let path = format!("/v1/bulk/occurrences/jobs/{}", job["id"].as_str().unwrap());
    let (_, j) = w.call("GET", &path, "coord_a", None).await;
    let outcome = |i: usize| {
        (
            j["results"][i]["outcome"].clone(),
            j["results"][i]["code"].clone(),
        )
    };
    assert_eq!(
        outcome(0),
        (json!("refused"), json!("occurrence.closed_day")),
        "MOVE CLOSED DAY: A BULK MOVE SKIPS THE CHECK {j}"
    );
    assert_eq!(outcome(1), (json!("ok"), J::Null), "{j}");
}
