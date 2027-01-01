//! A person books their own meeting (k-meeting-booking): the slots open to them, the last place, giving it back, and the
//! attendance that opens the next onboarding step. Real database, real HTTP router, controlled clock.
#![cfg(feature = "testkit")]

use std::collections::BTreeSet;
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
    net: Uuid,
    site: Uuid,
    staff: String,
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
        net,
        site,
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

    fn token(&self, a: &Agency, who: Uuid) -> String {
        self.s
            .auth
            .issue(a.tenant, ActorId(who), 86400 * 60)
            .unwrap()
    }

    /// A meeting of the agency at `start` for an hour, `more` on top; no place is taken.
    async fn meeting(&self, a: &Agency, kind: &str, audience: &str, start: &str, more: J) -> Uuid {
        let (host, named) = self.people(a).await;
        let end = start
            .parse::<kernel_api::DateTime<kernel_api::Utc>>()
            .unwrap()
            + std::time::Duration::from_secs(3600);
        let mut b = json!({ "site_id": a.site, "provider_id": host, "beneficiary_id": named, "title": "Meet us",
            "starts_at": start, "ends_at": end.to_rfc3339(), "delivery_mode": "in_person",
            "kind": "meeting", "meeting_type": kind, "audience": audience });
        for (k, v) in more.as_object().unwrap() {
            b[k] = v.clone();
        }
        id(&self.ok(a, "POST", "/v1/occurrences", Some(b)).await["id"])
    }

    /// A remote collective meeting for `audience`, `more` on top, with a room to join.
    async fn remote(&self, a: &Agency, audience: &str, start: &str, mut more: J) -> Uuid {
        more["delivery_mode"] = json!("remote");
        let m = self.meeting(a, "collective", audience, start, more).await;
        self.room(a, m).await;
        m
    }

    async fn room(&self, a: &Agency, m: Uuid) {
        use kernel_api::Value;
        let link = "https://video.example.test/room";
        let room = kernel_api::Record::from([
            ("id".to_string(), Value::Uuid(Uuid::now_v7())),
            ("occurrence_id".to_string(), Value::Uuid(m)),
            ("room_id".to_string(), Value::Text("room".into())),
            ("join_url".to_string(), Value::Text(link.into())),
        ]);
        let flow = kernel_api::RequestCtx::system(a.tenant, kernel_api::Cause::Flow);
        kernel_api::Records::create(self.s.kernel.as_ref(), &flow, "occurrence_rooms", room)
            .await
            .expect("a room opened by a video adapter");
    }

    /// A guardian of new children of the school: them, their token and the children.
    async fn parent_of(&self, a: &Agency, n: usize) -> (Uuid, String, Vec<Uuid>) {
        let mut children = vec![];
        for _ in 0..n {
            children.push(self.member(a, "learner").await.0);
        }
        let (who, tok) = self.guardian(a, &children).await;
        (who, tok, children)
    }

    async fn guardian(&self, a: &Agency, children: &[Uuid]) -> (Uuid, String) {
        let who = Uuid::new_v4();
        self.db
            .add_guardian(a.tenant, ActorId(who), a.site, children)
            .await;
        (who, self.token(a, who))
    }

    /// Someone new at the agency's school in `role`, and their token.
    async fn member(&self, a: &Agency, role: &str) -> (Uuid, String) {
        let who = Uuid::new_v4();
        self.db
            .bootstrap_member(a.tenant, ActorId(who), a.site, role, &[])
            .await;
        (who, self.token(a, who))
    }

    /// A record a manager of the agency makes (people and reference items are theirs to create).
    async fn made(&self, a: &Agency, entity: &str, body: J) -> J {
        let (_, tok) = self.member(a, "manager").await;
        let path = format!("/v1/records/{entity}");
        let (st, j) = send(&self.s, "POST", &path, &tok, Some(body)).await;
        assert_eq!(st, 201, "{j}");
        j
    }

    async fn call(
        &self,
        tok: &str,
        for_child: Option<Uuid>,
        method: &str,
        path: &str,
        body: Option<J>,
    ) -> (u16, J) {
        let mut req = Request::builder()
            .method(method)
            .uri(format!("/v1/bookings/{path}"))
            .header("authorization", format!("Bearer {tok}"))
            .header("content-type", "application/json");
        if let Some(c) = for_child {
            req = req.header("x-acting-for", c.to_string());
        }
        let req = req
            .body(body.map_or(Body::empty(), |j| Body::from(j.to_string())))
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status().as_u16();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    async fn book(&self, tok: &str, meeting: Uuid) -> (u16, J) {
        self.call(tok, None, "POST", &meeting.to_string(), None)
            .await
    }

    /// The slots open to `tok`: (meeting, places left, booked).
    async fn open(&self, tok: &str, for_child: Option<Uuid>) -> Vec<(Uuid, i64, bool)> {
        let (st, j) = self.call(tok, for_child, "GET", "open", None).await;
        assert_eq!(st, 200, "{j}");
        let row = |s: &J| {
            (
                id(&s["id"]),
                s["places_left"].as_i64().unwrap(),
                s["booked"] == json!(true),
            )
        };
        j["items"].as_array().unwrap().iter().map(row).collect()
    }

    async fn places(&self, meeting: Uuid) -> i64 {
        self.db
            .scalar(&format!(
                "SELECT count(*) FROM participations WHERE occurrence_id = '{meeting}' AND status = 'active'"
            ))
            .await
    }

    /// A pupil of the agency whose name its staff read.
    async fn named(&self, first: &str) -> Uuid {
        let (who, _) = self.member(&self.a, "learner").await;
        let (a, manager) = (&self.a, Uuid::new_v4());
        for role in ["coordinator", "manager"] {
            self.db
                .bootstrap_member(a.tenant, ActorId(manager), a.net, role, &[a.net])
                .await;
        }
        let b = json!({ "site_id": a.site, "first_name": first, "last_name": "Test", "kind": "learner", "actor_id": who });
        let tok = self.token(a, manager);
        let (st, j) = send(&self.s, "POST", "/v1/records/individual", &tok, Some(b)).await;
        assert_eq!(st, 201, "{j}");
        who
    }

    async fn done(self) {
        let W { db, s, .. } = self;
        drop(s);
        db.drop_db().await;
    }
}

fn code(r: &(u16, J)) -> (u16, &str) {
    (r.0, r.1["code"].as_str().unwrap_or_default())
}

/// The slots offered are the upcoming, planned meetings for the person's role at their school, with a place left. The
/// answer says how many places are left and nothing of who took the others.
#[tokio::test]
async fn slots_are_offered_to_their_audience_without_names() {
    let Some(w) = world().await else { return };
    let at = "2027-01-08T16:00:00Z";
    let info = w
        .meeting(
            &w.a,
            "information",
            "tutors",
            at,
            json!({ "max_participants": 3 }),
        )
        .await;
    let welcome = w
        .meeting(
            &w.a,
            "welcome",
            "guardians",
            "2027-01-09T16:00:00Z",
            json!({}),
        )
        .await;
    let theirs = w
        .meeting(&w.b, "information", "tutors", at, json!({}))
        .await;
    let tutorial = w
        .meeting(
            &w.a,
            "information",
            "tutors",
            at,
            json!({ "kind": "tutorial", "meeting_type": null, "audience": null }),
        )
        .await;
    let past = w
        .meeting(
            &w.a,
            "information",
            "tutors",
            "2027-01-03T16:00:00Z",
            json!({}),
        )
        .await;
    let cancelled = w
        .meeting(
            &w.a,
            "information",
            "tutors",
            "2027-01-10T16:00:00Z",
            json!({}),
        )
        .await;
    let why = json!({ "inputs": { "reason": "site_closed" } });
    w.ok(
        &w.a,
        "POST",
        &format!("/v1/commands/occurrences/{cancelled}/cancel"),
        Some(why),
    )
    .await;
    w.clock(&w.a, "2027-01-04T10:00:00Z").await;
    let (first, first_tok) = w.member(&w.a, "tutor").await;
    let (_, tok) = w.member(&w.a, "tutor").await;
    let (_, parent) = w.member(&w.a, "parent").await;
    let (_, pupil) = w.member(&w.a, "learner").await;
    // A school of the same agency they do not belong to.
    let far = Uuid::new_v4();
    w.db.add_org(w.a.tenant, &[(far, None)]).await;
    let stranger = Uuid::new_v4();
    w.db.bootstrap_member(w.a.tenant, ActorId(stranger), far, "tutor", &[])
        .await;
    let stranger = w.token(&w.a, stranger);

    assert_eq!(w.book(&first_tok, info).await.0, 200);
    // Past, and not yet settled by the clock.
    w.db.exec(&format!(
        "UPDATE occurrences SET status = 'planned' WHERE id = '{past}'"
    ))
    .await;
    let offered = w.open(&tok, None).await;
    assert!(
        !offered.iter().any(|s| s.0 == past),
        "a past slot is offered"
    );
    assert_eq!(offered, [(info, 2, false)], "a tutor's slots");
    assert_eq!(w.open(&first_tok, None).await, [(info, 2, true)]);
    assert_eq!(
        w.open(&parent, None).await,
        [(welcome, 1, false)],
        "one family by default"
    );
    assert_eq!(w.open(&pupil, None).await, [], "a pupil books on their own");
    assert_eq!(
        w.open(&stranger, None).await,
        [],
        "a slot of another school is offered"
    );
    let (_, j) = w.call(&tok, None, "GET", "open", None).await;
    let text = j.to_string();
    assert!(
        !text.contains(&first.to_string()),
        "a booker sees who else is booked: {text}"
    );
    // Neither a full meeting nor another school's takes a place on a short list.
    w.set(&w.a, "booking.slots_max", json!(1)).await;
    w.db.exec(&format!(
        "UPDATE occurrences SET site_id = '{far}' WHERE id = '{info}'"
    ))
    .await;
    let later = w
        .meeting(
            &w.a,
            "information",
            "tutors",
            "2027-01-12T16:00:00Z",
            json!({}),
        )
        .await;
    assert_eq!(
        w.open(&tok, None).await,
        [(later, 20, false)],
        "another school's meeting hides one's own"
    );
    w.db.exec(&format!(
        "UPDATE occurrences SET site_id = '{}' WHERE id = '{info}'",
        w.a.site
    ))
    .await;
    assert_eq!(
        w.open(&tok, None).await.len(),
        1,
        "the list is cut at the setting"
    );
    // What is not offered is not found, whatever the reason; nothing is written.
    for (what, tok, meeting) in [
        ("the wrong role", &parent, info),
        ("a past slot", &tok, past),
        ("another agency", &tok, theirs),
        ("a cancelled meeting", &tok, cancelled),
        ("no meeting people book", &tok, tutorial),
        ("another school", &stranger, info),
        ("a pupil alone", &pupil, welcome),
        ("an unknown one", &tok, Uuid::now_v7()),
    ] {
        assert_eq!(
            code(&w.book(tok, meeting).await),
            (404, "record.not_found"),
            "{what} is booked"
        );
    }
    assert_eq!(w.places(info).await, 1);
    // Nor does the booker, or anyone who has not booked, read the others through the records.
    for tok in [&first_tok, &tok] {
        let path = format!("/v1/records/participation?f.occurrence_id={info}");
        let (st, j) = send(&w.s, "GET", &path, tok, None).await;
        assert_eq!(st, 200);
        let others = j["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p["party_id"] != json!(first))
            .count();
        assert_eq!(others, 0, "{j}");
    }
    w.done().await;
}

/// A role that ended offers nothing any more, while the person's other roles stay.
#[tokio::test]
async fn an_ended_role_books_nothing() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    w.clock(a, "2027-01-04T10:00:00Z").await;
    let (who, tok) = w.member(a, "tutor").await;
    w.db.bootstrap_member(a.tenant, ActorId(who), a.site, "parent", &[])
        .await;
    let of = async |audience: &str| {
        let start = "2027-01-08T16:00:00Z";
        w.meeting(a, "information", audience, start, json!({}))
            .await
    };
    let (tutors, guardians) = (of("tutors").await, of("guardians").await);
    w.db.exec(&format!(
        "UPDATE memberships SET ends_at = '2027-01-05T00:00:00Z' WHERE actor_id = '{who}' AND role = 'tutor'"
    ))
    .await;
    let offered = async || {
        let all = w.open(&tok, None).await;
        all.iter().map(|x| x.0).collect::<Vec<_>>()
    };
    assert!(
        offered().await.contains(&tutors),
        "a role is over before its end"
    );
    w.clock(a, "2027-01-05T10:00:00Z").await;
    assert_eq!(
        offered().await,
        [guardians],
        "a role that ended still books"
    );
    assert_eq!(w.book(&tok, tutors).await.0, 404);
    assert_eq!(w.book(&tok, guardians).await.0, 200);
    w.done().await;
}

/// Someone whose record as a tutor is closed (k-access-end) is offered, books and is invited to nothing for tutors, while
/// their role as a parent stays; one live record as a tutor is enough to keep that role.
#[tokio::test]
async fn a_closed_record_books_nothing() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let (who, tok) = w.member(a, "tutor").await;
    w.db.bootstrap_member(a.tenant, ActorId(who), a.site, "parent", &[])
        .await;
    let record = async |kind: &str| {
        let b = json!({ "site_id": a.site, "first_name": "Tia", "last_name": "New", "kind": kind, "actor_id": who });
        id(&w.made(a, "individual", b).await["id"])
    };
    let (tutor, _) = (record("tutor").await, record("guardian").await);
    let of = async |audience: &str| {
        let more = json!({ "beneficiary_id": null, "organisers": [w.people(a).await.0] });
        w.meeting(a, "collective", audience, "2027-01-08T16:00:00Z", more)
            .await
    };
    let (tutors, guardians) = (of("tutors").await, of("guardians").await);
    let offered = async || {
        let all = w.open(&tok, None).await;
        all.iter().map(|x| x.0).collect::<BTreeSet<_>>()
    };
    let invited = async |m: Uuid| {
        let path = format!("{m}/invited");
        let (st, j) = w.call(&a.staff, None, "GET", &path, None).await;
        assert_eq!(st, 200, "{j}");
        j["items"].as_array().unwrap().iter().any(|x| id(x) == who)
    };
    assert_eq!(offered().await, BTreeSet::from([tutors, guardians]));
    assert!(invited(tutors).await && invited(guardians).await);
    for closed in ["suspended", "archived"] {
        w.db.exec(&format!(
            "UPDATE individuals SET status = '{closed}' WHERE id = '{tutor}'"
        ))
        .await;
        assert_eq!(
            offered().await,
            BTreeSet::from([guardians]),
            "a closed record still books"
        );
        assert_eq!(w.book(&tok, tutors).await.0, 404);
        assert!(!invited(tutors).await, "a closed record is still invited");
        assert!(invited(guardians).await, "the other role went too");
    }
    record("tutor").await;
    assert_eq!(
        offered().await,
        BTreeSet::from([tutors, guardians]),
        "one live record keeps the role"
    );
    assert_eq!(w.book(&tok, tutors).await.0, 200);
    w.done().await;
}

