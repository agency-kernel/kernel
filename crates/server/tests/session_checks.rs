//! The checks of a session (k-session-states): cancelled only before its start, a room's head count that warns or
//! refuses, and how far back one may be entered; each setting with two agencies on different values. Real database,
//! real HTTP router, controlled clock.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

/// An agency with one school, its coordinator and a school year.
struct Agency {
    tenant: TenantId,
    site: Uuid,
    staff: String,
    period: Uuid,
}

struct W {
    db: TestDb,
    s: Shared,
    a: Agency,
    b: Agency,
}

async fn world() -> Option<W> {
    let m = manifest::tutoring();
    let db = TestDb::new().await?;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let s: Shared = Arc::new(AppState {
        kernel: Arc::new(
            server::edge::widest_rates(m)
                .into_iter()
                .fold(db.kernel_on(clock.clone(), m), |k, (key, v)| {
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
    let a = agency(&db, &s).await;
    let b = agency(&db, &s).await;
    Some(W { db, s, a, b })
}

async fn agency(db: &TestDb, s: &Shared) -> Agency {
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site, staff) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_org(tenant, &[(net, None), (site, Some(net))]).await;
    for role in ["coordinator", "test_admin"] {
        db.bootstrap_member(tenant, ActorId(staff), net, role, &[net])
            .await;
    }
    let staff = s.auth.issue(tenant, ActorId(staff), 3600).unwrap();
    let post = |path, b| send(s, "POST", path, &staff, Some(b));
    let (st, j) = post("/test/clock", json!({ "set": "2027-01-02T10:00:00Z" })).await;
    assert_eq!(st, 200, "{j}");
    let (st, j) = post(
        "/v1/periods",
        json!({ "org_unit_id": site, "kind": "school_year", "name": "2026-2027", "starts_on": "2026-09-01",
            "ends_on": "2027-06-30", "time_zone": "Europe/Paris", "closed_days": [] }),
    )
    .await;
    assert_eq!(st, 201, "{j}");
    Agency {
        tenant,
        site,
        period: id(&j["id"]),
        staff,
    }
}

async fn send(s: &Shared, method: &str, path: &str, tok: &str, body: Option<J>) -> (u16, J) {
    let req = Request::builder()
        .method(method)
        .uri(path)
        .header("authorization", format!("Bearer {tok}"))
        .header("content-type", "application/json")
        .body(body.map_or(Body::empty(), |j| Body::from(j.to_string())))
        .unwrap();
    let resp = app(s.clone()).oneshot(req).await.unwrap();
    let st = resp.status().as_u16();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
}

fn id(j: &J) -> Uuid {
    Uuid::parse_str(j.as_str().unwrap_or_else(|| panic!("not a uuid: {j}"))).unwrap()
}

impl W {
    async fn ok(&self, a: &Agency, method: &str, path: &str, body: Option<J>) -> J {
        let (st, j) = send(&self.s, method, path, &a.staff, body).await;
        assert!((200..300).contains(&st), "{method} {path}: {st} {j}");
        j
    }

    async fn people(&self, a: &Agency) -> (Uuid, Uuid) {
        let at = Some(json!({ "site": a.site }));
        let t = self
            .ok(a, "POST", "/test/scenarios/provider_ready", at.clone())
            .await;
        let f = self
            .ok(a, "POST", "/test/scenarios/family_with_child", at)
            .await;
        (id(&t["tutor"]), id(&f["child"]))
    }

    async fn set(&self, a: &Agency, key: &str, value: J) {
        self.db
            .exec(&format!(
                "INSERT INTO config_values (tenant_id, id, key, value) VALUES ('{}', '{}', '{key}', '{value}')",
                a.tenant.0,
                Uuid::now_v7()
            ))
            .await;
    }

    async fn clock(&self, a: &Agency, at: &str) {
        self.ok(a, "POST", "/test/clock", Some(json!({ "set": at })))
            .await;
        self.ok(a, "POST", "/test/timers/run", None).await;
    }

    async fn room(&self, a: &Agency, seats: i64) -> Uuid {
        let b = json!({ "site_id": a.site, "name": Uuid::new_v4().to_string(), "capacity": seats });
        id(&self.ok(a, "POST", "/v1/records/classroom", Some(b)).await["id"])
    }

    /// A one-hour session in person with new people, `more` on top.
    async fn body(&self, a: &Agency, start: &str, more: J) -> J {
        let (tutor, child) = self.people(a).await;
        let end = start
            .parse::<kernel_api::DateTime<kernel_api::Utc>>()
            .unwrap()
            + std::time::Duration::from_secs(3600);
        let mut b = json!({ "site_id": a.site, "provider_id": tutor, "beneficiary_id": child, "title": "Maths",
            "starts_at": start, "ends_at": end.to_rfc3339(), "delivery_mode": "in_person" });
        for (k, v) in more.as_object().unwrap() {
            b[k] = v.clone();
        }
        b
    }

    async fn create(&self, a: &Agency, b: J) -> (u16, J) {
        send(&self.s, "POST", "/v1/occurrences", &a.staff, Some(b)).await
    }

    async fn cancel(&self, a: &Agency, session: &J, query: &str) -> (u16, J) {
        let path = format!(
            "/v1/commands/occurrences/{}/cancel{query}",
            session.as_str().unwrap()
        );
        let b = json!({ "inputs": { "reason": "site_closed" } });
        send(&self.s, "POST", &path, &a.staff, Some(b)).await
    }

    async fn done(self) {
        let W { db, s, .. } = self;
        drop(s);
        db.drop_db().await;
    }
}

/// A session is cancelled before its start only. A remote one is under way from its join window on and still may be;
/// once started, the command, its preview and the row's own flag all say no.
#[tokio::test]
async fn a_session_is_cancelled_only_before_it_starts() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let at = "2027-01-05T16:00:00Z";
    let mut made = vec![];
    for mode in ["in_person", "remote", "remote"] {
        let b = w.body(a, at, json!({ "delivery_mode": mode })).await;
        let (st, j) = w.create(a, b).await;
        assert_eq!(st, 201, "{j}");
        made.push(j["id"].clone());
    }
    w.clock(a, "2027-01-05T15:55:00Z").await;
    let path = format!("/v1/occurrences/{}", made[1].as_str().unwrap());
    let j = w.ok(a, "GET", &path, None).await;
    assert_eq!(j["status"], "in_progress", "the join window is open: {j}");
    let (st, j) = w.cancel(a, &made[1], "").await;
    assert_eq!(st, 200, "cancelled in the join window: {j}");

    w.clock(a, at).await;
    for session in [&made[0], &made[2]] {
        for query in ["?dry_run=true", ""] {
            let (st, j) = w.cancel(a, session, query).await;
            assert_eq!(
                (st, &j["code"]),
                (409, &json!("occurrence.already_started")),
                "a session that started is cancelled{query}: {j}"
            );
        }
    }
    let list = w.ok(a, "GET", "/v1/records/occurrence", None).await;
    let row = |id: &J| {
        let items = list["items"].as_array().unwrap();
        items.iter().find(|o| o["id"] == *id).unwrap().clone()
    };
    assert_eq!(row(&made[0])["_can"]["cancel"], false, "{list}");
    w.done().await;
}

/// A session is entered after the fact back to the agency's own number of days, whole local days: agency A today
/// only, agency B two days. A session to come is not concerned.
#[tokio::test]
async fn a_session_is_entered_back_to_the_agencys_days() {
    let Some(w) = world().await else { return };
    // Paris is an hour ahead: 10 January starts at 23:00Z on the 9th.
    for (a, days, first, before) in [
        (&w.a, 0, "2027-01-09T23:00:00Z", "2027-01-09T22:59:00Z"),
        (&w.b, 2, "2027-01-07T23:00:00Z", "2027-01-07T22:59:00Z"),
    ] {
        w.set(a, "occurrence.entry_back_days", json!(days)).await;
        w.set(a, "tenant.time_zone", json!("Europe/Paris")).await;
        w.clock(a, "2027-01-10T12:00:00Z").await;
        for ok in [first, "2027-01-20T12:00:00Z"] {
            let (st, j) = w.create(a, w.body(a, ok, json!({})).await).await;
            assert_eq!(st, 201, "{days} days back, {ok}: {j}");
        }
        let b = w.body(a, before, json!({})).await;
        for query in ["?dry_run=true", ""] {
            let path = format!("/v1/occurrences{query}");
            let (st, j) = send(&w.s, "POST", &path, &a.staff, Some(b.clone())).await;
            assert_eq!(
                (st, &j["code"], &j["params"]["earliest"]),
                (
                    409,
                    &json!("occurrence.entered_too_late"),
                    &json!(format!("2027-01-{:02}", 10 - days))
                ),
                "entered further back than {days} days{query}: {j}"
            );
        }
    }
    w.done().await;
}

/// A room with too few seats: agency B is only warned by the preview, agency A is refused wherever a session gets its
/// room, its places or a participant. The tutor and the organisers take no seat.
#[tokio::test]
async fn a_room_too_small_warns_or_refuses_as_the_agency_says() {
    let Some(w) = world().await else { return };
    w.set(&w.a, "occurrence.room_seats_policy", json!("refuse"))
        .await;
    let small = |st: u16, j: &J| (st, j["code"].clone(), j["params"].clone());
    let no = |seats: i64, expected: i64| {
        let p = json!({ "seats": seats, "expected": expected });
        (409, json!("occurrence.room_too_small"), p)
    };
    let (room_a, room_b) = (w.room(&w.a, 2).await, w.room(&w.b, 2).await);
    let at = |day: u32| format!("2027-01-{day:02}T16:00:00Z");

    let b = w
        .body(
            &w.b,
            &at(5),
            json!({ "classroom_id": room_b, "max_participants": 3 }),
        )
        .await;
    let j = w
        .ok(
            &w.b,
            "POST",
            "/v1/occurrences?dry_run=true",
            Some(b.clone()),
        )
        .await;
    assert_eq!(j["checks"]["classroom_id"]["fits"], false, "{j}");
    assert_eq!(w.create(&w.b, b).await.0, 201, "agency B is only warned");

    let a = &w.a;
    let mut b = w
        .body(
            a,
            &at(5),
            json!({ "classroom_id": room_a, "max_participants": 3 }),
        )
        .await;
    let (st, j) = w.create(a, b.clone()).await;
    assert_eq!(small(st, &j), no(2, 3), "created with more places: {j}");
    b["max_participants"] = J::Null;
    let (st, j) = w.create(a, b).await;
    assert_eq!(st, 201, "{j}");
    let session = j["id"].as_str().unwrap().to_string();

    // More places by an edit.
    let edit = |n: i64| json!({ "scope": "this", "max_participants": n });
    let path = format!("/v1/occurrences/{session}/edit");
    let (st, j) = send(&w.s, "POST", &path, &a.staff, Some(edit(3))).await;
    assert_eq!(small(st, &j), no(2, 3), "edited to more places: {j}");
    w.ok(a, "POST", &path, Some(edit(2))).await;

    // One learner more fills it, the next is refused; an organiser takes no seat.
    let path = format!("/v1/occurrences/{session}/participants");
    let mut answers = vec![];
    for role in ["beneficiary", "beneficiary", "organiser"] {
        let (tutor, child) = w.people(a).await;
        let party = if role == "organiser" { tutor } else { child };
        let b = json!({ "party_id": party, "role": role });
        answers.push(send(&w.s, "POST", &path, &a.staff, Some(b)).await);
    }
    assert_eq!(answers[0].0, 201, "{answers:?}");
    let (st, j) = &answers[1];
    assert_eq!(small(*st, j), no(2, 3), "a learner too many: {j}");
    assert_eq!(answers[2].0, 201, "{answers:?}");

    // A series with two learners on its roster besides its own.
    let (tutor, child) = w.people(a).await;
    let mut roster = vec![json!({ "party_id": tutor, "role": "provider" })];
    for _ in 0..2 {
        roster.push(json!({ "party_id": w.people(a).await.1, "role": "beneficiary" }));
    }
    let series = |roster: &[J]| {
        json!({ "site_id": a.site, "provider_id": tutor, "beneficiary_id": child, "period_id": a.period,
            "title": "Maths", "starts_at": "2027-01-11T16:00:00Z", "time_zone": "Europe/Paris",
            "rrule": "FREQ=WEEKLY;BYDAY=MO", "duration_minutes": 60, "until_on": "2027-01-31",
            "classroom_id": room_a, "roster": roster })
    };
    let (st, j) = send(&w.s, "POST", "/v1/series", &a.staff, Some(series(&roster))).await;
    assert_eq!(
        small(st, &j),
        no(2, 3),
        "a series with a learner too many: {j}"
    );
    let j = w
        .ok(a, "POST", "/v1/series", Some(series(&roster[..2])))
        .await;
    // More places on one of its sessions, alone or with something else.
    let path = format!("/v1/occurrences/{}/edit", id(&j["occurrences"][0]["id"]));
    for (key, value) in [
        ("max_participants", json!(9)),
        ("title", json!("New")),
        ("duration_minutes", json!(45)),
    ] {
        let mut b = edit(9);
        b[key] = value;
        let (st, j) = send(&w.s, "POST", &path, &a.staff, Some(b)).await;
        assert_eq!(small(st, &j), no(2, 9), "places edited with {key}: {j}");
    }
    let mut b = edit(2);
    b["title"] = json!("New");
    w.ok(a, "POST", &path, Some(b)).await;

    // The parts of a joint session share its room: the third learner does not fit.
    let b = w.body(a, &at(6), json!({ "kind": "joint" })).await;
    let (_, joint) = w.create(a, b).await;
    let mut parts = vec![];
    for (n, want) in [(1, 201), (2, 201), (3, 409)] {
        let part = json!({ "classroom_id": room_a, "parent_id": joint["id"] });
        let (st, j) = w.create(a, w.body(a, &at(6), part).await).await;
        assert_eq!(st, want, "part {n} of a joint session: {j}");
        parts.push(j["id"].clone());
    }
    // Nor does one added to a part, or a place more on it.
    for part in &parts[..2] {
        let path = format!("/v1/occurrences/{}", id(part));
        let b = json!({ "party_id": w.people(a).await.1, "role": "beneficiary" });
        let url = format!("{path}/participants");
        let (st, j) = send(&w.s, "POST", &url, &a.staff, Some(b)).await;
        assert_eq!(
            small(st, &j),
            no(2, 3),
            "added to a part of a full room: {j}"
        );
        let url = format!("{path}/edit");
        let (st, j) = send(&w.s, "POST", &url, &a.staff, Some(edit(2))).await;
        assert_eq!(small(st, &j), no(2, 3), "a place more on a part: {j}");
        w.ok(a, "POST", &url, Some(edit(1))).await;
    }
    // Someone added to the first part leaves no seat for a second one.
    let b = w.body(a, &at(7), json!({ "kind": "joint" })).await;
    let (_, joint) = w.create(a, b).await;
    let part = json!({ "classroom_id": room_a, "parent_id": joint["id"] });
    let (_, first) = w.create(a, w.body(a, &at(7), part.clone()).await).await;
    let path = format!("/v1/occurrences/{}/participants", id(&first["id"]));
    let b = json!({ "party_id": w.people(a).await.1, "role": "beneficiary" });
    w.ok(a, "POST", &path, Some(b)).await;
    let (st, j) = w.create(a, w.body(a, &at(7), part).await).await;
    assert_eq!(small(st, &j), no(2, 3), "a part beside one with two: {j}");
    w.done().await;
}

/// What a session was planned as stays: no writer sets its outcome, its pair, its kind, its mode or its people by an
/// edit; it has someone who gives it, and each child of a joint session has its own tutor and its own pupil.
#[tokio::test]
async fn a_session_keeps_what_it_was_planned_as() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let at = "2027-01-12T10:00:00Z";
    let (st, held) = w.create(a, w.body(a, at, json!({})).await).await;
    assert_eq!(st, 201, "{held}");
    let (other, pupil) = w.people(a).await;
    let one = format!("/v1/occurrences/{}", held["id"].as_str().unwrap());
    let record = format!("/v1/records/occurrence/{}", held["id"].as_str().unwrap());
    for (field, value) in [
        ("status", json!("done")),
        ("engagement_id", json!(Uuid::new_v4())),
        ("kind", json!("meeting")),
        ("delivery_mode", json!("remote")),
        ("provider_id", json!(other)),
        ("beneficiary_id", json!(pupil)),
        ("organisers", json!([other])),
    ] {
        let mut b = json!({ "scope": "this", "title": "Algebra" });
        b[field] = value.clone();
        let edit = format!("{one}/edit");
        let (st, j) = send(&w.s, "POST", &edit, &a.staff, Some(b)).await;
        assert!(
            (400..500).contains(&st),
            "AN EDIT CHANGES {field}: {st} {j}"
        );
        let b = json!({ field: value, "version": held["version"] });
        let (st, j) = send(&w.s, "PATCH", &record, &a.staff, Some(b)).await;
        assert!(
            (400..500).contains(&st),
            "A RECORD WRITE CHANGES {field}: {st} {j}"
        );
    }
    let now = w.ok(a, "GET", &one, None).await;
    for field in [
        "status",
        "engagement_id",
        "kind",
        "delivery_mode",
        "provider_id",
        "beneficiary_id",
        "title",
    ] {
        assert_eq!(now[field], held[field], "{field} CHANGED: {now}");
    }
    let mut nobody = w.body(a, "2027-01-13T10:00:00Z", json!({})).await;
    nobody.as_object_mut().unwrap().remove("provider_id");
    let (st, j) = w.create(a, nobody).await;
    assert!((400..500).contains(&st), "A SESSION NOBODY GIVES: {st} {j}");
    let alone = w
        .body(
            a,
            "2027-01-13T10:00:00Z",
            json!({ "beneficiary_id": J::Null }),
        )
        .await;
    let (st, j) = w.create(a, alone).await;
    let told = (st, j["code"].as_str());
    assert_eq!(
        told,
        (422, Some("occurrence.beneficiary_required")),
        "A LESSON FOR NOBODY: {j}"
    );
    w.done().await;
}
