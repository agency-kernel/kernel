//! Planning step 4 (declared conflict rules) over HTTP on a real database: a room, a provider or a beneficiary is in
//! one live session at a time, for every writer (one-off create, series create, series edit, the move command).
//! T3a: each accepted slot is paired with a refusal on the same data one minute into the overlap. T6 (conflict
//! clause): a move onto a taken slot is 409 and sends nothing. P2 and P8: a refusal names no record the caller may
//! not see, only a hidden count, and the kernel's dry run gives the same answer. Every refusal is asserted after the
//! positive case on the same data (GQ1).
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{
    ActorId, Clock, PortError, Record, Records, RequestCtx, TenantId, Uuid, Value, Write,
};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

const CONFLICT: &str = "occurrence.conflict";
const MOVED: &str = "message.occurrence.moved";

struct W {
    db: TestDb,
    s: Shared,
    tenant: TenantId,
    site_a: Uuid,
    site_b: Uuid,
    /// Coordinator of the whole network (sees both sites) and test admin.
    admin: String,
    /// Coordinator of site A only.
    coord_a: String,
    coord_a_id: Uuid,
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site_a, site_b) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_org(
        tenant,
        &[(net, None), (site_a, Some(net)), (site_b, Some(net))],
    )
    .await;
    let (admin, coord_a) = (Uuid::new_v4(), Uuid::new_v4());
    db.bootstrap_member(tenant, ActorId(admin), net, "coordinator", &[net])
        .await;
    db.bootstrap_member(tenant, ActorId(admin), net, "test_admin", &[])
        .await;
    db.bootstrap_member(tenant, ActorId(coord_a), site_a, "coordinator", &[site_a])
        .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let m = manifest::tutoring();
    let s = Arc::new(AppState {
        // These tests are about conflicts, not the edge: its rate keys at their declared maximum.
        kernel: Arc::new(
            server::edge::widest_rates(m)
                .into_iter()
                .fold(db.kernel(clock.clone()).with_manifest(m), |k, (key, v)| {
                    k.with_platform_setting(key, v).unwrap()
                }),
        ),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: m,
        occurrence_blueprint: Arc::new(m.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    let tok = |a: Uuid| s.auth.issue(tenant, ActorId(a), 3600).unwrap();
    let (admin, coord_a_tok) = (tok(admin), tok(coord_a));
    let w = W {
        db,
        s,
        tenant,
        site_a,
        site_b,
        admin,
        coord_a: coord_a_tok,
        coord_a_id: coord_a,
    };
    w.ok(
        "POST",
        "/test/clock",
        Some(json!({ "set": "2026-12-01T10:00:00Z" })),
    )
    .await;
    Some(w)
}

fn uuid(j: &J) -> Uuid {
    Uuid::parse_str(j.as_str().unwrap_or_else(|| panic!("not a uuid: {j}"))).unwrap()
}

/// (status, code, ids of the visible conflicts, hidden count) of an answer.
fn refusal(st: StatusCode, j: &J) -> (u16, String, Vec<String>, u64) {
    let mut ids: Vec<String> = j["params"]["conflicts"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|c| c["id"].as_str().unwrap_or_default().to_string())
                .collect()
        })
        .unwrap_or_default();
    ids.sort();
    (
        st.as_u16(),
        j["code"].as_str().unwrap_or_default().to_string(),
        ids,
        j["params"]["hidden"].as_u64().unwrap_or(u64::MAX),
    )
}

fn sorted(v: &[Uuid]) -> Vec<String> {
    let mut v: Vec<String> = v.iter().map(|u| u.to_string()).collect();
    v.sort();
    v
}