/// Two people racing for the last place: one booking. Booking again changes nothing, giving a place back frees it, and
/// so does the cancellation of the meeting.
#[tokio::test]
async fn the_last_place_is_booked_once() {
    let Some(w) = world().await else { return };
    let mut bookers = vec![];
    for _ in 0..6 {
        bookers.push(w.member(&w.a, "parent").await.1);
    }
    let last = w
        .meeting(
            &w.a,
            "welcome",
            "guardians",
            "2027-01-08T16:00:00Z",
            json!({}),
        )
        .await;
    // One after the other: the only place of another evening is gone.
    let other = w
        .meeting(
            &w.a,
            "welcome",
            "guardians",
            "2027-01-07T16:00:00Z",
            json!({}),
        )
        .await;
    assert_eq!(w.book(&bookers[0], other).await.0, 200);
    let full = w.book(&bookers[1], other).await;
    assert_eq!(
        code(&full),
        (409, "booking.full"),
        "a full meeting is booked"
    );
    let path = format!("{other}/cancel");
    let (st, j) = w.call(&bookers[0], None, "POST", &path, None).await;
    assert_eq!(st, 200, "{j}");
    let why = json!({ "inputs": { "reason": "site_closed" } });
    let path = format!("/v1/commands/occurrences/{other}/cancel");
    w.ok(&w.a, "POST", &path, Some(why)).await;
    let all = futures_join(&w, &bookers, last).await;
    let won: Vec<usize> = (0..6).filter(|i| all[*i].0 == 200).collect();
    assert_eq!(
        (won.len(), w.places(last).await),
        (1, 1),
        "the last place is booked twice: {all:?}"
    );
    for (i, r) in all.iter().enumerate() {
        assert!(
            won.contains(&i) || code(r) == (409, "booking.full"),
            "{r:?}"
        );
    }
    let (winner, loser) = (&bookers[won[0]], &bookers[(won[0] + 1) % 6]);
    let (st, j) = w.book(winner, last).await;
    assert_eq!(
        (st, w.places(last).await),
        (200, 1),
        "booking again changes nothing: {j}"
    );
    assert_eq!(w.open(loser, None).await, [], "a full meeting is offered");
    // One of a kind at a time: the other is on their list, and not counted as one to book.
    let next = w
        .meeting(
            &w.a,
            "welcome",
            "guardians",
            "2027-01-09T16:00:00Z",
            json!({}),
        )
        .await;
    let (_, j) = w.call(winner, None, "GET", "open", None).await;
    let of = |m: Uuid| {
        let mut all = j["items"].as_array().unwrap().iter();
        all.find(|s| s["id"] == json!(m)).unwrap()["to_book"].clone()
    };
    assert_eq!(
        (of(last), of(next), &j["to_book"]),
        (json!(false), json!(false), &json!(0)),
        "a second meeting of a type is counted as one to book: {j}"
    );
    assert_eq!(
        code(&w.book(winner, next).await),
        (409, "booking.already_booked"),
        "one booker holds two meetings"
    );
    // A preview books nothing; giving back frees the place, twice changes nothing.
    let (st, j) = w
        .call(loser, None, "POST", &format!("{next}?dry_run=true"), None)
        .await;
    assert_eq!(
        (st, &j["dry_run"], w.places(next).await),
        (200, &json!(true), 0),
        "a preview books: {j}"
    );
    for _ in 0..2 {
        let (st, j) = w
            .call(winner, None, "POST", &format!("{last}/cancel"), None)
            .await;
        assert_eq!((st, w.places(last).await), (200, 0), "{j}");
    }
    assert_eq!(
        w.book(loser, last).await.0,
        200,
        "a place given back is taken"
    );
    // Cancelled by staff: its booker is free for another.
    let why = json!({ "inputs": { "reason": "site_closed" } });
    w.ok(
        &w.a,
        "POST",
        &format!("/v1/commands/occurrences/{last}/cancel"),
        Some(why),
    )
    .await;
    assert_eq!(
        w.book(loser, next).await.0,
        200,
        "a cancelled meeting holds its booker"
    );
    // How many a meeting takes that says nothing is each agency's setting.
    for (a, max) in [(&w.a, 1), (&w.b, 2)] {
        w.set(a, "booking.default_places", json!(max)).await;
        let m = w
            .meeting(
                a,
                "information",
                "tutors",
                "2027-01-11T16:00:00Z",
                json!({}),
            )
            .await;
        for i in 1..=3 {
            let (_, tok) = w.member(a, "tutor").await;
            assert_eq!(
                w.book(&tok, m).await.0 == 200,
                i <= max,
                "{max} places, booking {i}"
            );
        }
    }
    w.done().await;
}

async fn futures_join(w: &W, toks: &[String], m: Uuid) -> Vec<(u16, J)> {
    let (a, b, c, d, e, f) = tokio::join!(
        w.book(&toks[0], m),
        w.book(&toks[1], m),
        w.book(&toks[2], m),
        w.book(&toks[3], m),
        w.book(&toks[4], m),
        w.book(&toks[5], m)
    );
    vec![a, b, c, d, e, f]
}

/// A guardian books for their own child, by acting for them, and the family takes one place; nobody books for a child
/// who is not theirs.
#[tokio::test]
async fn a_guardian_books_for_their_child() {
    let Some(w) = world().await else { return };
    let (guardian, tok) = w.member(&w.a, "parent").await;
    let (child, _) = w.member(&w.a, "learner").await;
    let (_, other) = w.member(&w.a, "parent").await;
    w.db.exec(&format!(
        "UPDATE memberships SET children = '[\"{child}\"]' WHERE tenant_id = '{}' AND actor_id = '{guardian}'",
        w.a.tenant.0
    ))
    .await;
    let m = w
        .meeting(
            &w.a,
            "welcome",
            "guardians",
            "2027-01-08T16:00:00Z",
            json!({}),
        )
        .await;
    let path = m.to_string();
    let r = w.call(&other, Some(child), "POST", &path, None).await;
    assert_eq!(
        (r.0, w.places(m).await),
        (403, 0),
        "a stranger books for a child: {}",
        r.1
    );
    let (st, j) = w.call(&tok, Some(child), "POST", &path, None).await;
    assert_eq!(st, 200, "{j}");
    assert_eq!(w.open(&tok, Some(child)).await, [(m, 0, true)]);
    let (st, j) = w.book(&tok, m).await;
    assert_eq!(
        (st, w.places(m).await),
        (200, 2),
        "a family takes two places: {j}"
    );
    let by = w.db.scalar(&format!(
        "SELECT count(*) FROM participations WHERE occurrence_id = '{m}' AND booked_by = '{guardian}'"
    )).await;
    assert_eq!(by, 2, "who booked is kept");
    // A colleague acting for an adult books that person's own place, not theirs.
    let (adult, _) = w.member(&w.a, "parent").await;
    let (helper, helping) = w.member(&w.a, "parent").await;
    w.db.exec(&format!(
        "INSERT INTO delegations (tenant_id, id, actor_id, subject_id, org_unit_id)
         VALUES ('{}', gen_random_uuid(), '{helper}', '{adult}', '{}')",
        w.a.tenant.0, w.a.site
    ))
    .await;
    let next = w
        .meeting(
            &w.a,
            "welcome",
            "guardians",
            "2027-01-09T16:00:00Z",
            json!({}),
        )
        .await;
    let r = w
        .call(&helping, Some(adult), "POST", &next.to_string(), None)
        .await;
    assert_eq!(r.0, 200, "{}", r.1);
    let own = w.db.scalar(&format!(
        "SELECT count(*) FROM participations WHERE occurrence_id = '{next}' AND booked_by = '{adult}'"
    ))
    .await;
    assert_eq!(own, 1, "whoever acts for an adult takes their place");
    let (st, j) = w
        .call(&tok, Some(child), "POST", &format!("{m}/cancel"), None)
        .await;
    assert_eq!((st, w.places(m).await), (200, 1), "{j}");
    w.done().await;
}

/// Someone staff took off a meeting is not offered it any more and cannot book it; someone who gave their place back
/// books it again, and that never undoes a later removal.
#[tokio::test]
async fn someone_taken_off_does_not_book_their_way_back() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    w.clock(a, "2027-01-04T10:00:00Z").await;
    let at = "2027-01-08T16:00:00Z";
    let meeting = w
        .meeting(a, "information", "guardians", at, json!({}))
        .await;
    let cancel = format!("{meeting}/cancel");
    let roster = async |path: &str, body: J| {
        let path = format!("/v1/occurrences/{meeting}/{path}");
        w.ok(a, "POST", &path, Some(body)).await;
    };
    let (who, tok) = w.member(a, "parent").await;
    assert_eq!(w.book(&tok, meeting).await.0, 200);
    roster("participants/remove", json!({ "party_id": who })).await;
    assert_eq!(
        w.open(&tok, None).await,
        [],
        "a meeting staff took them off is offered again"
    );
    assert_eq!(
        code(&w.book(&tok, meeting).await),
        (404, "record.not_found")
    );
    assert_eq!(w.places(meeting).await, 0);
    // Staff put them back: the place is theirs, to give back and to book again.
    let add = json!({ "party_id": who, "role": "beneficiary" });
    roster("participants", add).await;
    assert_eq!(w.open(&tok, None).await, [(meeting, 19, true)]);
    assert_eq!(w.call(&tok, None, "POST", &cancel, None).await.0, 200);
    assert_eq!(w.places(meeting).await, 0);
    assert_eq!(w.book(&tok, meeting).await.0, 200, "a place given back");
    assert_eq!(w.places(meeting).await, 1);
    // Having given it back once changes nothing for a later removal.
    roster("participants/remove", json!({ "party_id": who })).await;
    assert_eq!(
        w.open(&tok, None).await,
        [],
        "a place given back once undoes a later removal"
    );
    w.done().await;
}

/// Confirmed attendance dates the person's onboarding step, which opens the next one: this year's day, never one to
/// come; for a welcome meeting it is final, by any route.
#[tokio::test]
async fn attendance_opens_the_next_step() {
    let Some(w) = world().await else { return };
    let staff = w.a.staff.clone();
    let manager = w.member(&w.a, "manager").await.1;
    for (kind, audience, role, person) in [
        ("information", "tutors", "tutor", "tutor"),
        ("welcome", "guardians", "parent", "guardian"),
    ] {
        w.clock(&w.a, "2027-01-04T10:00:00Z").await;
        let (who, tok) = w.member(&w.a, role).await;
        let m = w
            .meeting(&w.a, kind, audience, "2027-01-08T16:00:00Z", json!({}))
            .await;
        assert_eq!(w.book(&tok, m).await.0, 200);
        let confirm = |tok: String, attended: bool| {
            let (w, path) = (&w, format!("{m}/attendance"));
            async move {
                let b = json!({ "party_id": who, "attended": attended });
                w.call(&tok, None, "POST", &path, Some(b)).await
            }
        };
        let early = confirm(staff.clone(), true).await;
        assert_eq!(
            code(&early),
            (409, "booking.attendance_day"),
            "a meeting to come is attended"
        );
        w.clock(&w.a, "2027-01-08T17:30:00Z").await;
        let none = confirm(staff.clone(), true).await;
        assert_eq!(code(&none), (409, "booking.no_person_record"));
        let b = json!({ "site_id": w.a.site, "first_name": "Ada", "last_name": "Low", "kind": person, "actor_id": who });
        let (st, p) = send(&w.s, "POST", "/v1/records/individual", &manager, Some(b)).await;
        assert_eq!(st, 201, "{p}");
        let path = format!("/v1/records/individual/{}", p["id"].as_str().unwrap());
        let step = || async {
            let r = w.ok(&w.a, "GET", &path, None).await;
            (
                r["info_meeting_on"].clone(),
                r["onboarding_done"]["info_meeting"].clone(),
            )
        };
        assert_eq!(step().await, (J::Null, json!(false)));
        let own = confirm(tok.clone(), true).await;
        assert!(
            [403, 404].contains(&own.0),
            "a booker confirms themselves: {own:?}"
        );
        let (st, j) = confirm(staff.clone(), true).await;
        assert_eq!((st, &j["done_on"]), (200, &json!("2027-01-08")), "{j}");
        assert_eq!(
            step().await,
            (json!("2027-01-08"), json!(true)),
            "attendance leaves the next step locked"
        );
        let undo = confirm(staff.clone(), false).await;
        if kind == "information" {
            assert_eq!(
                (undo.0, step().await),
                (200, (J::Null, json!(false))),
                "{undo:?}"
            );
            // Undone again, nothing is taken back: a date noted elsewhere stays, the same day included.
            w.db.exec(&format!(
                "UPDATE individuals SET info_meeting_on = '2027-01-08' WHERE actor_id = '{who}'"
            ))
            .await;
            assert_eq!(confirm(staff.clone(), false).await.0, 200);
            assert_eq!(
                step().await.0,
                json!("2027-01-08"),
                "a date noted elsewhere is erased"
            );
            // Someone who gave their place back did not come.
            let set = |s: &str| {
                format!("UPDATE participations SET status = '{s}' WHERE occurrence_id = '{m}'")
            };
            w.db.exec(&set("removed")).await;
            let gone = confirm(staff.clone(), true).await;
            assert_eq!(
                code(&gone),
                (404, "record.not_found"),
                "someone who gave their place back came"
            );
            w.db.exec(&set("active")).await;
            // The year after, it is too late.
            w.clock(&w.a, "2028-01-03T10:00:00Z").await;
            let late = confirm(staff.clone(), true).await;
            assert_eq!(
                code(&late),
                (409, "booking.attendance_day"),
                "last year's meeting is attended"
            );
        } else {
            assert_eq!(
                code(&undo),
                (409, "field.locked"),
                "a welcome meeting is undone"
            );
            let path = format!("/v1/records/participation?f.occurrence_id={m}");
            let row = w.ok(&w.a, "GET", &path, None).await["items"][0].clone();
            let path = format!("/v1/records/participation/{}", row["id"].as_str().unwrap());
            let set = json!({ "attendance": "absent_excused", "absence_reason": "illness", "version": row["version"] });
            let r = send(&w.s, "PATCH", &path, &staff, Some(set)).await;
            assert_eq!(
                code(&r),
                (409, "field.locked"),
                "a welcome meeting is undone by a plain update"
            );
            assert_eq!(step().await.0, json!("2027-01-08"));
        }
    }
    w.done().await;
}

