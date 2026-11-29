//! Planning step 15, acceptance tests beyond the core cut (docs/planning-module.md §6; the core ones are in
//! `cut_acceptance.rs`). Seeded through real commands with the test clock and channel capture (ADR 023) from
//! `tests/seed/full.json`; every "nothing happens" assertion first asserts the positive case on the same data (GQ1).
//! A test that fails because the product lacks what §6 asks is `#[ignore = "gap: ..."]`, listed in
//! docs/acceptance-status.md, and routed to the owning lane: the product is not changed here.
#![cfg(feature = "testkit")]

mod seed;

use std::collections::BTreeMap;
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::Clock;
use seed::Seeded;
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared};

const FULL: &str = include_str!("seed/full.json");

struct W {
    db: TestDb,
    s: Shared,
    a: Seeded,
}

/// The seed's world, with every edge rate at its declared maximum (concurrent extensions are about the series, not
/// the edge).
async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let m = manifest::tutoring();
    let kernel = server::edge::widest_rates(m)
        .iter()
        .fold(db.kernel(clock.clone()), |k, (key, v)| {
            k.with_platform_setting(key, v.clone()).unwrap()
        });
    let s = Arc::new(AppState {
        kernel: Arc::new(kernel),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: m,
        occurrence_blueprint: Arc::new(m.blueprint("occurrence").cloned().expect("pack")),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    let spec: J = serde_json::from_str(FULL).expect("full.json");
    let (_, a) = seed::seed(&db, &s, &spec)
        .await
        .into_iter()
        .next()
        .expect("agency");
    Some(W { db, s, a })
}

impl W {
    async fn call(&self, method: &str, path: &str, who: &str, body: Option<J>) -> (u16, J) {
        seed::call(&self.s, method, path, self.a.tok(who), None, body).await
    }

    /// Creates a series as the north coordinator (Paris time, the school year); answers (status, body).
    async fn series(&self, body: J) -> (u16, J) {
        let mut b = json!({
            "site_id": self.a.id("north").to_string(),
            "period_id": self.a.id("year").to_string(),
            "title": "Maths",
            "time_zone": "Europe/Paris",
            "duration_minutes": 60,
        });
        for (k, v) in body.as_object().unwrap() {
            b[k] = v.clone();
        }
        self.call("POST", "/v1/series", "coord_north", Some(b))
            .await
    }

    /// The occurrences of one series as the admin sees them, by local start (date, status), in order.
    async fn days(&self, series: &str) -> Vec<(String, String)> {
        let (st, j) = self
            .call("GET", "/v1/occurrences?limit=200", "admin", None)
            .await;
        assert_eq!(st, 200, "{j}");
        let mut v: Vec<(String, String)> = j["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|o| o["series_id"] == json!(series))
            .map(|o| {
                (
                    o["local_start"].as_str().unwrap()[..10].to_string(),
                    o["status"].as_str().unwrap().to_string(),
                )
            })
            .collect();
        v.sort();
        v
    }

    async fn done(self) {
        let W { db, s, .. } = self;
        drop(s);
        db.drop_db().await;
    }
}

fn dates(v: &[(String, String)]) -> Vec<&str> {
    v.iter().map(|(d, _)| d.as_str()).collect()
}

fn id_of(j: &J) -> String {
    j["series"]["id"]
        .as_str()
        .or_else(|| j["id"].as_str())
        .unwrap_or_else(|| panic!("no id in {j}"))
        .to_string()
}

/// T1: a monthly series from the 31st with a closed day and its own last day before the period's end: the last day of
/// short months, the closed day skipped (taken, flagged, when the series allows closed days), nothing after its last
/// day; a series whose every date is closed is refused `series.no_occurrence`.
#[tokio::test]
async fn t1_a_series_from_the_31st_meets_closed_days_and_stops_at_its_last_day() {
    let Some(w) = world().await else { return };
    let base = json!({
        "beneficiary_id": w.a.id("child_1").to_string(),
        "starts_at": "2026-10-31T16:00:00Z", "rrule": "FREQ=MONTHLY", "until_on": "2027-03-15",
    });
    // Skipping closed days (the default): 30 November is closed.
    let mut b = base.clone();
    b["provider_id"] = json!(w.a.id("tutor_a").to_string());
    let (st, j) = w.series(b).await;
    assert_eq!(st, 201, "{j}");
    let skipping = w.days(&id_of(&j)).await;
    assert_eq!(
        dates(&skipping),
        ["2026-10-31", "2026-12-31", "2027-01-31", "2027-02-28"],
        "the last day of short months, 30 November closed, nothing after 15 March"
    );
    // Allowing them: the closed day is taken.
    let mut b = base.clone();
    b["provider_id"] = json!(w.a.id("tutor_b").to_string());
    b["beneficiary_id"] = json!(w.a.id("child_2").to_string());
    b["closed_day_policy"] = json!("allow");
    let (st, j) = w.series(b).await;
    assert_eq!(st, 201, "{j}");
    assert_eq!(
        dates(&w.days(&id_of(&j)).await),
        [
            "2026-10-31",
            "2026-11-30",
            "2026-12-31",
            "2027-01-31",
            "2027-02-28"
        ],
        "a series allowing closed days runs on them"
    );
    // Every date closed: refused, nothing kept.
    let (st, j) = w
        .series(json!({
            "provider_id": w.a.id("tutor_c").to_string(),
            "beneficiary_id": w.a.id("child_3").to_string(),
            "starts_at": "2026-11-30T16:00:00Z", "rrule": "FREQ=WEEKLY", "until_on": "2026-12-06",
        }))
        .await;
    assert_eq!(
        (st, &j["code"]),
        (422, &json!("series.no_occurrence")),
        "{j}"
    );
    w.done().await;
}

/// T2: three pairs' series extended at once, each twice, after one occurrence was moved and one cancelled: each
/// missing date added once, none on the moved or cancelled day nor on the closed 30 November; a replay adds nothing.
#[tokio::test]
async fn t2_three_series_extended_at_once_add_only_their_missing_dates() {
    let Some(w) = world().await else { return };
    let mut ids = vec![];
    for (tutor, child) in [
        ("tutor_a", "child_1"),
        ("tutor_b", "child_2"),
        ("tutor_c", "child_3"),
    ] {
        let (st, j) = w
            .series(json!({
                "provider_id": w.a.id(tutor).to_string(),
                "beneficiary_id": w.a.id(child).to_string(),
                "starts_at": "2026-11-02T16:00:00Z", "rrule": "FREQ=WEEKLY", "until_on": "2026-11-16",
            }))
            .await;
        assert_eq!(st, 201, "{j}");
        let occ: Vec<String> = j["occurrences"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["id"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(occ.len(), 3, "{j}");
        ids.push((id_of(&j), occ));
    }
    // The first series' 2nd occurrence moves to the Tuesday; the second series' 3rd is cancelled.
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/occurrences/{}/edit", ids[0].1[1]),
            "coord_north",
            Some(json!({ "scope": "this", "date": "2026-11-10" })),
        )
        .await;
    assert!((200..300).contains(&st), "{j}");
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/occurrences/{}/edit", ids[1].1[2]),
            "coord_north",
            Some(json!({ "scope": "this", "cancel": { "reason": "provider_unavailable" } })),
        )
        .await;
    assert!((200..300).contains(&st), "{j}");

    // Six extensions at once: each series twice, to the same new last day.
    let extend = |series: String| {
        let w = &w;
        async move {
            w.call(
                "POST",
                &format!("/v1/series/{series}/extend"),
                "coord_north",
                Some(json!({ "until_on": "2026-12-07" })),
            )
            .await
        }
    };
    let (a1, a2, b1, b2, c1, c2) = tokio::join!(
        extend(ids[0].0.clone()),
        extend(ids[0].0.clone()),
        extend(ids[1].0.clone()),
        extend(ids[1].0.clone()),
        extend(ids[2].0.clone()),
        extend(ids[2].0.clone()),
    );
    for (st, j) in [&a1, &a2, &b1, &b2, &c1, &c2] {
        assert_eq!(*st, 200, "{j}");
    }
    let added =
        |x: &J, y: &J| x["items"].as_array().unwrap().len() + y["items"].as_array().unwrap().len();
    assert_eq!(
        (
            added(&a1.1, &a2.1),
            added(&b1.1, &b2.1),
            added(&c1.1, &c2.1)
        ),
        (2, 2, 2),
        "each series gains its two missing dates once (30 November is closed)"
    );
    let want: BTreeMap<usize, Vec<(&str, &str)>> = BTreeMap::from([
        (
            0,
            vec![
                ("2026-11-02", "planned"),
                ("2026-11-10", "planned"),
                ("2026-11-16", "planned"),
                ("2026-11-23", "planned"),
                ("2026-12-07", "planned"),
            ],
        ),
        (
            1,
            vec![
                ("2026-11-02", "planned"),
                ("2026-11-09", "planned"),
                ("2026-11-16", "cancelled"),
                ("2026-11-23", "planned"),
                ("2026-12-07", "planned"),
            ],
        ),
        (
            2,
            vec![
                ("2026-11-02", "planned"),
                ("2026-11-09", "planned"),
                ("2026-11-16", "planned"),
                ("2026-11-23", "planned"),
                ("2026-12-07", "planned"),
            ],
        ),
    ]);
    for (i, expected) in &want {
        let got = w.days(&ids[*i].0).await;
        let got: Vec<(&str, &str)> = got.iter().map(|(d, s)| (d.as_str(), s.as_str())).collect();
        assert_eq!(
            &got, expected,
            "series {i}: none on the moved or cancelled day"
        );
    }
    // A replay adds nothing.
    for (series, _) in &ids {
        let (st, j) = extend(series.clone()).await;
        assert_eq!(
            (st, j["items"].as_array().map(Vec::len)),
            (200, Some(0)),
            "{j}"
        );
    }
    w.done().await;
}

/// T2 (conflicts): an extension whose new date clashes with another booking of the provider adds the free dates,
/// skips the clashing one and reports it (planning-module.md §6 T2, feature-gaps edge 2).
#[tokio::test]
#[ignore = "gap: an extension with one clashing date is refused whole (409 occurrence.conflict); §6 T2 asks for the free dates to be added and the clash skipped and reported"]
async fn t2_an_extension_skips_and_reports_a_clashing_date() {
    let Some(w) = world().await else { return };
    let (st, j) = w
        .series(json!({
            "provider_id": w.a.id("tutor_a").to_string(),
            "beneficiary_id": w.a.id("child_1").to_string(),
            "starts_at": "2026-11-02T16:00:00Z", "rrule": "FREQ=WEEKLY", "until_on": "2026-11-16",
        }))
        .await;
    assert_eq!(st, 201, "{j}");
    let series = id_of(&j);
    // The tutor is booked with another child on 23 November at the series' time.
    let (st, j) = w
        .call(
            "POST",
            "/v1/occurrences",
            "coord_north",
            Some(json!({
                "site_id": w.a.id("north").to_string(), "provider_id": w.a.id("tutor_a").to_string(),
                "beneficiary_id": w.a.id("child_4").to_string(), "title": "English",
                "starts_at": "2026-11-23T16:00:00Z", "ends_at": "2026-11-23T17:00:00Z",
            })),
        )
        .await;
    assert_eq!(st, 201, "{j}");
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/series/{series}/extend"),
            "coord_north",
            Some(json!({ "until_on": "2026-12-07" })),
        )
        .await;
    assert_eq!(st, 200, "the free date is added, the clash skipped: {j}");
    assert_eq!(
        dates(&w.days(&series).await),
        ["2026-11-02", "2026-11-09", "2026-11-16", "2026-12-07"]
    );
    assert!(
        j.to_string().contains("2026-11-23"),
        "the skipped date is reported: {j}"
    );
    w.done().await;
}

/// T1 and T2 (commitments): a series of a pair stops at the earlier of its period's end and the pair's commitment
/// end, and saving a later commitment end extends it (the extension flow, step 7).
#[tokio::test]
#[ignore = "gap: a series cannot name its pair (no engagement_id input on POST /v1/series) and nothing reads a pair's commitment_ends_on, so the commitment end neither bounds nor extends a series (extension flow, planning step 7)"]
async fn t1_t2_a_series_follows_its_pairs_commitment_end() {
    let Some(w) = world().await else { return };
    let (st, pair) = w
        .call(
            "POST",
            "/v1/records/engagement",
            "coord_north",
            Some(json!({
                "site_id": w.a.id("north").to_string(), "title": "Maths pair",
                "service_type_id": w.a.id("svc").to_string(),
                "provider_id": w.a.id("tutor_a").to_string(), "beneficiary_id": w.a.id("child_1").to_string(),
                "starts_on": "2026-11-01", "commitment_ends_on": "2026-11-16",
            })),
        )
        .await;
    assert_eq!(st, 201, "{pair}");
    let (st, j) = w
        .series(json!({
            "provider_id": w.a.id("tutor_a").to_string(),
            "beneficiary_id": w.a.id("child_1").to_string(),
            "engagement_id": pair["id"],
            "starts_at": "2026-11-02T16:00:00Z", "rrule": "FREQ=WEEKLY",
        }))
        .await;
    assert_eq!(st, 201, "{j}");
    let series = id_of(&j);
    assert_eq!(
        dates(&w.days(&series).await),
        ["2026-11-02", "2026-11-09", "2026-11-16"],
        "the series stops at the commitment end"
    );
    let (st, j) = w
        .call(
            "PATCH",
            &format!("/v1/records/engagement/{}", pair["id"].as_str().unwrap()),
            "coord_north",
            Some(json!({ "commitment_ends_on": "2026-11-30", "version": pair["version"] })),
        )
        .await;
    assert_eq!(st, 200, "{j}");
    assert_eq!(
        dates(&w.days(&series).await).len(),
        5,
        "a later end extends it"
    );
    w.done().await;
}

/// P6: a child reads their own occurrence, never their sibling's (404, as for one that does not exist), and lists
/// only their own; their parent sees both.
#[tokio::test]
async fn p6_a_child_never_reads_a_siblings_occurrence() {
    let Some(w) = world().await else { return };
    let mut ids = BTreeMap::new();
    for (tutor, child, at) in [
        ("tutor_a", "child_1", "2026-11-03T16:00:00Z"),
        ("tutor_b", "child_2", "2026-11-04T16:00:00Z"),
    ] {
        let end = at.replace("T16", "T17");
        let (st, j) = w
            .call(
                "POST",
                "/v1/occurrences",
                "coord_north",
                Some(json!({
                    "site_id": w.a.id("north").to_string(), "provider_id": w.a.id(tutor).to_string(),
                    "beneficiary_id": w.a.id(child).to_string(), "title": "Maths",
                    "starts_at": at, "ends_at": end,
                })),
            )
            .await;
        assert_eq!(st, 201, "{j}");
        ids.insert(child, j["id"].as_str().unwrap().to_string());
    }
    let get = |who: &'static str, child: &'static str| {
        let (w, id) = (&w, ids[child].clone());
        async move {
            w.call("GET", &format!("/v1/occurrences/{id}"), who, None)
                .await
                .0
        }
    };
    // The parent sees both, each child their own first.
    assert_eq!(
        (
            get("parent_1", "child_1").await,
            get("parent_1", "child_2").await
        ),
        (200, 200)
    );
    assert_eq!(
        get("child_1", "child_1").await,
        200,
        "a child reads their own"
    );
    assert_eq!(
        get("child_1", "child_2").await,
        404,
        "a child reads a sibling's occurrence"
    );
    assert_eq!(
        get("child_2", "child_1").await,
        404,
        "a child reads a sibling's occurrence"
    );
    let (st, j) = w
        .call("GET", "/v1/occurrences?limit=200", "child_1", None)
        .await;
    assert_eq!(st, 200, "{j}");
    let listed: Vec<&str> = j["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        listed,
        [ids["child_1"].as_str()],
        "a child lists only their own"
    );
    w.done().await;
}

/// P4 (meetings): a coordinator creates a meeting; a tutor (as its animator) and a parent may not (deny by default).
#[tokio::test]
async fn p4_only_staff_create_a_meeting() {
    let Some(w) = world().await else { return };
    let meeting = |at: &str| {
        let end = at.replace("T16", "T17");
        json!({
            "site_id": w.a.id("north").to_string(), "provider_id": w.a.id("tutor_a").to_string(),
            "beneficiary_id": w.a.id("child_1").to_string(), "title": "Parents' meeting", "kind": "meeting",
            "starts_at": at, "ends_at": end,
        })
    };
    let (st, j) = w
        .call(
            "POST",
            "/v1/occurrences",
            "coord_north",
            Some(meeting("2026-11-05T16:00:00Z")),
        )
        .await;
    assert_eq!(
        (st, &j["kind"]),
        (201, &json!("meeting")),
        "staff create a meeting: {j}"
    );
    for who in ["tutor_a", "parent_1"] {
        let (st, j) = w
            .call(
                "POST",
                "/v1/occurrences",
                who,
                Some(meeting("2026-11-06T16:00:00Z")),
            )
            .await;
        assert_eq!(st, 403, "{who} creates a meeting: {j}");
    }
    w.done().await;
}

/// T13 (filters): a status filter with a value the list does not declare is refused, naming the field and value; the
/// same filter with a declared value lists. The generic records route does so (the control here); the planning list
/// route answers an empty page instead. §6 T13 says 400; the contract's refusal for a filter value is 422
/// `filter.not_an_option`.
#[tokio::test]
#[ignore = "gap: GET /v1/occurrences answers 200 with an empty page for an undeclared status value (f.status=sleeping); the generic records route refuses it 422 filter.not_an_option"]
async fn t13_an_unknown_filter_value_is_refused_on_the_occurrence_list() {
    let Some(w) = world().await else { return };
    let (st, j) = w
        .call(
            "GET",
            "/v1/occurrences?limit=10&f.status=planned",
            "admin",
            None,
        )
        .await;
    assert_eq!(st, 200, "a declared value lists: {j}");
    let refused = |j: &J| {
        (
            j["code"].clone(),
            j["params"]["field"].clone(),
            j["params"]["value"].clone(),
        )
    };
    let want = (
        json!("filter.not_an_option"),
        json!("status"),
        json!("sleeping"),
    );
    let (st, j) = w
        .call(
            "GET",
            "/v1/records/occurrence?limit=10&f.status=sleeping",
            "admin",
            None,
        )
        .await;
    assert_eq!(
        (st, refused(&j)),
        (422, want.clone()),
        "the records route: {j}"
    );
    let (st, j) = w
        .call(
            "GET",
            "/v1/occurrences?limit=10&f.status=sleeping",
            "admin",
            None,
        )
        .await;
    assert_eq!((st, refused(&j)), (422, want), "the occurrence list: {j}");
    w.done().await;
}