impl W {
    async fn req(&self, method: &str, path: &str, tok: &str, body: Option<J>) -> (StatusCode, J) {
        let b = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {tok}"));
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

    async fn ok(&self, method: &str, path: &str, body: Option<J>) -> J {
        let (st, j) = self.req(method, path, &self.admin.clone(), body).await;
        assert!(st.is_success(), "{method} {path}: {st} {j}");
        j
    }

    /// A tutor and a child (with the family's SMS) at `site`: (tutor, child).
    async fn people(&self, site: Uuid) -> (Uuid, Uuid) {
        let t = self
            .ok(
                "POST",
                "/test/scenarios/provider_ready",
                Some(json!({ "site": site })),
            )
            .await;
        let f = self
            .ok(
                "POST",
                "/test/scenarios/family_with_child",
                Some(json!({ "site": site })),
            )
            .await;
        self.db
            .add_contact_point(
                self.tenant,
                kernel::testkit::ContactPoint::verified(
                    uuid(&f["parent"]),
                    "sms",
                    "+15550101",
                    &["session_updates"],
                ),
            )
            .await;
        (uuid(&t["tutor"]), uuid(&f["child"]))
    }

    async fn room(&self, site: Uuid, name: &str) -> Uuid {
        let j = self
            .ok(
                "POST",
                "/v1/records/classroom",
                Some(json!({ "site_id": site, "name": name })),
            )
            .await;
        uuid(&j["id"])
    }

    fn occ_body(site: Uuid, who: (Uuid, Uuid), room: Option<Uuid>, start: &str, end: &str) -> J {
        json!({ "site_id": site, "provider_id": who.0, "beneficiary_id": who.1, "classroom_id": room,
                "title": "Maths", "starts_at": start, "ends_at": end })
    }

    async fn occ(
        &self,
        tok: &str,
        site: Uuid,
        who: (Uuid, Uuid),
        room: Option<Uuid>,
        start: &str,
        end: &str,
    ) -> (StatusCode, J) {
        self.req(
            "POST",
            "/v1/occurrences",
            tok,
            Some(Self::occ_body(site, who, room, start, end)),
        )
        .await
    }

    async fn occ_ok(
        &self,
        site: Uuid,
        who: (Uuid, Uuid),
        room: Option<Uuid>,
        start: &str,
        end: &str,
    ) -> Uuid {
        let (st, j) = self
            .occ(&self.admin.clone(), site, who, room, start, end)
            .await;
        assert_eq!(st, StatusCode::CREATED, "{start}: {j}");
        uuid(&j["id"])
    }

    async fn period(&self) -> Uuid {
        let j = self
            .ok(
                "POST",
                "/v1/periods",
                Some(json!({
                    "org_unit_id": self.site_a, "kind": "school_year", "name": "2026-2027",
                    "starts_on": "2026-09-01", "ends_on": "2027-06-30", "time_zone": "Europe/Paris",
                    "closed_days": [],
                })),
            )
            .await;
        uuid(&j["id"])
    }

    /// A weekly series on Mondays in January 2027 (local time), 60 minutes.
    async fn series(
        &self,
        period: Uuid,
        who: (Uuid, Uuid),
        room: Option<Uuid>,
        start: &str,
    ) -> (StatusCode, J) {
        self.req(
            "POST",
            "/v1/series",
            &self.admin.clone(),
            Some(json!({
                "site_id": self.site_a, "provider_id": who.0, "beneficiary_id": who.1, "period_id": period,
                "classroom_id": room, "title": "Maths", "starts_at": start, "time_zone": "Europe/Paris",
                "rrule": "FREQ=WEEKLY;BYDAY=MO", "duration_minutes": 60, "until_on": "2027-01-31",
            })),
        )
        .await
    }

    async fn occurrence_ids(&self) -> Vec<Uuid> {
        let j = self.ok("GET", "/v1/occurrences?limit=200", None).await;
        j["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| uuid(&o["id"]))
            .collect()
    }

    async fn sent(&self, template: &str) -> usize {
        self.ok("POST", "/test/timers/run", None).await;
        let j = self.ok("GET", "/test/messages", None).await;
        j["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["template"] == template)
            .count()
    }

    async fn done(self) {
        let W { db, s, .. } = self;
        drop(s);
        db.drop_db().await;
    }
}

/// T3a, one-off creates: for the room, the provider and the beneficiary in turn, a slot adjacent to a booked one
/// is accepted and the same slot one minute into the booked one is refused, naming the booked session and only
/// the field it shares. A cancelled session takes no slot.
#[tokio::test]
async fn t3a_one_off_adjacent_accepted_overlap_refused() {
    let Some(w) = world().await else { return };
    let site = w.site_a;
    let (t1, c1) = w.people(site).await;
    let (t2, c2) = w.people(site).await;
    let room = w.room(site, "Room 1").await;
    let booked = w
        .occ_ok(
            site,
            (t1, c1),
            Some(room),
            "2026-12-08T16:00:00Z",
            "2026-12-08T17:00:00Z",
        )
        .await;
    // Each case shares exactly one thing with the booked session.
    let cases: [(&str, (Uuid, Uuid), Option<Uuid>); 3] = [
        ("classroom_id", (t2, c2), Some(room)),
        ("provider_id", (t1, c2), None),
        ("beneficiary_id", (t2, c1), None),
    ];
    for (i, (field, who, r)) in cases.into_iter().enumerate() {
        // Each case on its own day so the cases never meet each other: the booked session is copied there.
        let day = format!("2026-12-{:02}", 9 + i);
        let at = |hm: &str| format!("{day}T{hm}:00Z");
        let mine = w
            .occ_ok(site, (t1, c1), Some(room), &at("16:00"), &at("17:00"))
            .await;
        let (st, j) = w
            .occ(&w.admin.clone(), site, who, r, &at("15:01"), &at("16:01"))
            .await;
        assert_eq!(
            refusal(st, &j),
            (409, CONFLICT.into(), sorted(&[mine]), 0),
            "{field}: one minute into the booked slot is refused"
        );
        assert_eq!(j["params"]["conflicts"][0]["on"], json!([field]), "{j}");
        let (st, j) = w
            .occ(&w.admin.clone(), site, who, r, &at("15:00"), &at("16:00"))
            .await;
        assert_eq!(
            st,
            StatusCode::CREATED,
            "{field}: the adjacent slot is accepted: {j}"
        );
        let (st, j) = w
            .occ(&w.admin.clone(), site, who, r, &at("17:00"), &at("18:00"))
            .await;
        assert_eq!(st, StatusCode::CREATED, "{field}: adjacent after: {j}");
    }
    // A cancelled session frees its slot.
    let (st, j) = w
        .occ(
            &w.admin.clone(),
            site,
            (t2, c2),
            Some(room),
            "2026-12-08T16:30:00Z",
            "2026-12-08T17:30:00Z",
        )
        .await;
    assert_eq!(
        refusal(st, &j),
        (409, CONFLICT.into(), sorted(&[booked]), 0)
    );
    w.ok(
        "POST",
        &format!("/v1/commands/occurrences/{booked}/cancel"),
        Some(json!({ "inputs": { "reason": "site_closed" } })),
    )
    .await;
    let (st, j) = w
        .occ(
            &w.admin.clone(),
            site,
            (t2, c2),
            Some(room),
            "2026-12-08T16:30:00Z",
            "2026-12-08T17:30:00Z",
        )
        .await;
    assert_eq!(
        st,
        StatusCode::CREATED,
        "a cancelled session takes no slot: {j}"
    );
    w.done().await;
}

/// T3a, series and series edits: a series adjacent to another one's slots is accepted, the same series one minute
/// later is refused whole (nothing is kept, the series record included); a series edited onto its own slots is
/// accepted, onto another series' slots refused; a "this" edit onto a taken slot is refused.
#[tokio::test]
async fn t3a_series_and_edits() {
    let Some(w) = world().await else { return };
    let period = w.period().await;
    let (t1, c1) = w.people(w.site_a).await;
    let (t2, c2) = w.people(w.site_a).await;
    let room = w.room(w.site_a, "Room 1").await;
    // Mondays 4, 11, 18 and 25 January 2027, 17:00 to 18:00 in Paris (16:00 UTC).
    let (st, s1) = w
        .series(period, (t1, c1), Some(room), "2027-01-04T16:00:00Z")
        .await;
    assert_eq!(st, StatusCode::CREATED, "{s1}");
    let first: Vec<Uuid> = s1["occurrences"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| uuid(&o["id"]))
        .collect();
    assert_eq!(first.len(), 4, "{s1}");
    let (st, j) = w
        .series(period, (t2, c2), Some(room), "2027-01-04T15:01:00Z")
        .await;
    assert_eq!(
        refusal(st, &j),
        (409, CONFLICT.into(), sorted(&first[..1]), 0),
        "the first clash refuses the series"
    );
    let before = w.occurrence_ids().await.len();
    let j = w.ok("GET", "/v1/series", None).await;
    assert_eq!(j["items"].as_array().unwrap().len(), 1, "nothing kept: {j}");
    let (st, s2) = w
        .series(period, (t2, c2), Some(room), "2027-01-04T15:00:00Z")
        .await;
    assert_eq!(st, StatusCode::CREATED, "adjacent series accepted: {s2}");
    assert_eq!(w.occurrence_ids().await.len(), before + 4);
    let second: Vec<Uuid> = s2["occurrences"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| uuid(&o["id"]))
        .collect();

    // Onto its own slots: half an hour later overlaps only its own former ranges.
    let edit = |id: Uuid| format!("/v1/occurrences/{id}/edit");
    let (st, j) = w
        .req(
            "POST",
            &edit(first[0]),
            &w.admin.clone(),
            Some(json!({ "scope": "all", "local_time": "17:30:00" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "a series onto its own slots: {j}");
    // Onto the other series: 16:30 local overlaps its 16:00-17:00.
    let (st, j) = w
        .req(
            "POST",
            &edit(first[0]),
            &w.admin.clone(),
            Some(json!({ "scope": "all", "local_time": "16:30:00" })),
        )
        .await;
    let (code, status) = (j["code"].clone(), st.as_u16());
    assert_eq!((status, code), (409, json!(CONFLICT)), "{j}");
    assert!(
        second.contains(&uuid(&j["params"]["conflicts"][0]["id"])),
        "names the other series' session: {j}"
    );
    // One occurrence moved on its own ("this", one minute into the other series), then the adjacent slot.
    let (st, j) = w
        .req(
            "POST",
            &edit(first[1]),
            &w.admin.clone(),
            Some(json!({ "scope": "this", "local_time": "16:59:00" })),
        )
        .await;
    assert_eq!(
        refusal(st, &j),
        (409, CONFLICT.into(), sorted(&second[1..2]), 0),
        "{j}"
    );
    let (st, j) = w
        .req(
            "POST",
            &edit(first[1]),
            &w.admin.clone(),
            Some(json!({ "scope": "this", "local_time": "17:00:00" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "adjacent: {j}");
    w.done().await;
}

/// T6, conflict clause: a valid move sends the move messages; a move one minute into another session of the same
/// tutor is 409 `occurrence.conflict` and sends nothing.
#[tokio::test]
async fn t6_move_onto_a_taken_slot_is_refused_and_silent() {
    let Some(w) = world().await else { return };
    let (t1, c1) = w.people(w.site_a).await;
    let (_, c2) = w.people(w.site_a).await;
    let a = w
        .occ_ok(
            w.site_a,
            (t1, c1),
            None,
            "2026-12-08T16:00:00Z",
            "2026-12-08T17:00:00Z",
        )
        .await;
    let other = w
        .occ_ok(
            w.site_a,
            (t1, c2),
            None,
            "2026-12-09T16:00:00Z",
            "2026-12-09T17:00:00Z",
        )
        .await;
    let mv = |s: &str, e: &str| json!({ "inputs": { "starts_at": s, "ends_at": e, "reason": "schedule_change" } });
    let path = format!("/v1/commands/occurrences/{a}/move");
    assert_eq!(w.sent(MOVED).await, 0);
    let (st, j) = w
        .req(
            "POST",
            &path,
            &w.admin.clone(),
            Some(mv("2026-12-09T15:00:00Z", "2026-12-09T16:00:00Z")),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "adjacent move: {j}");
    let after_valid = w.sent(MOVED).await;
    assert!(after_valid > 0, "a valid move sends its messages");
    let (st, j) = w
        .req(
            "POST",
            &path,
            &w.admin.clone(),
            Some(mv("2026-12-09T15:01:00Z", "2026-12-09T16:01:00Z")),
        )
        .await;
    assert_eq!(refusal(st, &j), (409, CONFLICT.into(), sorted(&[other]), 0));
    assert_eq!(
        w.sent(MOVED).await,
        after_valid,
        "a refused move sends nothing"
    );
    w.done().await;
}

/// P2: a site-A coordinator booking a room taken by a site-B session is refused without that session's id, title,
/// site or time: only a hidden count. The network coordinator, who sees it, is told which session it is.
#[tokio::test]
async fn p2_room_clash_with_another_site_names_nothing() {
    let Some(w) = world().await else { return };
    let (ta, ca) = w.people(w.site_a).await;
    let (tb, cb) = w.people(w.site_b).await;
    let room = w.room(w.site_a, "Room 1").await;
    let hidden = w
        .occ_ok(
            w.site_b,
            (tb, cb),
            Some(room),
            "2026-12-08T16:00:00Z",
            "2026-12-08T17:00:00Z",
        )
        .await;
    let coord = w.coord_a.clone();
    let (st, j) = w
        .occ(
            &coord,
            w.site_a,
            (ta, ca),
            Some(room),
            "2026-12-08T17:00:00Z",
            "2026-12-08T18:00:00Z",
        )
        .await;
    assert_eq!(
        st,
        StatusCode::CREATED,
        "the coordinator books the adjacent slot: {j}"
    );
    let (st, j) = w
        .occ(
            &coord,
            w.site_a,
            (ta, ca),
            Some(room),
            "2026-12-08T15:01:00Z",
            "2026-12-08T16:01:00Z",
        )
        .await;
    assert_eq!(refusal(st, &j), (409, CONFLICT.into(), vec![], 1), "{j}");
    let text = j.to_string();
    for leak in [
        hidden.to_string(),
        w.site_b.to_string(),
        "16:00".into(),
        "17:00".into(),
        "Maths".into(),
    ] {
        assert!(!text.contains(&leak), "the refusal names {leak}: {text}");
    }
    let (st, j) = w
        .occ(
            &w.admin.clone(),
            w.site_a,
            (ta, ca),
            Some(room),
            "2026-12-08T15:01:00Z",
            "2026-12-08T16:01:00Z",
        )
        .await;
    assert_eq!(
        refusal(st, &j),
        (409, CONFLICT.into(), sorted(&[hidden]), 0)
    );
    w.done().await;
}

/// P8: a site-A coordinator planning a provider, then a beneficiary, already booked at site B is refused, the
/// refusal names no site-B record, and the kernel's dry run of the same write gives the same hidden count.
#[tokio::test]
async fn p8_provider_and_beneficiary_clash_hidden_count_and_dry_run() {
    let Some(w) = world().await else { return };
    let (ta, ca) = w.people(w.site_a).await;
    let (tb, cb) = w.people(w.site_b).await;
    // The site-A tutor and the site-A child each have a session at site B (planned by the network coordinator).
    let b1 = w
        .occ_ok(
            w.site_b,
            (ta, cb),
            None,
            "2026-12-08T16:00:00Z",
            "2026-12-08T17:00:00Z",
        )
        .await;
    let b2 = w
        .occ_ok(
            w.site_b,
            (tb, ca),
            None,
            "2026-12-10T16:00:00Z",
            "2026-12-10T17:00:00Z",
        )
        .await;
    let coord = w.coord_a.clone();
    let ctx = RequestCtx::user(w.tenant, ActorId(w.coord_a_id));
    let (_, c_other) = w.people(w.site_a).await;
    let (t_other, _) = w.people(w.site_a).await;
    for (day, who, hidden) in [
        ("2026-12-08", (ta, c_other), b1),
        ("2026-12-10", (t_other, ca), b2),
    ] {
        let at = |hm: &str| format!("{day}T{hm}:00Z");
        let (st, j) = w
            .occ(&coord, w.site_a, who, None, &at("15:00"), &at("16:00"))
            .await;
        assert_eq!(st, StatusCode::CREATED, "adjacent accepted: {j}");
        let (st, j) = w
            .occ(&coord, w.site_a, who, None, &at("16:59"), &at("17:59"))
            .await;
        assert_eq!(refusal(st, &j), (409, CONFLICT.into(), vec![], 1), "{j}");
        let text = j.to_string();
        for leak in [hidden.to_string(), w.site_b.to_string()] {
            assert!(!text.contains(&leak), "the refusal names {leak}: {text}");
        }
        // The dry run: same refusal, same count, nothing kept.
        let fields = Record::from([
            ("site_id".to_string(), Value::Uuid(w.site_a)),
            ("provider_id".to_string(), Value::Uuid(who.0)),
            ("beneficiary_id".to_string(), Value::Uuid(who.1)),
            ("title".to_string(), Value::Text("Maths".into())),
            (
                "starts_at".to_string(),
                Value::Time(at("16:59").parse().unwrap()),
            ),
            (
                "ends_at".to_string(),
                Value::Time(at("17:59").parse().unwrap()),
            ),
        ]);
        let dry =
            w.s.kernel
                .dry_run(
                    &ctx,
                    vec![Write::Create {
                        entity: "occurrences".into(),
                        fields,
                    }],
                )
                .await;
        match dry {
            Err(PortError::Refused(r)) => {
                assert_eq!(r.code, CONFLICT);
                assert_eq!(r.params["hidden"], json!(1));
                assert_eq!(r.params["conflicts"], json!([]));
            }
            other => panic!("dry run: {other:?}"),
        }
    }
    w.done().await;
}

/// Concurrent writers (spike S10, design B): eight simultaneous bookings of one room at overlapping times, each
/// with its own tutor and child, keep exactly one, round after round. Without the lock taken before the lookup,
/// two writers that both read before either commits would both book.
#[tokio::test]
async fn concurrent_bookings_of_one_slot_keep_one() {
    let Some(w) = world().await else { return };
    let room = w.room(w.site_a, "Room 1").await;
    let mut people = vec![];
    for _ in 0..8 {
        people.push(w.people(w.site_a).await);
    }
    for round in 0..12 {
        let day = 2 + round;
        let mut tasks = vec![];
        for (i, who) in people.iter().enumerate() {
            let (s, tok) = (w.s.clone(), w.admin.clone());
            let body = W::occ_body(
                w.site_a,
                *who,
                Some(room),
                &format!("2027-02-{day:02}T16:{i:02}:00Z"),
                &format!("2027-02-{day:02}T17:{i:02}:00Z"),
            );
            tasks.push(tokio::spawn(async move {
                let req = Request::builder()
                    .method("POST")
                    .uri("/v1/occurrences")
                    .header("authorization", format!("Bearer {tok}"))
                    .header("content-type", "application/json")
                    .body(Body::from(body.to_string()))
                    .unwrap();
                app(s).oneshot(req).await.unwrap().status()
            }));
        }
        let mut created = 0;
        for t in tasks {
            let st = t.await.unwrap();
            assert!(
                st == StatusCode::CREATED || st == StatusCode::CONFLICT,
                "round {round}: {st}"
            );
            created += usize::from(st == StatusCode::CREATED);
        }
        assert_eq!(
            created, 1,
            "concurrent writers both booked in round {round}"
        );
    }
    w.done().await;
}

impl W {
    /// An event `[start, end)` at `site` provided by `who.0`, organised by `organisers`.
    fn event_body(site: Uuid, who: (Uuid, Uuid), organisers: &[Uuid], start: &str, end: &str) -> J {
        let mut b = Self::occ_body(site, who, None, start, end);
        b["kind"] = json!("field_event");
        b["organisers"] = json!(organisers);
        b
    }

    async fn event(
        &self,
        who: (Uuid, Uuid),
        organisers: &[Uuid],
        start: &str,
        end: &str,
    ) -> (StatusCode, J) {
        let b = Self::event_body(self.site_a, who, organisers, start, end);
        self.req("POST", "/v1/occurrences", &self.admin, Some(b))
            .await
    }

    async fn add(&self, tok: &str, occ: Uuid, party: Uuid, role: &str) -> (StatusCode, J) {
        let path = format!("/v1/occurrences/{occ}/participants");
        let b = json!({ "party_id": party, "role": role });
        self.req("POST", &path, tok, Some(b)).await
    }
}

/// The fields the first listed clash names.
fn on(j: &J) -> J {
    j["params"]["conflicts"][0]["on"].clone()
}

/// Everyone who runs a session is checked, not its provider alone: an organiser is refused a second event at the
/// same time, a session they would provide and an event they are added to, and an event is not moved onto their
/// session. An adjacent slot, a cancelled event and their own joint group stay free.
#[tokio::test]
async fn an_organiser_is_in_one_place_at_a_time() {
    let Some(w) = world().await else { return };
    let admin = w.admin.clone();
    let (busy, child) = w.people(w.site_a).await;
    let (a, b) = (w.people(w.site_a).await, w.people(w.site_a).await);
    let c = w.people(w.site_a).await;
    let (st, j) = w
        .event(a, &[busy], "2026-12-08T10:00:00Z", "2026-12-08T12:00:00Z")
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let first = uuid(&j["id"]);
    let clash = (409, CONFLICT.to_string(), vec![first.to_string()], 0);

    // A second event of theirs: adjacent, then one minute into the first.
    let (st, j) = w
        .event(b, &[busy], "2026-12-08T12:00:00Z", "2026-12-08T13:00:00Z")
        .await;
    assert_eq!(st, StatusCode::CREATED, "adjacent: {j}");
    let next = uuid(&j["id"]);
    let (st, j) = w
        .event(b, &[busy], "2026-12-08T09:00:00Z", "2026-12-08T10:01:00Z")
        .await;
    assert_eq!(refusal(st, &j), clash, "an organiser of two events: {j}");
    assert_eq!(on(&j), json!(["participation"]));

    // A session they would provide, then an event at the time of a session they provide.
    let (st, j) = w
        .occ(
            &admin,
            w.site_a,
            (busy, child),
            None,
            "2026-12-08T11:00:00Z",
            "2026-12-08T11:30:00Z",
        )
        .await;
    assert_eq!(refusal(st, &j), clash, "a provider who organises: {j}");
    let own = w
        .occ_ok(
            w.site_a,
            (busy, child),
            None,
            "2026-12-09T10:00:00Z",
            "2026-12-09T11:00:00Z",
        )
        .await;
    let taught = (409, CONFLICT.to_string(), vec![own.to_string()], 0);
    let (st, j) = w
        .event(b, &[busy], "2026-12-09T10:30:00Z", "2026-12-09T11:30:00Z")
        .await;
    assert_eq!(refusal(st, &j), taught, "an organiser who provides: {j}");

    // Added to an event already planned: refused as an organiser; a role that runs nothing is not checked.
    let (st, j) = w
        .event(c, &[a.0], "2026-12-09T10:30:00Z", "2026-12-09T11:30:00Z")
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let other = uuid(&j["id"]);
    let (st, j) = w.add(&admin, other, busy, "organiser").await;
    assert_eq!(refusal(st, &j), taught, "added to an event: {j}");
    let (st, j) = w.add(&admin, other, child, "beneficiary").await;
    assert_eq!(st, StatusCode::CREATED, "a guest is not checked: {j}");

    // Moved onto the session their organiser provides.
    let moved = |s: &str, e: &str| json!({ "inputs": { "starts_at": s, "ends_at": e, "reason": "schedule_change" } });
    let path = format!("/v1/commands/occurrences/{next}/move");
    let (st, j) = w
        .req(
            "POST",
            &path,
            &admin,
            Some(moved("2026-12-09T10:59:00Z", "2026-12-09T11:59:00Z")),
        )
        .await;
    assert_eq!(refusal(st, &j), taught, "a move: {j}");
    let (st, j) = w
        .req(
            "POST",
            &path,
            &admin,
            Some(moved("2026-12-09T11:00:00Z", "2026-12-09T12:00:00Z")),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "a move to a free slot: {j}");

    // A cancelled event frees its organisers.
    w.ok(
        "POST",
        &format!("/v1/commands/occurrences/{first}/cancel"),
        Some(json!({ "inputs": { "reason": "site_closed" } })),
    )
    .await;
    w.occ_ok(
        w.site_a,
        (busy, child),
        None,
        "2026-12-08T11:00:00Z",
        "2026-12-08T11:30:00Z",
    )
    .await;

    // The organiser of a joint session provides one of its children: one slot by design.
    let (s, e) = ("2026-12-10T10:00:00Z", "2026-12-10T11:00:00Z");
    let mut joint = W::event_body(w.site_a, a, &[busy], s, e);
    joint["kind"] = json!("joint");
    let j = w.ok("POST", "/v1/occurrences", Some(joint)).await;
    let mut part = W::occ_body(w.site_a, (busy, child), None, s, e);
    part["parent_id"] = j["id"].clone();
    let (st, j) = w.req("POST", "/v1/occurrences", &admin, Some(part)).await;
    assert_eq!(st, StatusCode::CREATED, "its own group: {j}");
    w.done().await;
}

/// A clash the planner may not see is counted, never named, through the roster as through a field.
#[tokio::test]
async fn an_organiser_busy_at_another_site_is_only_counted() {
    let Some(w) = world().await else { return };
    let (busy, child) = w.people(w.site_a).await;
    let far = w.people(w.site_b).await;
    let (s, e) = ("2026-12-08T10:00:00Z", "2026-12-08T11:00:00Z");
    let hidden = w
        .ok(
            "POST",
            "/v1/occurrences",
            Some(W::event_body(w.site_b, far, &[busy], s, e)),
        )
        .await;
    let coord = w.coord_a.clone();
    let (st, j) = w.occ(&coord, w.site_a, (busy, child), None, s, e).await;
    assert_eq!(refusal(st, &j), (409, CONFLICT.into(), vec![], 1), "{j}");
    assert!(!j.to_string().contains(hidden["id"].as_str().unwrap()));
    w.done().await;
}

/// Two writers at once never put one organiser in two places: added to two overlapping events together, and added
/// to an event while it moves onto a session they provide.
#[tokio::test]
async fn an_organiser_is_kept_in_one_place_by_concurrent_writers() {
    let Some(w) = world().await else { return };
    let admin = w.admin.clone();
    let (busy, child) = w.people(w.site_a).await;
    let (a, b) = (w.people(w.site_a).await, w.people(w.site_a).await);
    for day in 1..=12 {
        let at = |h: u32| format!("2027-02-{day:02}T{h:02}:00:00Z");
        let mut ids = vec![];
        for (who, from) in [(a, 8), (b, 8), (a, 12)] {
            let (st, j) = w.event(who, &[who.0], &at(from), &at(from + 1)).await;
            assert_eq!(st, StatusCode::CREATED, "{j}");
            ids.push(uuid(&j["id"]));
        }
        w.occ_ok(w.site_a, (busy, child), None, &at(15), &at(16))
            .await;
        let (x, y) = tokio::join!(
            w.add(&admin, ids[0], busy, "organiser"),
            w.add(&admin, ids[1], busy, "organiser"),
        );
        let ok = [x.0, y.0].iter().filter(|s| s.is_success()).count();
        assert_eq!(
            ok, 1,
            "one organiser in two events on day {day}: {x:?} {y:?}"
        );

        let path = format!("/v1/commands/occurrences/{}/move", ids[2]);
        let slot = json!({ "inputs": { "starts_at": at(15), "ends_at": at(16), "reason": "schedule_change" } });
        let (x, y) = tokio::join!(
            w.req("POST", &path, &admin, Some(slot)),
            w.add(&admin, ids[2], busy, "organiser"),
        );
        let ok = [x.0, y.0].iter().filter(|s| s.is_success()).count();
        assert_eq!(ok, 1, "moved onto their session on day {day}: {x:?} {y:?}");
    }
    w.done().await;
}

/// A clash older than the rule (two events of one organiser, written before it) keeps no session from starting: a
/// step of the lifecycle puts nobody in a new slot.
#[tokio::test]
async fn an_older_clash_never_keeps_a_session_from_starting() {
    let Some(w) = world().await else { return };
    let (busy, _) = w.people(w.site_a).await;
    let (a, b) = (w.people(w.site_a).await, w.people(w.site_a).await);
    let (s, e) = ("2026-12-08T10:00:00Z", "2026-12-08T11:00:00Z");
    let (_, j) = w.event(a, &[busy], s, e).await;
    let first = uuid(&j["id"]);
    let (_, j) = w.event(b, &[b.0], s, e).await;
    let second = uuid(&j["id"]);
    w.db.exec(&format!(
        "INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role) \
         VALUES ('{}', '{}', '{second}', '{}', '{busy}', 'organiser')",
        w.tenant.0,
        Uuid::new_v4(),
        w.site_a
    ))
    .await;
    w.ok(
        "POST",
        "/test/clock",
        Some(json!({ "set": "2026-12-08T10:05:00Z" })),
    )
    .await;
    w.ok("POST", "/test/timers/run", None).await;
    for id in [first, second] {
        let j = w.ok("GET", &format!("/v1/occurrences/{id}"), None).await;
        assert_eq!(j["status"], "in_progress", "an older clash: {j}");
    }
    w.done().await;
}

/// A substitute runs the session too: refused where they already provide, and not free to provide at that time.
#[tokio::test]
async fn a_substitute_is_in_one_place_at_a_time() {
    let Some(w) = world().await else { return };
    let (busy, child) = w.people(w.site_a).await;
    let (a, b) = (w.people(w.site_a).await, w.people(w.site_a).await);
    let ctx = RequestCtx::user(w.tenant, ActorId(w.coord_a_id));
    let with = |s: &str, e: &str| {
        Record::from([
            ("site_id".to_string(), Value::Uuid(w.site_a)),
            ("provider_id".to_string(), Value::Uuid(a.0)),
            ("beneficiary_id".to_string(), Value::Uuid(a.1)),
            ("substitute_id".to_string(), Value::Uuid(busy)),
            ("title".to_string(), Value::Text("Maths".into())),
            ("starts_at".to_string(), Value::Time(s.parse().unwrap())),
            ("ends_at".to_string(), Value::Time(e.parse().unwrap())),
        ])
    };
    let (s, e) = ("2026-12-08T10:00:00Z", "2026-12-08T11:00:00Z");
    w.occ_ok(w.site_a, (busy, child), None, s, e).await;
    match w.s.kernel.create(&ctx, "occurrences", with(s, e)).await {
        Err(PortError::Refused(r)) => assert_eq!(r.code, CONFLICT),
        other => panic!("a substitute who provides elsewhere: {other:?}"),
    }
    let (s, e) = ("2026-12-08T12:00:00Z", "2026-12-08T13:00:00Z");
    let free = w.s.kernel.create(&ctx, "occurrences", with(s, e)).await;
    free.expect("a free substitute");
    let (st, j) = w.occ(&w.admin, w.site_a, (busy, b.1), None, s, e).await;
    assert_eq!(st, StatusCode::CONFLICT, "a provider who substitutes: {j}");
    w.done().await;
}

/// A guest runs nothing: they provide a session during the event, and the event moves onto another of theirs.
#[tokio::test]
async fn a_guest_of_an_event_stays_free() {
    let Some(w) = world().await else { return };
    let (guest, child) = w.people(w.site_a).await;
    let a = w.people(w.site_a).await;
    let (s, e) = ("2026-12-08T10:00:00Z", "2026-12-08T11:00:00Z");
    let (st, j) = w.event(a, &[a.0], s, e).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let event = uuid(&j["id"]);
    let (st, j) = w.add(&w.admin, event, guest, "beneficiary").await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let who = (guest, child);
    let (st, j) = w.occ(&w.admin, w.site_a, who, None, s, e).await;
    assert_eq!(st, StatusCode::CREATED, "a guest who provides: {j}");
    let (s, e) = ("2026-12-08T14:00:00Z", "2026-12-08T15:00:00Z");
    w.occ_ok(w.site_a, who, None, s, e).await;
    let to = json!({ "inputs": { "starts_at": s, "ends_at": e, "reason": "schedule_change" } });
    let path = format!("/v1/commands/occurrences/{event}/move");
    let (st, j) = w.req("POST", &path, &w.admin, Some(to)).await;
    assert_eq!(st, StatusCode::OK, "a move onto a guest's session: {j}");
    w.done().await;
}

/// Three events at once with the same six organisers, each naming them from another one on: one is created, the others
/// are told of the clash and never that the write was contended.
#[tokio::test]
async fn events_sharing_organisers_at_once_are_told_of_the_clash() {
    let Some(w) = world().await else { return };
    let (mut on, mut leads) = (vec![], vec![]);
    for _ in 0..6 {
        on.push(w.people(w.site_a).await.0);
    }
    for _ in 0..3 {
        leads.push(w.people(w.site_a).await);
    }
    for day in 1..=6 {
        let (s, e) = (
            format!("2027-03-{day:02}T10:00:00Z"),
            format!("2027-03-{day:02}T11:00:00Z"),
        );
        let event = |i: usize| {
            let (w, s, e, lead) = (&w, &s, &e, leads[i]);
            let mut six = on.clone();
            six.rotate_left(2 * i);
            async move { w.event(lead, &six, s, e).await }
        };
        let (a, b, c) = tokio::join!(event(0), event(1), event(2));
        let mut made = 0;
        for (st, j) in [a, b, c] {
            if st == StatusCode::CREATED {
                made += 1;
            } else {
                assert_eq!(
                    j["code"], CONFLICT,
                    "told something else than the clash: {j}"
                );
            }
        }
        assert_eq!(made, 1, "events with the same organisers on day {day}");
    }
    w.done().await;
}