/// Taking an attendance back takes its own day back only: the booker's other meetings, whoever they booked for and
/// whether they booked them, keep giving theirs, and so does a date staff noted from elsewhere.
#[tokio::test]
async fn taking_one_attendance_back_keeps_the_other_days() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    w.clock(a, "2027-01-04T10:00:00Z").await;
    let (who, tok) = w.member(a, "parent").await;
    let mut children = vec![];
    for _ in 0..2 {
        children.push(w.member(a, "learner").await.0);
    }
    w.db.exec(&format!(
        "UPDATE memberships SET children = '{}' WHERE actor_id = '{who}'",
        json!(children)
    ))
    .await;
    let of = async |kind: &str, day: &str| {
        let start = format!("2027-01-{day}T16:00:00Z");
        w.meeting(a, kind, "guardians", &start, json!({})).await
    };
    let welcome = of("welcome", "07").await;
    let info = of("information", "08").await;
    let added = of("information", "09").await;
    let off = of("information", "10").await;
    let host = w.people(a).await.0;
    let class = w
        .meeting(
            a,
            "collective",
            "guardians",
            "2027-01-08T16:00:00Z",
            json!({ "organisers": [host] }),
        )
        .await;
    assert_eq!(w.book(&tok, welcome).await.0, 200);
    for c in &children {
        let r = w
            .call(&tok, Some(*c), "POST", &info.to_string(), None)
            .await;
        assert_eq!(r.0, 200, "{}", r.1);
    }
    // Staff put them on these themselves: nobody booked.
    for m in [added, off, class] {
        let b = json!({ "party_id": who, "role": "beneficiary" });
        let path = format!("/v1/occurrences/{m}/participants");
        w.ok(a, "POST", &path, Some(b)).await;
    }
    let why = json!({ "inputs": { "reason": "site_closed" } });
    let path = format!("/v1/commands/occurrences/{off}/cancel");
    w.ok(a, "POST", &path, Some(why)).await;
    w.clock(a, "2027-01-11T10:00:00Z").await;
    let manager = w.member(a, "manager").await.1;
    let person = async || {
        let b = json!({ "site_id": a.site, "first_name": "Ada", "last_name": "Low", "kind": "guardian",
            "actor_id": who });
        let (st, p) = send(&w.s, "POST", "/v1/records/individual", &manager, Some(b)).await;
        assert_eq!(st, 201, "{p}");
        id(&p["id"])
    };
    let mark = async |m: Uuid, party: Uuid, attended: bool| {
        let b = json!({ "party_id": party, "attended": attended });
        let path = format!("{m}/attendance");
        let r = w.call(&a.staff, None, "POST", &path, Some(b)).await;
        (r.0, r.1["done_on"].clone(), r.1["code"].clone())
    };
    let row = async |m: Uuid, party: Uuid, set: &str| {
        w.db.exec(&format!(
            "UPDATE participations SET {set} WHERE occurrence_id = '{m}' AND party_id = '{party}'"
        ))
        .await;
    };
    let day = |d: &str| (200, json!(d), J::Null);
    let first = person().await;
    assert_eq!(
        mark(info, children[0], true).await,
        day("2027-01-08"),
        "the day goes to the child, not to who booked"
    );
    assert_eq!(mark(welcome, who, true).await, day("2027-01-07"));
    // Someone first marked absent came after all: the reason goes.
    row(
        info,
        children[1],
        "attendance = 'absent_excused', absence_reason = 'illness'",
    )
    .await;
    assert_eq!(
        mark(info, children[1], true).await,
        day("2027-01-08"),
        "an absence noted first cannot be corrected"
    );
    // The other child came to the same meeting; then the welcome meeting is what is left.
    assert_eq!(
        mark(info, children[1], false).await,
        day("2027-01-08"),
        "a brother's attendance is lost"
    );
    assert_eq!(
        mark(info, children[0], false).await,
        day("2027-01-07"),
        "an earlier meeting's day is lost"
    );
    // One staff put them on counts too, and coming late is coming.
    for (how, lost) in [
        ("present", "a meeting staff put them on is lost"),
        ("late", "someone late did not come"),
    ] {
        row(added, who, &format!("attendance = '{how}'")).await;
        assert_eq!(mark(info, children[0], true).await, day("2027-01-08"));
        assert_eq!(
            mark(info, children[0], false).await,
            day("2027-01-09"),
            "{lost}"
        );
    }
    // Neither a cancelled meeting nor one people do not book dates anything, now or as what is left.
    for (m, why) in [
        (off, "a meeting that does not count gives its day"),
        (class, "a collective meeting gives its day"),
    ] {
        row(m, who, "attendance = 'present'").await;
        assert_eq!(mark(added, who, true).await, day("2027-01-09"));
        assert_eq!(mark(added, who, false).await, day("2027-01-07"), "{why}");
    }
    assert_eq!(
        mark(off, who, true).await,
        (409, J::Null, json!("occurrence.not_open")),
        "a cancelled meeting is attended"
    );
    assert_eq!(
        mark(class, who, true).await,
        (409, J::Null, json!("booking.not_bookable")),
        "a class opens the next step"
    );
    // A date from elsewhere stays, whatever a plain update marked here.
    w.db.exec(&format!(
        "UPDATE individuals SET info_meeting_on = '2026-12-01' WHERE id = '{first}'"
    ))
    .await;
    row(info, children[0], "attendance = 'present'").await;
    assert_eq!(
        mark(info, children[0], false).await,
        day("2026-12-01"),
        "a date this meeting did not give is erased"
    );
    // Two records of one person: nothing says which one to date.
    person().await;
    assert_eq!(
        mark(info, children[0], true).await,
        (409, J::Null, json!("booking.several_person_records")),
        "one of two records is dated"
    );
    w.done().await;
}

/// What is left once an attendance is taken back: every meeting the booker came to, another school's included, but no
/// one they were taken off and no one somebody else booked. Two taken back at once leave no day behind.
#[tokio::test]
async fn an_attendance_taken_back_leaves_what_the_booker_came_to() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let (site, both) = (Uuid::new_v4(), Uuid::new_v4());
    w.db.add_org(a.tenant, &[(site, Some(a.net))]).await;
    for role in ["coordinator", "test_admin"] {
        w.db.bootstrap_member(a.tenant, ActorId(both), a.net, role, &[a.site, site])
            .await;
    }
    let there = Agency {
        tenant: a.tenant,
        net: a.net,
        site,
        staff: w.token(a, both),
    };
    let year = json!({ "org_unit_id": there.site, "kind": "school_year", "name": "2026-2027",
        "starts_on": "2026-09-01", "ends_on": "2027-06-30", "time_zone": "Europe/Paris", "closed_days": [] });
    w.ok(&there, "POST", "/v1/periods", Some(year)).await;
    let (who, tok) = w.member(a, "parent").await;
    w.db.bootstrap_member(a.tenant, ActorId(who), there.site, "parent", &[])
        .await;
    let children = [
        w.member(a, "learner").await.0,
        w.member(a, "learner").await.0,
    ];
    w.db.exec(&format!(
        "UPDATE memberships SET children = '{}' WHERE actor_id = '{who}'",
        json!(children)
    ))
    .await;
    // Staff of the first school alone.
    let near = Uuid::new_v4();
    w.db.bootstrap_member(a.tenant, ActorId(near), a.site, "coordinator", &[a.site])
        .await;
    let near = w.token(a, near);
    let of = async |at: &Agency, day: &str| {
        let start = format!("2027-01-{day}T16:00:00Z");
        w.meeting(at, "information", "guardians", &start, json!({}))
            .await
    };
    let info = of(a, "08").await;
    let (elsewhere, off, extra) = (of(&there, "06").await, of(a, "09").await, of(a, "10").await);
    for c in children {
        let r = w.call(&tok, Some(c), "POST", &info.to_string(), None).await;
        assert_eq!(r.0, 200, "{}", r.1);
    }
    for (m, party) in [(elsewhere, who), (off, who), (extra, children[0])] {
        let b = json!({ "party_id": party, "role": "beneficiary" });
        let path = format!("/v1/occurrences/{m}/participants");
        w.ok(&there, "POST", &path, Some(b)).await;
    }
    w.clock(a, "2027-01-11T10:00:00Z").await;
    let manager = Uuid::new_v4();
    for role in ["coordinator", "manager"] {
        w.db.bootstrap_member(a.tenant, ActorId(manager), a.net, role, &[a.net])
            .await;
    }
    let manager = w.token(a, manager);
    let person = async |kind: &str, of: Uuid| {
        let b = json!({ "site_id": a.site, "first_name": "Ada", "last_name": "Low", "kind": kind, "actor_id": of });
        let (st, p) = send(&w.s, "POST", "/v1/records/individual", &manager, Some(b)).await;
        assert_eq!(st, 201, "{p}");
    };
    let mark = async |m: Uuid, party: Uuid, attended: bool| {
        let b = json!({ "party_id": party, "attended": attended });
        let path = format!("{m}/attendance");
        let r = w.call(&near, None, "POST", &path, Some(b)).await;
        (r.0, r.1["done_on"].clone())
    };
    let row = async |m: Uuid, party: Uuid, set: &str| {
        w.db.exec(&format!(
            "UPDATE participations SET {set} WHERE occurrence_id = '{m}' AND party_id = '{party}'"
        ))
        .await;
    };
    person("guardian", who).await;
    let day = |d: &str| (200, json!(d));
    row(off, who, "attendance = 'present', status = 'removed'").await;
    assert_eq!(mark(info, children[0], true).await, day("2027-01-08"));
    assert_eq!(
        mark(info, children[0], false).await,
        (200, J::Null),
        "a meeting they were taken off gives its day"
    );
    row(elsewhere, who, "attendance = 'present'").await;
    assert_eq!(mark(info, children[0], true).await, day("2027-01-08"));
    assert_eq!(
        mark(info, children[0], false).await,
        day("2027-01-06"),
        "a meeting at a school the staff do not see is lost"
    );
    row(elsewhere, who, "attendance = NULL").await;
    for _ in 0..4 {
        for c in children {
            assert_eq!(mark(info, c, true).await, day("2027-01-08"));
        }
        let two = tokio::join!(
            mark(info, children[0], false),
            mark(info, children[1], false)
        );
        let came = w.db.scalar(&format!(
            "SELECT count(*) FROM participations WHERE occurrence_id = '{info}' AND attendance IS NOT NULL"
        ))
        .await;
        let dated =
            w.db.scalar(&format!(
                "SELECT count(info_meeting_on) FROM individuals WHERE actor_id = '{who}'"
            ))
            .await;
        assert_eq!(
            came.min(1),
            dated,
            "two attendances taken back at once leave a day nobody gave: {two:?}"
        );
    }
    // A pupil with a record of their own: what their parent booked dates the parent.
    person("learner", children[0]).await;
    row(info, children[0], "attendance = 'present'").await;
    assert_eq!(mark(extra, children[0], true).await, day("2027-01-10"));
    assert_eq!(
        mark(extra, children[0], false).await,
        (200, J::Null),
        "a pupil is given the day of a meeting their parent booked"
    );
    w.done().await;
}

/// A parent sees the meeting and the place they booked for their child while they hold it, never another parent's; the
/// answer names nobody else who booked.
#[tokio::test]
async fn a_parent_sees_only_the_place_they_booked() {
    let Some(w) = world().await else { return };
    let named = w.named("Zoe").await;
    let more = json!({ "beneficiary_id": named });
    let info = (w.meeting(
        &w.a,
        "information",
        "guardians",
        "2027-01-08T16:00:00Z",
        more,
    ))
    .await;
    let (parent, tok) = w.member(&w.a, "parent").await;
    let (other, other_tok) = w.member(&w.a, "parent").await;
    let (child, _) = w.member(&w.a, "learner").await;
    w.db.exec(&format!(
        "UPDATE memberships SET children = '[\"{child}\"]' WHERE tenant_id = '{}' AND actor_id = '{parent}'",
        w.a.tenant.0
    ))
    .await;
    let meeting = format!("/v1/records/occurrence/{info}");
    let places = format!("/v1/records/participation?f.occurrence_id={info}");
    let reads = async |tok: &str| {
        let (st, _) = send(&w.s, "GET", &meeting, tok, None).await;
        let (_, list) = send(&w.s, "GET", &places, tok, None).await;
        let rows = list["items"].as_array().cloned().unwrap_or_default();
        (
            st,
            rows.iter().map(|r| id(&r["party_id"])).collect::<Vec<_>>(),
        )
    };
    assert_eq!(
        reads(&tok).await,
        (404, vec![]),
        "a meeting nobody booked is shown"
    );
    let r = w
        .call(&tok, Some(child), "POST", &info.to_string(), None)
        .await;
    assert_eq!(r.0, 200, "{}", r.1);
    assert_eq!(
        reads(&tok).await,
        (200, vec![child]),
        "what a parent booked is hidden"
    );
    assert_eq!(
        reads(&other_tok).await,
        (404, vec![]),
        "another parent's booking is shown"
    );
    assert_eq!(w.book(&other_tok, info).await.0, 200);
    assert_eq!(
        reads(&tok).await,
        (200, vec![child]),
        "who else booked is shown"
    );
    assert_eq!(reads(&other_tok).await, (200, vec![other]));
    let staff = w.ok(&w.a, "GET", &meeting, None).await.to_string();
    let seen = send(&w.s, "GET", &meeting, &tok, None).await.1.to_string();
    assert!(
        staff.contains("Zoe") && !seen.contains("Zoe"),
        "a parent reads the name of someone else on the meeting: {seen}"
    );
    // The same person at another agency reads nothing of it.
    let b = &w.b;
    w.db.bootstrap_member(b.tenant, ActorId(parent), b.site, "parent", &[])
        .await;
    assert_eq!(
        reads(&w.token(b, parent)).await,
        (404, vec![]),
        "another agency reads the booking"
    );
    let back = w
        .call(&tok, Some(child), "POST", &format!("{info}/cancel"), None)
        .await;
    assert_eq!(back.0, 200, "{}", back.1);
    assert_eq!(
        reads(&tok).await,
        (404, vec![]),
        "a place given back still shows the meeting"
    );
    w.done().await;
}

/// A collective meeting: one place for each tutor and each family, several meetings for each booker, and what is left
/// to book counted.
#[tokio::test]
async fn a_family_has_one_place_on_a_collective_meeting() {
    let Some(w) = world().await else { return };
    let plan = async |a: &Agency, audience: &str, start: &str, places: i64| {
        let more = json!({ "beneficiary_id": null, "max_participants": places,
            "organisers": [w.people(a).await.0] });
        w.meeting(a, "collective", audience, start, more).await
    };
    let taken = async |m: Uuid| {
        w.db.scalar(&format!(
            "SELECT count(DISTINCT place_of) FROM participations WHERE occurrence_id = '{m}' AND place_of IS NOT NULL"
        ))
        .await
    };
    let (mother, father) = (
        w.member(&w.a, "parent").await,
        w.member(&w.a, "parent").await,
    );
    let (child, _) = w.member(&w.a, "learner").await;
    let of = json!([child]);
    w.db.exec(&format!(
        "UPDATE memberships SET children = '{of}' WHERE tenant_id = '{}' AND actor_id IN ('{}', '{}')",
        w.a.tenant.0, mother.0, father.0
    ))
    .await;
    let (_, stranger) = w.member(&w.a, "parent").await;
    let first = plan(&w.a, "guardians", "2027-01-08T16:00:00Z", 1).await;
    let second = plan(&w.a, "guardians", "2027-01-09T16:00:00Z", 1).await;
    let left = async |tok: &str| {
        let (st, j) = w.call(tok, None, "GET", "open", None).await;
        assert_eq!(st, 200, "{j}");
        let items = j["items"].as_array().unwrap();
        let ids: Vec<Uuid> = items
            .iter()
            .filter(|s| s["to_book"] == json!(true))
            .map(|s| id(&s["id"]))
            .collect();
        assert_eq!(j["to_book"], json!(ids.len()), "{j}");
        ids
    };
    assert_eq!(left(&mother.1).await, [first, second]);
    // Both parents press at once on the only place: one place, and both are on the meeting.
    let (a, b) = tokio::join!(w.book(&mother.1, first), w.book(&father.1, first));
    assert_eq!(
        (a.0, b.0),
        (200, 200),
        "one family, two answers: {a:?} {b:?}"
    );
    assert_eq!(
        (taken(first).await, w.places(first).await),
        (1, 3),
        "a family takes two places"
    );
    let r = w.book(&stranger, first).await;
    assert_eq!(code(&r), (409, "booking.full"), "{}", r.1);
    // The other parent has nothing left to book there, and may still join it.
    let r = w.book(&mother.1, second).await;
    assert_eq!(r.0, 200, "a second collective meeting: {}", r.1);
    assert_eq!(
        left(&father.1).await,
        [] as [Uuid; 0],
        "a family is asked for two places"
    );
    assert_eq!(
        w.open(&father.1, None).await,
        [(first, 0, true), (second, 0, false)]
    );
    let r = w
        .call(&father.1, Some(child), "POST", &second.to_string(), None)
        .await;
    assert_eq!((r.0, taken(second).await), (200, 1), "{}", r.1);
    let (_, j) = w.call(&father.1, None, "GET", "open", None).await;
    for who in [mother.0, father.0, child] {
        assert!(
            !j.to_string().contains(&who.to_string()),
            "a slot names someone: {j}"
        );
    }

    // Whoever stopped acting for the child is of the family no more: their own place is not the family's.
    w.db.bootstrap_member(w.a.tenant, ActorId(mother.0), w.a.site, "tutor", &[])
        .await;
    w.db.exec(&format!(
        "UPDATE memberships SET ends_at = '2027-01-01T00:00:00Z' WHERE actor_id = '{}' AND role = 'parent'",
        mother.0
    ))
    .await;
    let more = json!({ "beneficiary_id": null, "audience": null, "max_participants": 3,
        "organisers": [w.people(&w.a).await.0] });
    let all = w
        .meeting(&w.a, "collective", "tutors", "2027-01-11T16:00:00Z", more)
        .await;
    let r = w.book(&mother.1, all).await;
    assert_eq!((r.0, taken(all).await), (200, 1), "{}", r.1);
    assert_eq!(
        left(&father.1).await,
        [all],
        "someone whose role ended takes the family's place"
    );

    // Tutors: one place each, whoever is their co-parent; two presses give one, and the last goes once.
    let (one, two) = (w.member(&w.a, "tutor").await, w.member(&w.a, "tutor").await);
    let m = plan(&w.a, "tutors", "2027-01-10T16:00:00Z", 2).await;
    let (a, b) = tokio::join!(w.book(&one.1, m), w.book(&one.1, m));
    assert_eq!(
        (a.0, b.0, taken(m).await),
        (200, 200, 1),
        "two presses: {a:?} {b:?}"
    );
    let (_, three) = w.member(&w.a, "tutor").await;
    let (a, b) = tokio::join!(w.book(&two.1, m), w.book(&three, m));
    assert_eq!(
        (a.0 + b.0, taken(m).await),
        (200 + 409, 2),
        "the last place is taken twice: {a:?} {b:?}"
    );
    let (_, elsewhere) = w.member(&w.b, "tutor").await;
    assert_eq!(w.book(&elsewhere, m).await.0, 404, "another agency books");
    // Coming to it opens no onboarding step.
    let body = json!({ "party_id": one.0, "attended": true });
    let r = w
        .call(
            &w.a.staff,
            None,
            "POST",
            &format!("{m}/attendance"),
            Some(body),
        )
        .await;
    assert_eq!(code(&r), (409, "booking.not_bookable"), "{}", r.1);
    w.done().await;
}

/// When booking closes, and whether people give a place on a collective meeting back, are each agency's settings.
#[tokio::test]
async fn an_agency_says_when_booking_closes_and_whether_a_place_is_given_back() {
    let Some(w) = world().await else { return };
    w.set(&w.a, "booking.closes_hours", json!(48)).await;
    w.set(&w.b, "booking.several_cancel", json!(true)).await;
    for (a, closes, back) in [
        (&w.a, "2027-01-06T16:00:00Z", false),
        (&w.b, "2027-01-08T16:00:00Z", true),
    ] {
        let more = json!({ "organisers": [w.people(a).await.0] });
        let m = w
            .meeting(a, "collective", "tutors", "2027-01-08T16:00:00Z", more)
            .await;
        let (_, tok) = w.member(a, "tutor").await;
        let (_, late) = w.member(a, "tutor").await;
        assert_eq!(w.book(&tok, m).await.0, 200);
        let (_, j) = w.call(&tok, None, "GET", "open", None).await;
        assert_eq!(j["items"][0]["closes_at"], json!(closes), "{j}");
        w.clock(a, "2027-01-07T16:00:00Z").await;
        let r = w.book(&late, m).await;
        assert_eq!(
            code(&r) == (409, "booking.closed"),
            !back,
            "booking after it closed: {}",
            r.1
        );
        assert_eq!(
            w.open(&late, None).await.len(),
            usize::from(back),
            "a closed meeting is offered"
        );
        // Booked before it closed: still on their list, and pressing again changes nothing.
        assert_eq!(w.open(&tok, None).await.len(), 1);
        assert_eq!(w.book(&tok, m).await.0, 200);
        let r = w
            .call(&tok, None, "POST", &format!("{m}/cancel"), None)
            .await;
        let want = if back {
            (200, "")
        } else {
            (409, "booking.not_undone")
        };
        assert_eq!(
            code(&r),
            want,
            "a place given back against the setting: {}",
            r.1
        );
    }
    w.done().await;
}

/// Whether a place is given back is each school's: the value of the meeting's own site counts, both ways.
#[tokio::test]
async fn a_school_says_whether_a_place_is_given_back() {
    let Some(w) = world().await else { return };
    let (a, other, staff) = (&w.a, Uuid::new_v4(), Uuid::new_v4());
    w.db.add_org(a.tenant, &[(other, None)]).await;
    for role in ["coordinator", "test_admin"] {
        w.db.bootstrap_member(a.tenant, ActorId(staff), other, role, &[other])
            .await;
    }
    let there = Agency {
        tenant: a.tenant,
        net: a.net,
        site: other,
        staff: w.token(a, staff),
    };
    let period = json!({ "org_unit_id": other, "kind": "school_year", "name": "2026-2027",
        "starts_on": "2026-09-01", "ends_on": "2027-06-30", "time_zone": "Europe/Paris", "closed_days": [] });
    w.ok(&there, "POST", "/v1/periods", Some(period)).await;
    w.set(a, "booking.several_cancel", json!(false)).await;
    w.db.exec(&format!(
        "INSERT INTO org_unit_config_values (tenant_id, id, org_unit_id, key, value)
         VALUES ('{}', '{}', '{other}', 'booking.several_cancel', 'true')",
        a.tenant.0,
        Uuid::now_v7()
    ))
    .await;
    for (at, want) in [(&there, (200, "")), (a, (409, "booking.not_undone"))] {
        let more = json!({ "organisers": [w.people(at).await.0] });
        let m = w
            .meeting(at, "collective", "tutors", "2027-01-08T16:00:00Z", more)
            .await;
        let (_, tok) = w.member(at, "tutor").await;
        assert_eq!(w.book(&tok, m).await.0, 200);
        let r = w
            .call(&tok, None, "POST", &format!("{m}/cancel"), None)
            .await;
        assert_eq!(code(&r), want, "a school's own rule is not asked: {}", r.1);
    }
    w.done().await;
}

/// Whose place it is: a tutor's own on a meeting for tutors, whoever they have a child with; the family's on one for
/// guardians or for everyone, whoever of them pressed, for whom, and before places had holders.
#[tokio::test]
async fn a_place_is_a_tutors_own_or_a_familys() {
    let Some(w) = world().await else { return };
    let host = w.people(&w.a).await.0;
    let plan = async |audience: J, day: u32, places: i64| {
        let more = json!({ "beneficiary_id": null, "audience": audience, "max_participants": places, "organisers": [host] });
        let at = format!("2027-01-{day:02}T16:00:00Z");
        w.meeting(&w.a, "collective", "tutors", &at, more).await
    };
    let children = async |who: Uuid, of: &[Uuid]| {
        w.db.exec(&format!(
            "UPDATE memberships SET children = '{}' WHERE actor_id = '{who}' AND role = 'parent'",
            json!(of)
        ))
        .await;
    };
    let press = async |tok: &str, child: Option<Uuid>, m: Uuid| {
        let r = w.call(tok, child, "POST", &m.to_string(), None).await;
        (r.0, r.1["code"].as_str().unwrap_or_default().to_string())
    };
    let ok = (200, String::new());
    let full = (409, "booking.full".to_string());

    // Two tutors with a child of theirs: two places among tutors, one among everyone.
    let (one, two) = (
        w.member(&w.a, "parent").await,
        w.member(&w.a, "parent").await,
    );
    let (theirs, _) = w.member(&w.a, "learner").await;
    for who in [one.0, two.0] {
        w.db.bootstrap_member(w.a.tenant, ActorId(who), w.a.site, "tutor", &[])
            .await;
        children(who, &[theirs]).await;
    }
    let m = plan(json!("tutors"), 8, 1).await;
    assert_eq!(press(&one.1, None, m).await, ok);
    assert_eq!(
        press(&two.1, None, m).await,
        full,
        "two tutors share a place"
    );
    let m = plan(J::Null, 9, 1).await;
    assert_eq!(press(&one.1, None, m).await, ok);
    assert_eq!(
        press(&two.1, None, m).await,
        ok,
        "a family takes two places on a meeting for everyone"
    );

    // Someone who acts for the children of two families books a place for each.
    let (helper, helping) = w.member(&w.a, "tutor").await;
    let kids = [
        w.member(&w.a, "learner").await.0,
        w.member(&w.a, "learner").await.0,
    ];
    for kid in kids {
        w.db.exec(&format!(
            "INSERT INTO delegations (tenant_id, id, actor_id, subject_id, org_unit_id)
             VALUES ('{}', gen_random_uuid(), '{helper}', '{kid}', '{}')",
            w.a.tenant.0, w.a.site
        ))
        .await;
    }
    let m = plan(json!("guardians"), 10, 1).await;
    assert_eq!(press(&helping, Some(kids[0]), m).await, ok);
    assert_eq!(
        press(&helping, Some(kids[1]), m).await,
        full,
        "two families share the place of whoever acts for them"
    );
    let (guardian, tok) = w.member(&w.a, "parent").await;
    children(guardian, &[kids[0]]).await;
    // Booked before places had holders: their child is on the meeting, whoever booked.
    w.db.exec(&format!(
        "UPDATE participations SET place_of = NULL WHERE occurrence_id = '{m}'"
    ))
    .await;
    assert_eq!(
        press(&tok, None, m).await,
        ok,
        "a guardian does not share their child's place"
    );

    // A parent books for one child; the other child's other parent is of the same family.
    let (both, tok) = w.member(&w.a, "parent").await;
    let (elder, _) = w.member(&w.a, "learner").await;
    let (younger, _) = w.member(&w.a, "learner").await;
    children(both, &[elder, younger]).await;
    let (other, other_tok) = w.member(&w.a, "parent").await;
    children(other, &[younger]).await;
    let m = plan(json!("guardians"), 11, 2).await;
    assert_eq!(press(&tok, Some(elder), m).await, ok);
    assert_eq!(press(&tok, None, m).await, ok);
    w.db.exec(&format!(
        "UPDATE participations SET place_of = NULL WHERE occurrence_id = '{m}'"
    ))
    .await;
    let (_, stranger) = w.member(&w.a, "parent").await;
    let left = async |tok: &str| {
        let all = w.open(tok, None).await;
        all.iter().find(|s| s.0 == m).map(|s| s.1)
    };
    assert_eq!(
        left(&stranger).await,
        Some(1),
        "one booking of a parent and a child takes two places"
    );
    w.db.exec(&format!(
        "DELETE FROM participations WHERE occurrence_id = '{m}' AND party_id = '{both}'"
    ))
    .await;
    assert_eq!(press(&other_tok, None, m).await, ok);
    assert_eq!(
        left(&stranger).await,
        Some(1),
        "a place booked for one child is not the family's"
    );

    // Someone who shared a place gives it back, stops being of that family and books again: a place of their own.
    w.set(&w.a, "booking.several_cancel", json!(true)).await;
    let (first, first_tok) = w.member(&w.a, "parent").await;
    let (second, second_tok) = w.member(&w.a, "parent").await;
    let (kid, _) = w.member(&w.a, "learner").await;
    for who in [first, second] {
        children(who, &[kid]).await;
    }
    let m = plan(json!("guardians"), 12, 2).await;
    assert_eq!(press(&first_tok, None, m).await, ok);
    assert_eq!(press(&second_tok, None, m).await, ok);
    let r = w
        .call(&second_tok, None, "POST", &format!("{m}/cancel"), None)
        .await;
    assert_eq!(r.0, 200, "{}", r.1);
    children(second, &[]).await;
    assert_eq!(press(&second_tok, None, m).await, ok);
    let holders = format!(
        "SELECT count(DISTINCT place_of) FROM participations WHERE occurrence_id = '{m}' AND party_id IN ('{first}', '{second}')"
    );
    assert_eq!(
        w.db.scalar(&holders).await,
        2,
        "booked again, a place stays the former family's"
    );
    w.done().await;
}

/// The meetings someone is on take no room on their list of those to book; an organiser does not take themselves off by
/// giving a place back, and its provider is offered none.
#[tokio::test]
async fn what_someone_holds_hides_no_meeting_and_no_duty_is_given_back() {
    let Some(w) = world().await else { return };
    w.set(&w.a, "booking.slots_max", json!(1)).await;
    w.set(&w.a, "booking.several_cancel", json!(true)).await;
    let (who, tok) = w.member(&w.a, "tutor").await;
    let host = w.people(&w.a).await.0;
    let mut all = vec![];
    for (day, organisers) in [
        (8, json!([host])),
        (9, json!([host])),
        (10, json!([host, who])),
    ] {
        let more =
            json!({ "beneficiary_id": null, "max_participants": 5, "organisers": organisers });
        let at = format!("2027-01-{day:02}T16:00:00Z");
        all.push(w.meeting(&w.a, "collective", "tutors", &at, more).await);
    }
    let mine = (all[2], 5, true);
    assert_eq!(
        w.open(&tok, None).await,
        [(all[0], 5, false), mine],
        "a meeting they are on is past the end of the list"
    );
    // The list ends, not what can be read, booked and given back.
    let (_, other) = w.member(&w.a, "tutor").await;
    assert_eq!(w.open(&other, None).await, [(all[0], 5, false)]);
    let path = all[1].to_string();
    assert_eq!(
        w.call(&other, None, "GET", &path, None).await.0,
        200,
        "a meeting past the end of the list is not found"
    );
    assert_eq!(w.book(&other, all[1]).await.0, 200);
    assert_eq!(
        w.open(&other, None).await,
        [(all[0], 5, false), (all[1], 4, true)]
    );
    let r = w
        .call(&other, None, "POST", &format!("{path}/cancel"), None)
        .await;
    assert_eq!((r.0, w.places(all[1]).await), (200, 1), "{}", r.1);
    assert_eq!(
        w.open(&other, None).await,
        [(all[0], 5, false)],
        "a place given back makes the list longer"
    );
    assert_eq!(w.book(&tok, all[0]).await.0, 200);
    let j = w.call(&tok, None, "GET", "open", None).await.1;
    assert_eq!(
        j["to_book"],
        json!(1),
        "a meeting booked hides the next: {j}"
    );
    assert_eq!(w.book(&tok, all[1]).await.0, 200);
    let r = w
        .call(&tok, None, "POST", &format!("{}/cancel", all[2]), None)
        .await;
    assert_eq!(
        (code(&r), w.places(all[2]).await),
        ((409, "booking.not_undone"), 2),
        "an organiser took themselves off"
    );
    // Nor does whoever runs it take a place on it, though they may on another.
    let more = json!({ "beneficiary_id": null, "organisers": [who] });
    let run = w
        .meeting(&w.a, "collective", "tutors", "2027-01-07T16:00:00Z", more)
        .await;
    let j = w
        .ok(&w.a, "GET", &format!("/v1/occurrences/{run}"), None)
        .await;
    let provider = id(&j["provider_id"]);
    w.db.bootstrap_member(w.a.tenant, ActorId(provider), w.a.site, "tutor", &[])
        .await;
    let provider = w.token(&w.a, provider);
    assert_eq!(
        w.book(&provider, run).await.0,
        404,
        "a provider booked a place on their own meeting"
    );
    assert_eq!(w.book(&provider, all[0]).await.0, 200);
    w.done().await;
}

/// A meeting meant for some situations is found, read, booked and proposed by those people only, by their record as it
/// is now; whoever has a place on it keeps it.
#[tokio::test]
async fn a_meeting_is_for_the_people_it_is_meant_for() {
    let Some(w) = world().await else { return };
    let item = async |code: &str| {
        let b = json!({ "kind": "situation", "code": code, "label": code });
        id(&w.made(&w.a, "ref_item", b).await["id"])
    };
    let (student, retired) = (item("student").await, item("retired").await);
    let person = async |situation: Option<Uuid>| {
        let (who, tok) = w.member(&w.a, "tutor").await;
        let b = json!({ "site_id": w.a.site, "first_name": "Tia", "last_name": "New", "kind": "tutor",
            "actor_id": who, "situation_id": situation });
        let p = w.made(&w.a, "individual", b).await;
        (who, tok, p)
    };
    let (inside, out, none) = (
        person(Some(student)).await,
        person(Some(retired)).await,
        person(None).await,
    );
    let more = json!({ "beneficiary_id": null, "organisers": [w.people(&w.a).await.0],
        "target_situation_ids": [student] });
    let m = w
        .meeting(&w.a, "collective", "tutors", "2027-01-08T16:00:00Z", more)
        .await;
    let one = m.to_string();
    let ask =
        async |tok: &str, method: &str, path: &str| w.call(tok, None, method, path, None).await;
    let invited = async || {
        let (st, j) = ask(&w.a.staff, "GET", &format!("{m}/invited")).await;
        assert_eq!((st, &j["more"]), (200, &json!(false)), "{j}");
        let all: Vec<Uuid> = j["items"].as_array().unwrap().iter().map(id).collect();
        all
    };
    for (who, tok, _) in [&out, &none] {
        assert_eq!(w.open(tok, None).await, [], "listed outside its target");
        assert_eq!(
            ask(tok, "GET", &one).await.0,
            404,
            "read outside its target"
        );
        assert_eq!(w.book(tok, m).await.0, 404, "booked outside its target");
        assert!(!invited().await.contains(who), "invited outside its target");
    }
    assert_eq!(invited().await, [inside.0]);
    assert_eq!(w.open(&inside.1, None).await.len(), 1);
    let (st, j) = ask(&inside.1, "GET", &one).await;
    assert_eq!((st, &j["to_book"]), (200, &json!(true)), "{j}");
    // Who is to be invited is staff's to read; a tutor it is only offered to does not even see it.
    assert_eq!(
        ask(&inside.1, "GET", &format!("{m}/invited")).await.0,
        404,
        "a tutor reads who is invited"
    );
    let (elsewhere, coordinator) = (Uuid::new_v4(), Uuid::new_v4());
    w.db.add_org(w.a.tenant, &[(elsewhere, None)]).await;
    w.db.bootstrap_member(
        w.a.tenant,
        ActorId(coordinator),
        elsewhere,
        "coordinator",
        &[elsewhere],
    )
    .await;
    for tok in [&w.token(&w.a, coordinator), &w.b.staff] {
        let r = ask(tok, "GET", &format!("{m}/invited")).await;
        assert_eq!(r.0, 404, "staff of elsewhere read who is invited: {}", r.1);
    }
    // They become what the meeting is for, or stop being it: it follows, but a place is kept.
    let become_ = async |p: &J, to: Uuid| {
        let path = format!("/v1/records/individual/{}", id(&p["id"]));
        let now = w.ok(&w.a, "GET", &path, None).await;
        let b = json!({ "situation_id": to, "version": now["version"] });
        w.ok(&w.a, "PATCH", &path, Some(b)).await;
    };
    assert_eq!(w.book(&inside.1, m).await.0, 200);
    become_(&inside.2, retired).await;
    become_(&out.2, student).await;
    assert_eq!(
        w.open(&inside.1, None).await.len(),
        1,
        "a place lost with the situation"
    );
    let (st, j) = ask(&inside.1, "GET", &one).await;
    assert_eq!(
        (st, &j["booked"]),
        (200, &json!(true)),
        "a place lost with the situation: {j}"
    );
    assert_eq!(
        invited().await,
        [out.0],
        "whoever has a place is invited again"
    );
    assert_eq!(
        w.book(&out.1, m).await.0,
        200,
        "the situation is read as it was"
    );
    let periods = w.ok(&w.a, "GET", "/v1/periods", None).await;
    let all = periods["items"].as_array().unwrap();
    let period = all.iter().find(|p| p["kind"] == "school_year").unwrap()["id"].clone();
    // A series gives its target to every meeting; an agency caps how many people one answer names.
    let b = json!({ "site_id": w.a.site, "provider_id": w.people(&w.a).await.0, "title": "Each week",
        "duration_minutes": 60, "starts_at": "2027-01-11T17:00:00Z", "time_zone": "Europe/Paris", "period_id": period, "roster": [], "until_on": "2027-01-18",
        "repeat": "weekly", "kind": "meeting", "meeting_type": "collective", "audience": "tutors",
        "organisers": [w.people(&w.a).await.0], "target_situation_ids": [student],
        "delivery_mode": "in_person" });
    let (st, j) = send(&w.s, "POST", "/v1/series", &w.a.staff, Some(b)).await;
    assert_eq!(st, 201, "{j}");
    assert_eq!(
        w.open(&none.1, None).await,
        [],
        "a meeting of the series for anyone"
    );
    assert_eq!(w.open(&out.1, None).await.len(), 3);
    w.done().await;
}

/// Someone with several records is judged by the live ones of the role a meeting admits them by, in booking it as in
/// being invited; staff are named only the people they see, near the meeting. An edit moves the target.
#[tokio::test]
async fn several_records_speak_each_for_their_role() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let item = async |code: &str| {
        let b = json!({ "kind": "situation", "code": code, "label": code });
        id(&w.made(a, "ref_item", b).await["id"])
    };
    let (student, retired) = (item("student").await, item("retired").await);
    let record = async |who: Uuid, kind: &str, situation: Uuid| {
        let b = json!({ "site_id": a.site, "first_name": "Tia", "last_name": "New", "kind": kind,
            "actor_id": who, "situation_id": situation });
        id(&w.made(a, "individual", b).await["id"])
    };
    let sql = async |sql: String| w.db.exec(&sql).await;
    // A tutor who is a parent too: a student as a parent only.
    let (both, both_tok) = w.member(a, "tutor").await;
    w.db.bootstrap_member(a.tenant, ActorId(both), a.site, "parent", &[])
        .await;
    record(both, "guardian", student).await;
    record(both, "tutor", retired).await;
    // A tutor who was a student under a record archived since.
    let (back, back_tok) = w.member(a, "tutor").await;
    let old = record(back, "tutor", student).await;
    sql(format!(
        "UPDATE individuals SET status = 'archived' WHERE id = '{old}'"
    ))
    .await;
    let live = record(back, "tutor", retired).await;
    // A tutor of another school, and one of this school whose record is at the other.
    let elsewhere = Uuid::new_v4();
    w.db.add_org(a.tenant, &[(elsewhere, None)]).await;
    let (far, _) = w.member(a, "tutor").await;
    record(far, "tutor", student).await;
    sql(format!(
        "UPDATE memberships SET org_unit_id = '{elsewhere}' WHERE actor_id = '{far}'"
    ))
    .await;
    let (unseen, unseen_tok) = w.member(a, "tutor").await;
    let theirs = record(unseen, "tutor", student).await;
    sql(format!(
        "UPDATE individuals SET site_id = '{elsewhere}' WHERE id = '{theirs}'"
    ))
    .await;
    // Ids are ids however they are written.
    let target = student.to_string().to_uppercase();
    let mut all = vec![];
    for audience in ["tutors", "guardians"] {
        let more = json!({ "beneficiary_id": null, "organisers": [w.people(a).await.0],
            "target_situation_ids": [target] });
        all.push(
            w.meeting(a, "collective", audience, "2027-01-08T16:00:00Z", more)
                .await,
        );
    }
    let (tutors, guardians) = (all[0], all[1]);
    let offered = async |tok: &str| {
        let all = w.open(tok, None).await;
        all.iter().map(|x| x.0).collect::<Vec<_>>()
    };
    let invited = async |m: Uuid| {
        let path = format!("{m}/invited");
        let (st, j) = w.call(&a.staff, None, "GET", &path, None).await;
        assert_eq!(st, 200, "{j}");
        let all = j["items"].as_array().unwrap().iter().map(id);
        all.collect::<Vec<_>>()
    };
    assert_eq!(
        offered(&both_tok).await,
        [guardians],
        "booked by the record of another role"
    );
    assert_eq!(w.book(&both_tok, tutors).await.0, 404);
    assert!(
        offered(&back_tok).await.is_empty(),
        "booked by a closed record"
    );
    assert_eq!(offered(&unseen_tok).await, [tutors]);
    let got = invited(tutors).await;
    assert!(!got.contains(&far), "someone of another school is invited");
    assert!(
        !got.contains(&unseen),
        "staff are named someone they do not see"
    );
    assert!(got.is_empty(), "invited otherwise than they book: {got:?}");
    assert_eq!(invited(guardians).await, [both]);
    // The meeting is edited to be for others.
    let edit = json!({ "scope": "this", "max_participants": 9, "target_situation_ids": [retired] });
    w.ok(
        a,
        "POST",
        &format!("/v1/occurrences/{tutors}/edit"),
        Some(edit),
    )
    .await;
    let mut got = invited(tutors).await;
    got.sort();
    let mut now = [both, back];
    now.sort();
    assert_eq!(got, now, "an edit left the target as it was");
    assert_eq!(offered(&back_tok).await, [tutors]);
    // Whoever runs it is not invited to it.
    let run = async |by: &str| {
        sql(format!(
            "UPDATE occurrences SET provider_id = {by} WHERE id = '{tutors}'"
        ))
        .await
    };
    run(&format!("'{back}'")).await;
    assert_eq!(invited(tutors).await, [both], "its provider is invited");
    run("(SELECT provider_id FROM occurrences WHERE audience = 'guardians')").await;
    // Every record of theirs closed: they are in no profile, and sign in no more.
    sql(format!(
        "UPDATE individuals SET status = 'suspended' WHERE id = '{live}'"
    ))
    .await;
    assert_eq!(invited(tutors).await, [both], "a closed record is invited");
    // One that has begun is for nobody any more.
    w.clock(a, "2027-01-08T16:30:00Z").await;
    let r = w
        .call(&a.staff, None, "GET", &format!("{tutors}/invited"), None)
        .await;
    assert_eq!(
        code(&r),
        (409, "booking.not_bookable"),
        "invited to a meeting that has begun"
    );
    w.done().await;
}

/// A meeting may name where people are in tutoring, read from their pairs and record each time: a tutor by their own, a
/// family by any of its children, a guardian who acts for a child by that child alone. A place is kept.
#[tokio::test]
async fn a_meeting_is_for_people_at_a_stage() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let offered = async |tok: &str, child: Option<Uuid>| {
        let all = w.open(tok, child).await;
        all.iter().map(|x| x.0).collect::<Vec<_>>()
    };
    let invited = async |m: Uuid| {
        let path = format!("{m}/invited");
        let (st, j) = w.call(&a.staff, None, "GET", &path, None).await;
        assert_eq!(st, 200, "{j}");
        let all = j["items"].as_array().unwrap().iter().map(id);
        all.collect::<std::collections::BTreeSet<_>>()
    };
    let lead = w.people(a).await.0;
    let plan = async |audience: &str, stage: &str, day: u32| {
        let more =
            json!({ "beneficiary_id": null, "organisers": [lead], "target_stages": [stage] });
        let at = format!("2027-01-{day:02}T16:00:00Z");
        w.meeting(a, "collective", audience, &at, more).await
    };
    let pair = async |tutor: Uuid, child: Uuid, status: &str| {
        w.db.exec(&format!(
            "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, delivery_mode, provider_id,
               beneficiary_id, starts_on, status)
             VALUES ('{}', '{}', '{}', 'Pair', '{}', 'in_person', '{tutor}', '{child}', '2026-09-01', '{status}')",
            a.tenant.0,
            Uuid::now_v7(),
            a.site,
            Uuid::now_v7()
        ))
        .await;
    };
    let tutor = async |certified: bool| {
        let (who, tok) = w.member(a, "tutor").await;
        let b = json!({ "site_id": a.site, "first_name": "Tia", "last_name": "New", "kind": "tutor", "actor_id": who });
        let p = id(&w.made(a, "individual", b).await["id"]);
        if certified {
            w.db.exec(&format!(
                "UPDATE individuals SET certificate_on = '2026-12-01' WHERE id = '{p}'"
            ))
            .await;
        }
        (who, tok)
    };
    // Tutors: with a pair, certified and without one, not certified yet; and one whose pairs all ended.
    let (busy, free, new, over) = (
        tutor(true).await,
        tutor(true).await,
        tutor(false).await,
        tutor(true).await,
    );
    // Families: one child has a tutor and the other has not; one child whose pair is paused.
    let family = async |children: &[Uuid]| {
        let (who, tok) = w.guardian(a, children).await;
        let b = json!({ "site_id": a.site, "first_name": "Pat", "last_name": "New", "kind": "guardian", "actor_id": who });
        w.made(a, "individual", b).await;
        (who, tok)
    };
    let (with, without, paused) = (
        w.named("Lia").await,
        w.named("Leo").await,
        w.named("Lou").await,
    );
    let (both, resting) = (family(&[with, without]).await, family(&[paused]).await);
    pair(busy.0, with, "active").await;
    pair(busy.0, paused, "paused").await;
    pair(over.0, without, "ended").await;
    let mut meetings = vec![];
    for (day, (audience, stage)) in (8..).zip([
        ("tutors", "in_progress"),
        ("tutors", "waiting_pupil"),
        ("tutors", "waiting_certification"),
        ("guardians", "in_progress"),
        ("guardians", "waiting_tutor"),
    ]) {
        meetings.push(plan(audience, stage, day).await);
    }
    let [paired, pupil, certificate, helped, waiting] = meetings[..] else {
        unreachable!()
    };
    for ((who, tok), at, what) in [
        (&busy, vec![paired], "a tutor with a pair"),
        (&free, vec![pupil], "a tutor who waits for a pupil"),
        (
            &new,
            vec![certificate],
            "a tutor who waits for their certificate",
        ),
        (&over, vec![pupil], "a tutor whose pairs ended"),
        (
            &both,
            vec![helped, waiting],
            "a family is at the stage of any child",
        ),
        (&resting, vec![helped], "a family whose pair is paused"),
    ] {
        assert_eq!(offered(tok, None).await, at, "STAGE LISTED: {what}");
        for m in &meetings {
            let (listed, named) = (at.contains(m), invited(*m).await.contains(who));
            assert_eq!(named, listed, "STAGE INVITED: {what}");
            let read = w.call(tok, None, "GET", &m.to_string(), None).await.0;
            assert_eq!(read == 200, listed, "STAGE READ: {what}");
        }
    }
    assert_eq!(w.book(&free.1, paired).await.0, 404, "STAGE BOOKED");
    // A stage its audience is never at would leave a meeting for nobody.
    for (audience, stage) in [("tutors", "waiting_tutor"), ("guardians", "waiting_pupil")] {
        let b = json!({ "site_id": a.site, "provider_id": lead, "beneficiary_id": null, "title": "Meet us",
            "starts_at": "2027-01-14T16:00:00Z", "ends_at": "2027-01-14T17:00:00Z", "delivery_mode": "in_person",
            "kind": "meeting", "meeting_type": "collective", "audience": audience, "target_stages": [stage],
            "organisers": [lead] });
        let (st, j) = send(&w.s, "POST", "/v1/occurrences", &a.staff, Some(b)).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (422, Some("occurrence.stage_of_another_audience")),
            "A STAGE OF ANOTHER AUDIENCE: {j}"
        );
    }
    for (child, at) in [(with, helped), (without, waiting)] {
        assert_eq!(
            offered(&both.1, Some(child)).await,
            [at],
            "A CHILD IS JUDGED BY A BROTHER"
        );
    }
    // The first pupil arrives: it follows, and a place is kept.
    assert_eq!(w.book(&free.1, pupil).await.0, 200);
    pair(free.0, without, "active").await;
    assert_eq!(
        offered(&free.1, None).await,
        [paired, pupil],
        "STAGE IS AS IT WAS, OR A PLACE IS LOST"
    );
    assert_eq!(offered(&both.1, None).await, [helped]);
    // An edit moves the stage.
    let path = format!("/v1/occurrences/{certificate}/edit");
    let b = json!({ "scope": "this", "target_stages": ["waiting_pupil"] });
    let (st, j) = send(&w.s, "POST", &path, &a.staff, Some(b)).await;
    assert_eq!(st, 200, "STAGE EDIT: {j}");
    assert!(offered(&new.1, None).await.is_empty(), "STAGE EDIT");
    // A series gives its own to each meeting.
    let periods = w.ok(a, "GET", "/v1/periods", None).await;
    let all = periods["items"].as_array().unwrap();
    let period = all.iter().find(|p| p["kind"] == "school_year").unwrap()["id"].clone();
    let b = json!({ "site_id": a.site, "provider_id": lead, "title": "Each week",
        "duration_minutes": 60, "starts_at": "2027-01-18T17:00:00Z", "time_zone": "Europe/Paris", "period_id": period, "roster": [], "until_on": "2027-01-25",
        "repeat": "weekly", "kind": "meeting", "meeting_type": "collective", "audience": "tutors",
        "organisers": [lead], "target_stages": ["waiting_certification"], "delivery_mode": "in_person" });
    let mut none = b.clone();
    let (st, j) = send(&w.s, "POST", "/v1/series", &a.staff, Some(b)).await;
    assert_eq!(st, 201, "STAGE OF A SERIES: {j}");
    assert_eq!(
        (
            offered(&new.1, None).await.len(),
            offered(&busy.1, None).await
        ),
        (2, vec![paired]),
        "STAGE OF A SERIES"
    );
    none["starts_at"] = json!("2027-01-19T17:00:00Z");
    none["until_on"] = json!("2027-01-26");
    none["target_stages"] = json!(["waiting_tutor"]);
    let (st, j) = send(&w.s, "POST", "/v1/series", &a.staff, Some(none)).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (422, Some("occurrence.stage_of_another_audience")),
        "A SERIES AT A STAGE OF ANOTHER AUDIENCE: {j}"
    );
    w.done().await;
}

/// Who a stage is read of: a child as a pupil only, in a unit they are still in; a person in the roles the meeting is for;
/// a guardian by their children, with a record of their own or not. A meeting that names a situation does not blur it.
#[tokio::test]
async fn a_stage_is_read_of_the_right_person() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let lead = w.people(a).await.0;
    let plan = async |audience: &str, more: J, day: u32| {
        let mut b = json!({ "beneficiary_id": null, "organisers": [lead] });
        let all = more.as_object().unwrap().clone();
        b.as_object_mut().unwrap().extend(all);
        let at = format!("2027-01-{day:02}T16:00:00Z");
        w.meeting(a, "collective", audience, &at, b).await
    };
    let offered = async |tok: &str, child: Option<Uuid>| {
        let all = w.open(tok, child).await;
        all.iter().map(|x| x.0).collect::<Vec<_>>()
    };
    let sheet = async |kind: &str, who: Uuid, situation: Option<Uuid>| {
        let b = json!({ "site_id": a.site, "first_name": "Tia", "last_name": "New", "kind": kind, "actor_id": who,
            "situation_id": situation });
        w.made(a, "individual", b).await;
    };
    let helped = plan("guardians", json!({ "target_stages": ["in_progress"] }), 8).await;
    let waiting = plan(
        "guardians",
        json!({ "target_stages": ["waiting_tutor"] }),
        9,
    )
    .await;
    // A pupil who tutors another has no tutor. Their guardian has no record.
    let (child, other) = (w.named("Lia").await, w.named("Zed").await);
    w.db.bootstrap_member(a.tenant, ActorId(child), a.site, "tutor", &[])
        .await;
    sheet("tutor", child, None).await;
    w.db.exec(&format!(
        "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, delivery_mode, provider_id,
           beneficiary_id, starts_on, status)
         VALUES ('{}', '{}', '{}', 'Pair', '{}', 'in_person', '{child}', '{other}', '2026-09-01', 'active')",
        a.tenant.0,
        Uuid::now_v7(),
        a.site,
        Uuid::now_v7()
    ))
    .await;
    let (_, family) = w.guardian(a, &[child]).await;
    let got = offered(&family, None).await;
    assert!(
        got.contains(&waiting),
        "A GUARDIAN WITHOUT A RECORD: {got:?}"
    );
    assert_eq!(got, [waiting], "A PUPIL IS JUDGED AS A TUTOR");
    assert_eq!(offered(&family, Some(child)).await, [waiting]);
    // Who tutors and has a child: by the role the meeting is for.
    let (both, tok) = w.guardian(a, &[other]).await;
    w.db.bootstrap_member(a.tenant, ActorId(both), a.site, "tutor", &[])
        .await;
    let situation = json!({ "kind": "situation", "code": "s", "label": "s" });
    let situation = id(&w.made(a, "ref_item", situation).await["id"]);
    sheet("tutor", both, Some(situation)).await;
    assert_eq!(offered(&tok, None).await, [helped]);
    let pupils = plan("tutors", json!({ "target_stages": ["in_progress"] }), 13).await;
    let fresh = json!({ "target_stages": ["waiting_certification"] });
    let certificate = plan("tutors", fresh, 12).await;
    let got = offered(&tok, None).await;
    assert!(!got.contains(&pupils), "A TUTOR IS JUDGED AS A GUARDIAN");
    assert_eq!(got, [helped, certificate]);
    // A meeting for a situation, earlier on the same list.
    let named = plan("tutors", json!({ "target_situation_ids": [situation] }), 11).await;
    assert_eq!(
        offered(&tok, None).await,
        [helped, named, certificate],
        "A STAGE IS LOST AFTER A SITUATION"
    );
    // A child who left the unit is no pupil there.
    w.db.exec(&format!(
        "UPDATE memberships SET ends_at = '2027-01-01T00:00:00Z' WHERE actor_id = '{other}' AND role = 'learner'"
    ))
    .await;
    let got = offered(&tok, None).await;
    assert!(
        !got.contains(&helped),
        "A PUPIL WHO LEFT IS JUDGED: {got:?}"
    );
    w.done().await;
}

/// A meeting for guardians is judged by the guardian, for themselves or acting for their child; their family then shares
/// the place, whatever their own profile, and is not invited.
#[tokio::test]
async fn a_guardian_is_judged_whoever_they_act_for() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let item = async |code: &str| {
        let b = json!({ "kind": "situation", "code": code, "label": code });
        id(&w.made(a, "ref_item", b).await["id"])
    };
    let (student, retired) = (item("student").await, item("retired").await);
    let person = async |situation: Uuid| {
        let (who, tok) = w.member(a, "parent").await;
        let b = json!({ "site_id": a.site, "first_name": "Pat", "last_name": "New", "kind": "guardian",
            "actor_id": who, "situation_id": situation });
        w.made(a, "individual", b).await;
        (who, tok)
    };
    let children = async |who: Uuid, all: J| {
        w.db.exec(&format!(
            "UPDATE memberships SET children = '{all}' WHERE actor_id = '{who}'"
        ))
        .await;
    };
    // The child is what the meeting is for, their guardian is not; of the other family it is the guardian who is.
    let pupil = async |situation: Uuid| {
        let who = w.named("Lia").await;
        w.db.exec(&format!(
            "UPDATE individuals SET situation_id = '{situation}' WHERE actor_id = '{who}'"
        ))
        .await;
        who
    };
    let child = pupil(student).await;
    let (outside, outside_tok) = person(retired).await;
    children(outside, json!([child])).await;
    let (first, second) = (pupil(retired).await, pupil(retired).await);
    let (inside, inside_tok) = person(student).await;
    children(inside, json!([first, second])).await;
    let (co, co_tok) = person(student).await;
    children(co, json!([second])).await;
    let (step, step_tok) = person(retired).await;
    children(step, json!([second])).await;
    let more = json!({ "beneficiary_id": null, "organisers": [w.people(a).await.0],
        "target_situation_ids": [student] });
    let m = w
        .meeting(a, "collective", "guardians", "2027-01-08T16:00:00Z", more)
        .await;
    let path = m.to_string();
    let invited = async || {
        let (st, j) = w
            .call(&a.staff, None, "GET", &format!("{m}/invited"), None)
            .await;
        assert_eq!(st, 200, "{j}");
        let mut all: Vec<Uuid> = j["items"].as_array().unwrap().iter().map(id).collect();
        all.sort();
        all
    };
    assert_eq!(w.open(&outside_tok, None).await, []);
    assert_eq!(
        w.open(&outside_tok, Some(child)).await,
        [],
        "a guardian gets in by acting for their child"
    );
    let r = w.call(&outside_tok, Some(child), "POST", &path, None).await;
    assert_eq!(r.0, 404, "{}", r.1);
    let mut both = vec![inside, co];
    both.sort();
    assert_eq!(invited().await, both, "a child is invited, or not a parent");
    assert_eq!(w.open(&step_tok, None).await, []);
    let r = w.call(&inside_tok, Some(first), "POST", &path, None).await;
    assert_eq!(r.0, 200, "a guardian is refused by their child: {}", r.1);
    // The place is the guardian's: whoever shares another child of theirs shares it.
    assert!(
        invited().await.is_empty(),
        "whoever shares another child of the holder is invited"
    );
    assert_eq!(w.open(&co_tok, None).await.len(), 1);
    assert_eq!(
        w.open(&step_tok, None).await.len(),
        1,
        "the place of their family is hidden from a co-parent"
    );
    w.done().await;
}

/// Parents who share a child are invited once one of them has a place no more, and each agency caps the list.
#[tokio::test]
async fn a_family_with_a_place_is_not_invited() {
    let Some(w) = world().await else { return };
    for (a, max) in [(&w.a, 1), (&w.b, 5)] {
        w.set(a, "booking.invited_max", json!(max)).await;
        let more = json!({ "beneficiary_id": null, "organisers": [w.people(a).await.0] });
        let m = w
            .meeting(a, "collective", "guardians", "2027-01-08T16:00:00Z", more)
            .await;
        let (child, _) = w.member(a, "learner").await;
        let mut all = vec![];
        for i in 0..4 {
            let (who, tok) = w.member(a, "parent").await;
            let b = json!({ "site_id": a.site, "first_name": "Pat", "last_name": format!("New {i}"),
                "kind": "guardian", "actor_id": who });
            w.made(a, "individual", b).await;
            if i < 2 {
                w.db.exec(&format!(
                    "UPDATE memberships SET children = '[\"{child}\"]' WHERE tenant_id = '{}' AND actor_id = '{who}'",
                    a.tenant.0
                ))
                .await;
            }
            all.push((who, tok));
        }
        assert_eq!(w.book(&all[0].1, m).await.0, 200);
        let invited = async || {
            let (st, j) = w
                .call(&a.staff, None, "GET", &format!("{m}/invited"), None)
                .await;
            assert_eq!(st, 200, "{j}");
            let got: Vec<Uuid> = j["items"].as_array().unwrap().iter().map(id).collect();
            (got, j)
        };
        let (got, j) = invited().await;
        assert!(
            !got.contains(&all[0].0) && !got.contains(&all[1].0),
            "a family with a place is invited: {j}"
        );
        assert_eq!(
            got.len() == 1 && j["more"] == json!(true),
            max == 1,
            "people named at most: {j}"
        );
        // Whoever's role ended is not invited, and their place is no longer the family's.
        for who in [all[0].0, all[2].0] {
            w.db.exec(&format!(
                "UPDATE memberships SET ends_at = '2027-01-01T00:00:00Z' WHERE actor_id = '{who}'"
            ))
            .await;
        }
        if max > 1 {
            let got = invited().await.0;
            assert!(
                !got.contains(&all[0].0) && !got.contains(&all[2].0),
                "invited by a role that ended: {got:?}"
            );
            assert!(
                got.contains(&all[1].0) && got.contains(&all[3].0),
                "a role that ended keeps the family's place: {got:?}"
            );
            // Someone staff took off it is not invited back.
            assert_eq!(w.book(&all[3].1, m).await.0, 200);
            let off = format!("/v1/occurrences/{m}/participants/remove");
            w.ok(a, "POST", &off, Some(json!({ "party_id": all[3].0 })))
                .await;
            let got = invited().await.0;
            assert!(
                got.contains(&all[1].0) && !got.contains(&all[3].0),
                "someone staff took off is invited back: {got:?}"
            );
        }
    }
    w.done().await;
}

/// Two tutors with a child of theirs: once one has a place, the other is still invited among tutors, and not among
/// everyone, where the family shares it (as in booking).
#[tokio::test]
async fn a_co_parent_is_invited_where_they_hold_their_own_place() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let (child, _) = w.member(a, "learner").await;
    let mut both = vec![];
    for i in 0..2 {
        let (who, tok) = w.member(a, "parent").await;
        w.db.bootstrap_member(a.tenant, ActorId(who), a.site, "tutor", &[])
            .await;
        w.db.exec(&format!(
            "UPDATE memberships SET children = '[\"{child}\"]' WHERE actor_id = '{who}' AND role = 'parent'"
        ))
        .await;
        let b = json!({ "site_id": a.site, "first_name": "Pat", "last_name": format!("New {i}"),
            "kind": "tutor", "actor_id": who });
        w.made(a, "individual", b).await;
        both.push((who, tok));
    }
    for (audience, invited) in [(json!("tutors"), true), (J::Null, false)] {
        let more = json!({ "beneficiary_id": null, "audience": audience, "organisers": [w.people(a).await.0] });
        let m = w
            .meeting(a, "collective", "tutors", "2027-01-08T16:00:00Z", more)
            .await;
        assert_eq!(w.book(&both[0].1, m).await.0, 200);
        let path = format!("{m}/invited");
        let (st, j) = w.call(&a.staff, None, "GET", &path, None).await;
        assert_eq!(st, 200, "{j}");
        assert_eq!(
            j["items"].as_array().unwrap().contains(&json!(both[1].0)),
            invited,
            "a co-parent invited otherwise than they book, {audience}: {j}"
        );
    }
    w.done().await;
}

/// A meeting's call is joined with a place on it only, by its organisers first; and it was held when an organiser and
/// someone with a place both connected.
#[tokio::test]
async fn a_meeting_is_joined_with_a_place() {
    let Some(w) = world().await else { return };
    for (a, early, before) in [(&w.a, None, "15:45:00"), (&w.b, Some(30), "15:30:00")] {
        w.clock(a, "2027-01-04T10:00:00Z").await;
        if let Some(n) = early {
            w.set(a, "occurrence.organiser_early_minutes", json!(n))
                .await;
        }
        let lead = w.people(a).await.0;
        let plan = async |start: &str| {
            let more = json!({ "beneficiary_id": null, "organisers": [lead] });
            w.remote(a, "guardians", start, more).await
        };
        let (held, alone, empty) = (
            plan("2027-01-08T16:00:00Z").await,
            plan("2027-01-08T18:00:00Z").await,
            plan("2027-01-08T20:00:00Z").await,
        );
        let join = async |tok: &str, m: Uuid| {
            send(&w.s, "GET", &format!("/v1/occurrences/{m}/join"), tok, None).await
        };
        let (parent, booked) = w.member(a, "parent").await;
        let (_, without) = w.member(a, "parent").await;
        let (carer, for_child) = w.member(a, "parent").await;
        let (child, _) = w.member(a, "learner").await;
        w.db.exec(&format!(
            "UPDATE memberships SET children = '[\"{child}\"]' WHERE tenant_id = '{}' AND actor_id = '{carer}'",
            a.tenant.0
        ))
        .await;
        for m in [held, alone, empty] {
            assert_eq!(w.book(&booked, m).await.0, 200);
        }
        let r = w
            .call(&for_child, Some(child), "POST", &held.to_string(), None)
            .await;
        assert_eq!(r.0, 200, "{}", r.1);
        // Before the window its organisers are told an earlier opening, and go in while the others wait.
        let organiser = w.token(a, lead);
        let (st, j) = join(&organiser, held).await;
        assert_eq!(
            (st, &j["opens_at"]),
            (200, &json!(format!("2027-01-08T{before}Z"))),
            "{j}"
        );
        let (st, j) = join(&booked, held).await;
        assert_eq!(
            (st, &j["opens_at"]),
            (200, &json!("2027-01-08T15:50:00Z")),
            "{j}"
        );
        w.clock(a, "2027-01-08T15:46:00Z").await;
        let (_, j) = join(&organiser, held).await;
        assert!(
            j["join_url"].is_string(),
            "an organiser waits with the others: {j}"
        );
        let (_, j) = join(&booked, held).await;
        assert!(
            j["join_url"].is_null(),
            "someone goes in with the organisers: {j}"
        );
        let chat = format!("/v1/occurrences/{held}/chat");
        let read = async |tok: &str| send(&w.s, "GET", &chat, tok, None).await.0;
        assert_eq!(
            (read(&organiser).await, read(&booked).await),
            (200, 404),
            "the chat does not open with the call"
        );
        w.set(a, "video.rating.ways", json!(["beneficiary", "organiser"]))
            .await;
        let rating = format!("/v1/occurrences/{held}/rating");
        let rate =
            async |tok: &str| send(&w.s, "POST", &rating, tok, Some(json!({ "stars": 4 }))).await;
        let (first, waits) = (rate(&organiser).await, rate(&booked).await);
        assert!(
            (200..300).contains(&first.0) && waits.0 == 404,
            "THE RATING DOES NOT OPEN WITH THE CALL: {first:?} {waits:?}"
        );
        w.clock(a, "2027-01-08T15:55:00Z").await;
        for tok in [&booked, &for_child] {
            let (st, j) = join(tok, held).await;
            assert!(
                st == 200 && j["join_url"].is_string(),
                "a place does not open the room: {j}"
            );
        }
        assert_eq!(join(&without, held).await.0, 404, "joined without a place");
        assert_eq!(
            join(&for_child, alone).await.0,
            404,
            "joined without a place"
        );
        // Who connected says whether it was held.
        let connect = async |who: Uuid, m: Uuid| {
            let b = json!({ "occurrence_id": m, "party_id": who, "at": "2027-01-08T15:56:00Z" });
            send(&w.s, "POST", "/test/webhooks/joined", &a.staff, Some(b)).await
        };
        for (who, m) in [(lead, held), (carer, held), (parent, alone)] {
            let (st, j) = connect(who, m).await;
            assert_eq!(st, 200, "who connected is not kept: {j}");
        }
        let (st, j) = connect(carer, empty).await;
        assert_eq!(
            (st, &j["code"]),
            (409, &json!("presence.not_a_participant")),
            "{j}"
        );
        w.clock(a, "2027-01-08T22:00:00Z").await;
        for (m, want) in [(held, "done"), (alone, "missed"), (empty, "missed")] {
            let j = w.ok(a, "GET", &format!("/v1/occurrences/{m}"), None).await;
            assert_eq!(
                j["status"],
                json!(want),
                "held or not, by who connected: {j}"
            );
        }
        assert_eq!(join(&booked, held).await.0, 404, "joined once it is over");
    }
    w.done().await;
}

/// Whoever the call lets in is counted as having come, and nobody else: one rule for both. Its organisers find the chat
/// open with the call; the call of someone's child in a tutorial is not theirs to have come to.
#[tokio::test]
async fn who_the_call_lets_in_is_who_came() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    w.clock(a, "2027-01-04T10:00:00Z").await;
    w.set(a, "booking.several_cancel", json!(true)).await;
    // An opening for the organisers set later than everybody's is not a later one.
    w.set(a, "occurrence.organiser_early_minutes", json!(5))
        .await;
    let (organiser, organiser_tok, theirs) = w.parent_of(a, 1).await;
    let (second, second_tok) = w.guardian(a, &[organiser]).await;
    let mut all = vec![];
    for day in 8..14 {
        let more = json!({ "beneficiary_id": null, "organisers": [organiser] });
        let at = format!("2027-01-{day:02}T16:00:00Z");
        all.push(w.remote(a, "guardians", &at, more).await);
    }
    let [
        co_parent,
        one_of_two,
        own_back,
        taken_off,
        nobody,
        of_organiser,
    ] = all[..]
    else {
        unreachable!()
    };
    let book = async |tok: &str, child: Option<Uuid>, m: Uuid, undo: bool| {
        let path = format!("{m}{}", if undo { "/cancel" } else { "" });
        let r = w.call(tok, child, "POST", &path, None).await;
        assert_eq!(r.0, 200, "{}", r.1);
    };
    // Booked by one parent, joined by the other.
    let (_, tok, kids) = w.parent_of(a, 1).await;
    let (other, other_tok) = w.guardian(a, &kids).await;
    book(&tok, Some(kids[0]), co_parent, false).await;
    // For two children, one place given back.
    let (two, two_tok, kids) = w.parent_of(a, 2).await;
    book(&two_tok, Some(kids[0]), one_of_two, false).await;
    book(&two_tok, Some(kids[1]), one_of_two, false).await;
    book(&two_tok, Some(kids[0]), one_of_two, true).await;
    // Their own given back, then one for their child.
    let (own, own_tok, kids) = w.parent_of(a, 1).await;
    book(&own_tok, None, own_back, false).await;
    book(&own_tok, None, own_back, true).await;
    book(&own_tok, Some(kids[0]), own_back, false).await;
    // Held by its provider too, who is no organiser of it.
    book(&own_tok, Some(kids[0]), of_organiser, false).await;
    let provider = w.people(a).await.0;
    w.db.exec(&format!(
        "UPDATE occurrences SET provider_id = '{provider}' WHERE id = '{of_organiser}'"
    ))
    .await;
    // Someone staff took off.
    let (off, off_tok, _) = w.parent_of(a, 1).await;
    book(&off_tok, None, taken_off, false).await;
    let path = format!("/v1/occurrences/{taken_off}");
    let b = json!({ "party_id": off });
    w.ok(a, "POST", &format!("{path}/participants/remove"), Some(b))
        .await;

    let join = async |tok: &str, m: Uuid| {
        send(&w.s, "GET", &format!("/v1/occurrences/{m}/join"), tok, None).await
    };
    let connect = async |who: Uuid, m: Uuid| {
        let b = json!({ "occurrence_id": m, "party_id": who, "at": "2027-01-08T15:56:00Z" });
        send(&w.s, "POST", "/test/webhooks/joined", &a.staff, Some(b)).await
    };
    let j = join(&organiser_tok, co_parent).await.1;
    assert_eq!(
        j["opens_at"],
        json!("2027-01-08T15:50:00Z"),
        "an organiser goes in after the others: {j}"
    );
    let none = (409, "presence.not_a_participant");
    for (who, tok, m, what) in [
        (off, &off_tok, taken_off, "someone staff took off"),
        (second, &second_tok, of_organiser, "an organiser's guardian"),
    ] {
        assert_eq!(join(tok, m).await.0, 404, "{what} is let in");
        assert_eq!(code(&connect(who, m).await), none, "{what} is counted");
    }
    for (day, who, tok, m) in [
        (8, other, &other_tok, co_parent),
        (9, two, &two_tok, one_of_two),
        (10, own, &own_tok, own_back),
        (11, off, &off_tok, taken_off),
        (12, organiser, &organiser_tok, nobody),
    ] {
        w.clock(a, &format!("2027-01-{day:02}T15:55:00Z")).await;
        assert_eq!(connect(organiser, m).await.0, 200);
        if who == off {
            continue;
        }
        let r = join(tok, m).await;
        assert!(r.0 == 200 && r.1["join_url"].is_string(), "{}", r.1);
        let r = connect(who, m).await;
        assert_eq!(r.0, 200, "let in, and not counted: {}", r.1);
    }
    w.clock(a, "2027-01-13T15:55:00Z").await;
    for who in [provider, own] {
        let r = connect(who, of_organiser).await;
        assert_eq!(r.0, 200, "{}", r.1);
    }
    // A guardian looks in on their child's tutorial: it is the child who has to come.
    let (watching, _) = w.guardian(a, &theirs).await;
    let host = w.people(a).await.0;
    let b = json!({ "site_id": a.site, "provider_id": host, "beneficiary_id": w.people(a).await.1, "title": "Maths",
        "starts_at": "2027-01-14T18:00:00Z", "ends_at": "2027-01-14T19:00:00Z", "delivery_mode": "remote" });
    let tutorial = id(&w.ok(a, "POST", "/v1/occurrences", Some(b)).await["id"]);
    w.db.exec(&format!(
        "INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role, provider_id) \
         VALUES ('{}', '{}', '{tutorial}', '{}', '{}', 'beneficiary', '{host}')",
        a.tenant.0,
        Uuid::now_v7(),
        a.site,
        theirs[0]
    ))
    .await;
    assert_eq!(
        code(&connect(watching, tutorial).await),
        none,
        "a guardian came to a tutorial for their child"
    );
    // Someone added to a tutorial to animate it takes part in it.
    let b = json!({ "party_id": organiser, "role": "organiser" });
    let path = format!("/v1/occurrences/{tutorial}/participants");
    w.ok(a, "POST", &path, Some(b)).await;
    let r = connect(organiser, tutorial).await;
    assert_eq!(
        r.0, 200,
        "AN ORGANISER OF A TUTORIAL IS NOT COUNTED: {}",
        r.1
    );
    w.clock(a, "2027-01-13T17:30:00Z").await;
    for (m, want) in [
        (co_parent, "done"),
        (one_of_two, "done"),
        (own_back, "done"),
        (taken_off, "missed"),
        (nobody, "missed"),
    ] {
        let j = w.ok(a, "GET", &format!("/v1/occurrences/{m}"), None).await;
        assert_eq!(j["status"], json!(want), "held or not, by who came: {j}");
    }
    let path = format!("/v1/occurrences/{of_organiser}");
    let j = w.ok(a, "GET", &path, None).await;
    assert_eq!(j["status"], "done", "HELD BY ITS PROVIDER: {j}");
    w.done().await;
}

/// Where the agency asks it, a place on a meeting is booked by people of its mode: the same answer as when staff add them.
#[tokio::test]
async fn a_meeting_is_booked_in_a_mode_of_ones_own() {
    let Some(w) = world().await else { return };
    let host = w.people(&w.a).await.0;
    let (who, tok) = w.member(&w.a, "tutor").await;
    let b = json!({ "site_id": w.a.site, "first_name": "Tia", "last_name": "New", "kind": "tutor", "actor_id": who,
        "modes": ["remote"] });
    w.made(&w.a, "individual", b).await;
    let more = json!({ "beneficiary_id": null, "organisers": [host] });
    let m = w
        .meeting(&w.a, "collective", "tutors", "2027-01-08T16:00:00Z", more)
        .await;
    w.set(&w.a, "occurrence.needs_person_mode", json!(["meeting"]))
        .await;
    let had = w.places(m).await;
    let (st, j) = w.book(&tok, m).await;
    let told = (st, j["code"].as_str(), j["params"]["mode"].as_str());
    let want = (409, Some("occurrence.person_mode"), Some("in_person"));
    assert_eq!(told, want, "A PLACE BOOKED IN THE OTHER MODE: {j}");
    assert_eq!(w.places(m).await, had);
    let set = format!(
        "UPDATE individuals SET modes = '[\"remote\", \"in_person\"]' WHERE actor_id = '{who}'"
    );
    w.db.exec(&set).await;
    let (st, j) = w.book(&tok, m).await;
    assert_eq!(st, 200, "a tutor of both modes: {j}");
    w.done().await;
}
impl W {
    /// A tutor of the school with a record.
    async fn known_tutor(&self, a: &Agency) -> (Uuid, String) {
        let (who, tok) = self.member(a, "tutor").await;
        let b = json!({ "site_id": a.site, "first_name": "Tia", "last_name": "New", "kind": "tutor",
            "actor_id": who });
        self.made(a, "individual", b).await;
        (who, tok)
    }

    /// Three weekly collective meetings for tutors from 11 January 2027, organised by `lead`: their ids.
    async fn weekly(&self, a: &Agency, lead: Uuid) -> Vec<Uuid> {
        self.weekly_of(a, lead, "collective").await
    }

    /// The date and those after it at another hour: a series of their own.
    async fn split(&self, a: &Agency, date: Uuid) {
        let b = json!({ "scope": "following", "local_time": "19:00:00" });
        let path = format!("/v1/occurrences/{date}/edit");
        self.ok(a, "POST", &path, Some(b)).await;
        let own = format!(
            "SELECT count(*) FROM occurrences o JOIN series s ON s.id = o.series_id
             WHERE o.id = '{date}' AND s.split_from IS NOT NULL"
        );
        assert_eq!(self.db.scalar(&own).await, 1, "no split");
    }

    async fn weekly_of(&self, a: &Agency, lead: Uuid, kind: &str) -> Vec<Uuid> {
        let periods = self.ok(a, "GET", "/v1/periods", None).await;
        let all = periods["items"].as_array().unwrap();
        let period = all.iter().find(|p| p["kind"] == "school_year").unwrap()["id"].clone();
        let b = json!({ "site_id": a.site, "provider_id": self.people(a).await.0, "title": "Each week",
            "duration_minutes": 60, "starts_at": "2027-01-11T17:00:00Z", "period_id": period, "roster": [],
            "until_on": "2027-01-25", "repeat": "weekly", "kind": "meeting", "meeting_type": kind,
            "audience": "tutors", "organisers": [lead], "delivery_mode": "in_person" });
        let j = self.ok(a, "POST", "/v1/series", Some(b)).await;
        let all = j["occurrences"].as_array().unwrap();
        assert_eq!(all.len(), 3, "{j}");
        all.iter().map(|o| id(&o["id"])).collect()
    }

    /// The messages of `flow` the agency queued since: who, by which channel.
    async fn sent(&self, a: &Agency, flow: &str) -> Vec<(Uuid, String)> {
        self.s.drain_jobs(a.tenant).await.unwrap();
        let mut all = vec![];
        for r in self.db.deliveries(a.tenant).await {
            let of = format!(
                "SELECT count(*) FROM deliveries WHERE id = '{}' AND flow = 'automation.{flow}'",
                r.id
            );
            if self.db.scalar(&of).await == 1 {
                all.push((r.recipient, r.channel));
            }
        }
        all.sort();
        all
    }
}

/// Staff invite the people a series of meetings is for: each once for the whole series, from whichever meeting, however
/// often and by two people at once; then only who is new. The invited read their own invitation and no other.
#[tokio::test]
async fn people_are_invited_once_a_series() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let (one, two, lead) = (
        w.known_tutor(a).await,
        w.known_tutor(a).await,
        w.known_tutor(a).await,
    );
    let m = w.weekly(a, lead.0).await;
    let invite = async |tok: &str, m: Uuid, q: &str| {
        w.call(tok, None, "POST", &format!("{m}/invite{q}"), None)
            .await
    };
    let r = invite(&a.staff, m[0], "?dry_run=true").await;
    assert_eq!(
        (r.0, &r.1["invited"]),
        (200, &json!(2)),
        "AN ORGANISER IS INVITED: {}",
        r.1
    );
    assert_eq!(w.sent(a, "meeting_series_invited").await, [], "a preview");

    let both = |mut v: Vec<Uuid>| {
        v.sort();
        let of = |who| ["email", "in_app"].map(|c: &str| (who, c.to_string()));
        v.into_iter().flat_map(of).collect::<Vec<_>>()
    };
    // Again, from another date of it.
    let x = invite(&a.staff, m[0], "").await;
    let y = invite(&a.staff, m[1], "").await;
    assert_eq!((x.0, y.0), (200, 200), "INVITED TWICE: {} {}", x.1, y.1);
    let n = |r: &J| r["invited"].as_u64().unwrap();
    assert_eq!(n(&x.1) + n(&y.1), 2, "INVITED TWICE: {} {}", x.1, y.1);
    assert_eq!(
        w.sent(a, "meeting_series_invited").await,
        both(vec![one.0, two.0]),
        "INVITED TWICE, OR AN ORGANISER IS"
    );
    let new = w.known_tutor(a).await;
    let r = invite(&a.staff, m[2], "").await;
    assert_eq!((r.0, &r.1["invited"]), (200, &json!(1)), "{}", r.1);
    assert_eq!(
        w.sent(a, "meeting_series_invited").await,
        both(vec![one.0, two.0, new.0]),
        "INVITED TWICE"
    );
    assert_eq!(
        w.sent(a, "meeting_invited").await,
        [],
        "told as one meeting"
    );

    // A meeting on its own invites again: it is another one.
    let more = json!({ "beneficiary_id": null, "organisers": [lead.0] });
    let alone = w
        .meeting(a, "collective", "tutors", "2027-01-08T16:00:00Z", more)
        .await;
    assert_eq!(w.book(&one.1, alone).await.0, 200);
    let r = invite(&a.staff, alone, "").await;
    assert_eq!((r.0, &r.1["invited"]), (200, &json!(2)), "{}", r.1);
    assert_eq!(
        w.sent(a, "meeting_invited").await,
        both(vec![two.0, new.0]),
        "whoever has a place is invited"
    );

    // Who reads an invitation, and who may send one.
    let mine = async |tok: &str| {
        let path = "/v1/records/meeting_invitation?limit=50";
        let (st, j) = send(&w.s, "GET", path, tok, None).await;
        assert_eq!(st, 200, "{j}");
        let all = j["items"].as_array().unwrap().iter();
        all.map(|r| id(&r["party_id"])).collect::<Vec<_>>()
    };
    assert_eq!(
        mine(&one.1).await,
        [one.0],
        "INVITATION: SOMEONE READS WHO ELSE WAS INVITED"
    );
    assert_eq!(mine(&lead.1).await.len(), 0);
    assert_eq!(mine(&a.staff).await.len(), 5);
    assert_eq!(mine(&w.b.staff).await.len(), 0);
    let elsewhere = Uuid::new_v4();
    w.db.add_org(a.tenant, &[(elsewhere, None)]).await;
    let away = ActorId(Uuid::new_v4());
    w.db.bootstrap_member(a.tenant, away, elsewhere, "coordinator", &[elsewhere])
        .await;
    let away = w.token(a, away.0);
    assert_eq!(mine(&away).await.len(), 0, "staff of another school");
    // A manager of the other school, too.
    let boss = ActorId(Uuid::new_v4());
    w.db.bootstrap_member(a.tenant, boss, elsewhere, "manager", &[elsewhere])
        .await;
    let boss = w.token(a, boss.0);
    assert_eq!(mine(&boss).await.len(), 0, "A MANAGER OF ANOTHER SCHOOL");
    w.known_tutor(a).await;
    assert_eq!(invite(&one.1, alone, "").await.0, 403, "A TUTOR INVITES");
    let path = format!("{alone}/invited");
    let r = w.call(&one.1, None, "GET", &path, None).await;
    assert_eq!(r.0, 403, "A TUTOR READS WHO IS TO BE INVITED: {}", r.1);
    for tok in [&away, &w.b.staff] {
        assert_eq!(invite(tok, alone, "").await.0, 404);
    }
    let b = json!({ "occurrence_id": alone, "site_id": a.site, "party_id": lead.0, "invited_by": lead.0,
        "title": "Mine", "starts_at": "2027-01-08T16:00:00Z" });
    let (st, j) = send(
        &w.s,
        "POST",
        "/v1/records/meeting_invitation",
        &a.staff,
        Some(b),
    )
    .await;
    assert_eq!((st, &j["code"]), (422, &json!("record.module_only")), "{j}");
    w.done().await;
}

/// Two of the staff invite at once, from two dates of a series: both are answered, and each person is invited once.
#[tokio::test]
async fn staff_who_invite_at_once_invite_each_person_once() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let (one, two, lead) = (
        w.known_tutor(a).await,
        w.known_tutor(a).await,
        w.known_tutor(a).await,
    );
    let m = w.weekly(a, lead.0).await;
    let invite = async |m: Uuid| {
        w.call(&a.staff, None, "POST", &format!("{m}/invite"), None)
            .await
    };
    let (x, y, z) = tokio::join!(invite(m[0]), invite(m[1]), invite(m[2]));
    let all = [&x, &y, &z];
    assert!(
        all.iter().all(|r| r.0 == 200),
        "AT ONCE: ONE OF THE STAFF IS REFUSED: {all:?}"
    );
    let mut sent = w.sent(a, "meeting_series_invited").await;
    sent.sort();
    let mut once = vec![];
    for who in [one.0, two.0] {
        once.extend(["email", "in_app"].map(|c| (who, c.to_string())));
    }
    once.sort();
    assert_eq!(sent, once, "AT ONCE: SOMEONE IS INVITED TWICE");
    w.done().await;
}

/// A series is one, whichever date staff invite from and however it was split: whoever has a place on a date of it, or was
/// invited to one, is not invited again. Only staff of its school invite, to the types the agency invites to.
#[tokio::test]
async fn a_series_counts_as_one_and_is_its_schools_to_invite_to() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let (placed, other, lead) = (
        w.known_tutor(a).await,
        w.known_tutor(a).await,
        w.known_tutor(a).await,
    );
    let m = w.weekly(a, lead.0).await;
    assert_eq!(w.book(&placed.1, m[0]).await.0, 200);
    let ask = async |tok: &str, method: &str, path: String, b: Option<J>| {
        w.call(tok, None, method, &path, b).await
    };
    let invite = async |tok: &str, m: Uuid| ask(tok, "POST", format!("{m}/invite"), None).await;

    // Manager and coordinator, of another school: they see every meeting of the agency, and invite to none of this one.
    let far = Uuid::new_v4();
    w.db.add_org(a.tenant, &[(far, None)]).await;
    let both = Uuid::new_v4();
    for role in ["manager", "coordinator"] {
        w.db.bootstrap_member(a.tenant, ActorId(both), far, role, &[far])
            .await;
    }
    let both = w.token(a, both);
    let r = invite(&both, m[1]).await;
    assert_eq!(r.0, 403, "staff of another school invite: {}", r.1);
    let r = ask(&both, "GET", format!("{}/invited", m[1]), None).await;
    assert_eq!(r.0, 403, "STAFF OF ANOTHER SCHOOL READ WHO: {}", r.1);

    let names = json!({ "party_ids": [other.0] });
    let r = ask(&a.staff, "POST", format!("{}/invite", m[1]), Some(names)).await;
    assert_eq!(r.0, 422, "NAMES SENT ARE IGNORED: {}", r.1);

    let boss = Uuid::new_v4();
    w.db.bootstrap_member(a.tenant, ActorId(boss), a.site, "manager", &[a.site])
        .await;
    let r = invite(&w.token(a, boss), m[1]).await;
    assert_eq!(
        (r.0, &r.1["invited"]),
        (200, &json!(1)),
        "INVITED WITH A PLACE ON ANOTHER DATE: {}",
        r.1
    );
    let sent = w.sent(a, "meeting_series_invited").await;
    assert!(sent.iter().all(|x| x.0 == other.0), "{sent:?}");

    w.split(a, m[1]).await;
    w.split(a, m[2]).await;
    for date in &m {
        let r = invite(&a.staff, *date).await;
        assert_eq!(
            (r.0, &r.1["invited"]),
            (200, &json!(0)),
            "INVITED AGAIN AFTER A SPLIT: {}",
            r.1
        );
    }

    let more = json!({ "beneficiary_id": null, "organisers": [lead.0] });
    let info = w
        .meeting(a, "information", "tutors", "2027-01-08T16:00:00Z", more)
        .await;
    let r = invite(&a.staff, info).await;
    assert_eq!(
        (r.0, &r.1["code"]),
        (409, &json!("booking.no_invitations")),
        "INVITED TO ANOTHER TYPE: {}",
        r.1
    );
    w.done().await;
}

/// The staff an agency lists are told of a collective meeting, and once of a series, but never whoever planned it.
#[tokio::test]
async fn staff_are_told_of_a_new_collective_meeting() {
    let Some(w) = world().await else { return };
    w.set(&w.b, "booking.recap_to", json!([])).await;
    let mut other = vec![];
    for a in [&w.a, &w.b] {
        let who = ActorId(Uuid::new_v4());
        w.db.bootstrap_member(a.tenant, who, a.site, "coordinator", &[a.site])
            .await;
        other.push((who.0, "in_app".to_string()));
        let lead = w.people(a).await.0;
        let dates = w.weekly(a, lead).await;
        // Neither the new half of a split series nor a series of another type is news.
        let told = async |why: &str| {
            let n = w.sent(a, "meeting_series_recap").await.len();
            assert_eq!(n, usize::from(a.tenant == w.a.tenant), "RECAP: {why}");
        };
        told("ITS PLANNER IS TOLD OF A SERIES").await;
        w.split(a, dates[1]).await;
        told("HALF A SPLIT SERIES IS NEWS").await;
        w.weekly_of(a, w.people(a).await.0, "information").await;
        told("A SERIES OF ANOTHER TYPE IS NEWS").await;
        let each = w.sent(a, "meeting_recap").await;
        assert_eq!(each, [], "RECAP: ONE FOR EACH DATE");
        for (kind, at) in [("collective", 16), ("information", 18)] {
            let more = json!({ "beneficiary_id": null, "organisers": [lead] });
            let at = format!("2027-01-08T{at}:00:00Z");
            let m = w.meeting(a, kind, "tutors", &at, more).await;
            let jobs = w.db.jobs(a.tenant).await;
            let waits = jobs
                .iter()
                .any(|j| j.flow == "meeting_recap" && j.record == Some(m));
            assert_eq!(
                waits,
                kind == "collective",
                "RECAP: A JOB FOR EVERY SESSION: {kind}"
            );
        }
    }
    for flow in ["meeting_recap", "meeting_series_recap"] {
        assert_eq!(
            w.sent(&w.a, flow).await,
            [other[0].clone()],
            "RECAP: NOT TOLD ONCE: {flow}"
        );
        assert_eq!(
            w.sent(&w.b, flow).await,
            [],
            "RECAP: AN AGENCY THAT LISTS NOBODY"
        );
    }
    w.done().await;
}
