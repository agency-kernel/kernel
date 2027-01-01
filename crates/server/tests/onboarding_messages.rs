//! The messages of a sign-up and its meetings (f-messages-onboarding): one test per message, each really sent to who
//! booked or signed up. Real database, real HTTP router, controlled clock, captured channels.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::{ContactPoint, TestDb};
use kernel_api::{
    ActorId, Clock, NaiveDate, Record, RecordId, Records, RequestCtx, TenantId, Uuid, Value, Write,
};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

/// When the meetings start; the agency's clock is at 2 January, 10:00.
const START: &str = "2027-01-08T16:00:00Z";

/// An agency with one school, its coordinator and a school year.
struct Agency {
    tenant: TenantId,
    site: Uuid,
    admin: Uuid,
    staff: String,
}

struct W {
    db: TestDb,
    s: Shared,
    a: Agency,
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
                .chain([("messaging.quiet_hours_channels", json!([]))])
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
    Some(W { db, s, a })
}

async fn agency(db: &TestDb, s: &Shared) -> Agency {
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site, staff) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_org(tenant, &[(net, None), (site, Some(net))]).await;
    for role in ["coordinator", "manager", "test_admin"] {
        db.bootstrap_member(tenant, ActorId(staff), net, role, &[net])
            .await;
    }
    let admin = staff;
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
        admin,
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

    /// A setting of the agency, changed as its staff change it.
    async fn set(&self, key: &str, value: J) {
        let kernel = self.s.kernel.clone();
        kernel
            .set_tenant_setting(&self.staff_ctx(), key, value)
            .await
            .unwrap();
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

    /// Someone new at the agency's school in `role`, and their token.
    async fn member(&self, a: &Agency, role: &str) -> (Uuid, String) {
        let who = Uuid::new_v4();
        self.db
            .bootstrap_member(a.tenant, ActorId(who), a.site, role, &[])
            .await;
        (who, self.token(a, who))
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

    /// Someone new in `role` with an email address, and their token.
    async fn reachable(&self, role: &str) -> (Uuid, String) {
        let (who, tok) = self.member(&self.a, role).await;
        self.db
            .add_contact_point(
                self.a.tenant,
                ContactPoint {
                    party: who,
                    channel: "email",
                    value: &format!("{who}@example.test"),
                    verified: true,
                    purposes: &["session_updates"],
                    preferred: true,
                    opted_out: false,
                },
            )
            .await;
        (who, tok)
    }

    async fn at(&self, at: &str) {
        self.clock(&self.a, at).await;
    }

    /// What was sent about sign-ups so far: (message, to), in alphabetical order. A message refused on its way fails.
    async fn sent(&self) -> Vec<(String, Uuid)> {
        self.s.drain_jobs(self.a.tenant).await.unwrap();
        self.s.dispatch_tenant(self.a.tenant).await.unwrap();
        for d in self.db.deliveries(self.a.tenant).await {
            let off = d.reason.as_deref() == Some("messaging.switched_off");
            // Those of these messages: a session's own have other steps.
            let ours = d.step.ends_with(".tell");
            assert!(!ours || d.state == "sent" || off, "not sent: {d:?}");
        }
        let all = self.s.channels.captured(self.a.tenant);
        let ours = all.iter().filter_map(|m| {
            let name = m.template.strip_prefix("message.onboarding.")?;
            Some((name.to_string(), m.to))
        });
        let mut ours: Vec<_> = ours.collect();
        ours.sort();
        ours
    }

    fn params(&self, name: &str) -> J {
        let all = self.s.channels.captured(self.a.tenant);
        let of = |m: &&kernel_api::messaging::Message| m.template.ends_with(name);
        all.iter().find(of).map(|m| m.params.clone()).unwrap()
    }

    async fn slot(&self, kind: &str, audience: &str) -> Uuid {
        self.meeting(&self.a, kind, audience, START, json!({}))
            .await
    }

    async fn cancel(&self, meeting: Uuid) {
        let why = json!({ "inputs": { "reason": "site_closed" } });
        let path = format!("/v1/commands/occurrences/{meeting}/cancel");
        self.ok(&self.a, "POST", &path, Some(why)).await;
    }

    async fn attendance(&self, meeting: Uuid, who: Uuid, value: &str) {
        let q = format!("/v1/records/participation?f.occurrence_id={meeting}&f.party_id={who}");
        let list = self.ok(&self.a, "GET", &q, None).await;
        let row = &list["items"][0];
        let reason = value.starts_with("absent").then_some("illness");
        let b = json!({ "attendance": value, "absence_reason": reason, "version": row["version"] });
        let path = format!("/v1/records/participation/{}", row["id"].as_str().unwrap());
        self.ok(&self.a, "PATCH", &path, Some(b)).await;
    }

    /// A person of `kind` in the directory, linked to a new user in `role`.
    async fn person(&self, kind: &str, role: &str, first: &str) -> (Uuid, Uuid) {
        let (who, _) = self.reachable(role).await;
        let b = json!({ "site_id": self.a.site, "first_name": first, "last_name": "Test", "kind": kind, "actor_id": who });
        let j = self
            .ok(&self.a, "POST", "/v1/records/individual", Some(b))
            .await;
        (id(&j["id"]), who)
    }

    /// A step of a person's sign-up is done, through the module's command.
    async fn step(&self, person: Uuid, field: &str) {
        let day = NaiveDate::from_ymd_opt(2027, 1, 2).unwrap();
        let path = format!("/v1/records/individual/{person}");
        let row = self.ok(&self.a, "GET", &path, None).await;
        let version = Value::Int(row["version"].as_i64().unwrap());
        let w = Write::Command {
            entity: "individuals".into(),
            id: RecordId(person),
            command: "onboarding_step".into(),
            inputs: Record::new(),
            fields: Record::from([
                (field.to_string(), Value::Date(day)),
                (manifest::VERSION.to_string(), version),
            ]),
        };
        (self.s.kernel.batch(&self.staff_ctx(), vec![w]).await).unwrap();
    }

    fn staff_ctx(&self) -> RequestCtx {
        RequestCtx::user(self.a.tenant, ActorId(self.a.admin))
    }

    async fn done(self) {
        let W { db, s, .. } = self;
        drop(s);
        db.drop_db().await;
    }
}

fn to(name: &str, who: Uuid) -> (String, Uuid) {
    (name.into(), who)
}

/// Whoever books a place is told once, of the kind of meeting it is and when it is; booking it again says nothing, and
/// a place that staff gave says nothing.
#[tokio::test]
async fn whoever_books_a_meeting_is_told() {
    let Some(w) = world().await else { return };
    let info = w.slot("information", "tutors").await;
    let welcome = w.slot("welcome", "guardians").await;
    let (tutor, tok) = w.reachable("tutor").await;
    let (parent, parent_tok) = w.reachable("parent").await;
    let (child, _) = w.reachable("learner").await;
    w.db.exec(&format!(
        "UPDATE memberships SET children = '[\"{child}\"]' WHERE tenant_id = '{}' AND actor_id = '{parent}'",
        w.a.tenant.0
    ))
    .await;
    for _ in 0..2 {
        assert_eq!(w.book(&tok, info).await.0, 200);
    }
    let r = w
        .call(&parent_tok, Some(child), "POST", &welcome.to_string(), None)
        .await;
    assert_eq!(r.0, 200, "{}", r.1);
    let booked = [to("info_booked", tutor), to("welcome_booked", parent)];
    assert_eq!(
        w.sent().await,
        booked,
        "the wrong person is told of a booking"
    );
    assert_eq!(
        w.params("info_booked")["starts_at"],
        json!("2027-01-08 16:00 (UTC)")
    );
    let (added, _) = w.reachable("tutor").await;
    let path = format!("/v1/occurrences/{info}/participants");
    w.ok(
        &w.a,
        "POST",
        &path,
        Some(json!({ "party_id": added, "role": "beneficiary" })),
    )
    .await;
    assert_eq!(
        w.sent().await,
        booked,
        "a place staff gave is announced as booked"
    );
    w.done().await;
}

/// Only the meetings a message is about wait for its time: another session plans no job for it.
#[tokio::test]
async fn a_session_waits_for_no_meeting_message() {
    let Some(w) = world().await else { return };
    let jobs = async |meeting: Uuid| {
        let of = "SELECT count(*) FROM jobs WHERE flow LIKE 'meeting_%' AND record_id =";
        w.db.scalar(&format!("{of} '{meeting}'")).await
    };
    let info = w.slot("information", "tutors").await;
    assert_eq!(
        // Four for whoever booked, the hour before by email too, and two for the copies staff may ask for.
        jobs(info).await,
        6,
        "a job waits for a meeting of another type"
    );
    w.done().await;
}

/// The two reminders go to whoever still holds a place, as long before the meeting as the agency sets, also when it
/// changes that after the booking.
#[tokio::test]
async fn a_booked_meeting_is_reminded_twice() {
    let Some(w) = world().await else { return };
    let info = w.slot("information", "tutors").await;
    let welcome = w.slot("welcome", "guardians").await;
    let (tutor, tok) = w.reachable("tutor").await;
    let (parent, parent_tok) = w.reachable("parent").await;
    let (_, gone) = w.reachable("tutor").await;
    for (t, m) in [(&tok, info), (&parent_tok, welcome), (&gone, info)] {
        assert_eq!(w.book(t, m).await.0, 200);
    }
    assert_eq!(
        w.call(&gone, None, "POST", &format!("{info}/cancel"), None)
            .await
            .0,
        200
    );
    let reminders = async || {
        let mut all = w.sent().await;
        all.retain(|(name, _)| name.contains("reminder"));
        all
    };
    // Two days before, not one, from now on.
    w.set("reminder.signup_first_minutes", json!(2880)).await;
    w.at("2027-01-06T15:59:00Z").await;
    assert_eq!(reminders().await, [], "a reminder goes too early");
    w.at("2027-01-06T16:01:00Z").await;
    let first = [
        to("info_reminder_day", tutor),
        to("welcome_reminder_day", parent),
    ];
    assert_eq!(
        reminders().await,
        first,
        "the first, and NOT YET THE HOUR'S"
    );
    w.at("2027-01-08T14:59:00Z").await;
    assert_eq!(
        reminders().await,
        first,
        "the second reminder goes too early"
    );
    w.at("2027-01-08T15:01:00Z").await;
    let both = [
        to("info_reminder_day", tutor),
        to("info_reminder_hour", tutor),
        to("info_reminder_hour_email", tutor),
        to("welcome_reminder_day", parent),
        to("welcome_reminder_hour", parent),
        to("welcome_reminder_hour_email", parent),
    ];
    assert_eq!(
        reminders().await,
        both,
        "the second reminder, in the app and BY EMAIL"
    );
    let all = w.s.channels.captured(w.a.tenant);
    let mut email = all.iter().filter(|m| m.template.ends_with("_hour_email"));
    assert!(email.all(|m| m.channel == "email"), "on ANOTHER CHANNEL");
    w.done().await;
}

/// Someone marked absent is asked to choose another date, a day after the meeting; someone who came is not.
#[tokio::test]
async fn whoever_missed_a_meeting_is_asked_to_choose_another() {
    let Some(w) = world().await else { return };
    let info = w.slot("information", "tutors").await;
    let welcome = w.slot("welcome", "guardians").await;
    let (absent, tok) = w.reachable("tutor").await;
    let (came, came_tok) = w.reachable("tutor").await;
    let (parent, parent_tok) = w.reachable("parent").await;
    for (t, m) in [(&tok, info), (&came_tok, info), (&parent_tok, welcome)] {
        assert_eq!(w.book(t, m).await.0, 200);
    }
    w.at("2027-01-08T17:30:00Z").await;
    w.attendance(info, absent, "absent_unexcused").await;
    w.attendance(info, came, "present").await;
    w.attendance(welcome, parent, "absent_excused").await;
    let missed = async || {
        let mut all = w.sent().await;
        all.retain(|(name, _)| name.contains("missed"));
        all
    };
    assert_eq!(missed().await, [], "told before the delay is over");
    w.at("2027-01-09T17:01:00Z").await;
    let told = [to("info_missed", absent), to("welcome_missed", parent)];
    assert_eq!(missed().await, told, "who missed the meeting");
    w.done().await;
}

/// A cancelled meeting tells whoever booked it, and reminds nobody any more.
#[tokio::test]
async fn a_cancelled_meeting_tells_whoever_booked_it() {
    let Some(w) = world().await else { return };
    let info = w.slot("information", "tutors").await;
    let welcome = w.slot("welcome", "guardians").await;
    let (tutor, tok) = w.reachable("tutor").await;
    let (parent, parent_tok) = w.reachable("parent").await;
    assert_eq!(w.book(&tok, info).await.0, 200);
    assert_eq!(w.book(&parent_tok, welcome).await.0, 200);
    w.sent().await;
    w.cancel(info).await;
    w.cancel(welcome).await;
    w.sent().await;
    w.at("2027-01-10T16:00:00Z").await;
    let told = [
        to("info_booked", tutor),
        to("info_cancelled", tutor),
        to("welcome_booked", parent),
        to("welcome_cancelled", parent),
    ];
    assert_eq!(
        w.sent().await,
        told,
        "a cancelled meeting is reminded, or not told"
    );
    w.done().await;
}

/// A reminder held through the night says nothing once its meeting is cancelled, has moved or has begun; one still true
/// goes in the morning, and the moved meeting gets its own.
#[tokio::test]
async fn a_reminder_held_overnight_goes_only_while_it_is_true() {
    let Some(w) = world().await else { return };
    w.set("messaging.quiet_hours_channels", json!(["email"]))
        .await;
    // At 07:00 for a meeting at 16:00, at 22:30 the evening before for one at 07:30: the night lasts from 21:00 to 08:00.
    w.set("reminder.signup_first_minutes", json!(540)).await;
    let early = "2027-01-08T07:30:00Z";
    let begun = w
        .meeting(&w.a, "information", "tutors", early, json!({}))
        .await;
    let mut who = vec![];
    let mut meetings = vec![begun];
    for _ in 0..3 {
        meetings.push(w.slot("information", "tutors").await);
    }
    for m in &meetings {
        let (person, tok) = w.reachable("tutor").await;
        assert_eq!(w.book(&tok, *m).await.0, 200);
        who.push(person);
    }
    let (cancelled, moved, kept) = (meetings[1], meetings[2], who[3]);
    let reminded = async || {
        w.s.drain_jobs(w.a.tenant).await.unwrap();
        w.s.dispatch_tenant(w.a.tenant).await.unwrap();
        let all = w.s.channels.captured(w.a.tenant);
        let ours = all
            .iter()
            .filter(|m| m.template.ends_with("info_reminder_day"));
        ours.map(|m| m.to).collect::<Vec<_>>()
    };
    w.at("2027-01-07T22:31:00Z").await;
    reminded().await;
    w.at("2027-01-08T07:05:00Z").await;
    assert!(reminded().await.is_empty(), "sent in the night");
    let held = w.db.deliveries(w.a.tenant).await;
    let day = |d: &&kernel::testkit::OutboxEntry| d.step == "v2.tell" && d.channel == "email";
    let held = held.iter().filter(day).count();
    assert_eq!(held, 4, "each meeting has its reminder waiting");
    w.cancel(cancelled).await;
    let b = json!({ "inputs": { "starts_at": "2027-01-09T20:00:00Z", "ends_at": "2027-01-09T21:00:00Z",
        "reason": "schedule_change" } });
    let path = format!("/v1/commands/occurrences/{moved}/move");
    w.ok(&w.a, "POST", &path, Some(b)).await;
    // Sent before the timers run: the meeting that has begun still reads as planned.
    let morning = json!({ "set": "2027-01-08T08:01:00Z" });
    w.ok(&w.a, "POST", "/test/clock", Some(morning)).await;
    w.s.dispatch_tenant(w.a.tenant).await.unwrap();
    let told = reminded().await;
    let all = w.db.deliveries(w.a.tenant).await;
    let late = Some("messaging.no_longer_due");
    let gone = all.iter().filter(day);
    let gone = gone.filter(|d| d.reason.as_deref() == late).count();
    assert!(gone > 0, "NOTHING is judged when it is sent");
    assert!(!told.contains(&who[0]), "a meeting that HAS BEGUN");
    assert!(!told.contains(&who[1]), "a CANCELLED meeting");
    assert!(!told.contains(&who[2]), "a moved meeting's OLD TIME");
    assert_eq!((told, gone), (vec![kept], 3), "one goes, three say why");
    w.at("2027-01-09T11:01:00Z").await;
    assert_eq!(reminded().await, [kept, who[2]], "the moved one, once");
    w.done().await;
}

/// The agency opens its video rooms two hours ahead: the meeting is under way then, and its reminder an hour before
/// still goes.
#[tokio::test]
async fn a_meeting_whose_room_opens_early_is_still_reminded_of() {
    let Some(w) = world().await else { return };
    w.set("occurrence.join_window_minutes", json!(120)).await;
    let video = json!({ "delivery_mode": "remote" });
    let m = w.meeting(&w.a, "information", "tutors", START, video).await;
    let (person, tok) = w.reachable("tutor").await;
    assert_eq!(w.book(&tok, m).await.0, 200);
    w.at("2027-01-08T14:30:00Z").await;
    w.sent().await;
    let open = "SELECT count(*) FROM occurrences WHERE status = 'in_progress'";
    assert_eq!(w.db.scalar(open).await, 1, "the room is open");
    w.at("2027-01-08T15:01:00Z").await;
    let hour = to("info_reminder_hour", person);
    assert!(
        w.sent().await.contains(&hour),
        "an OPEN ROOM silences the reminder"
    );
    w.done().await;
}

/// A meeting that moves tells whoever booked it, with its new time, and nobody who gave their place back; its reminders
/// follow it.
#[tokio::test]
async fn a_moved_meeting_tells_whoever_booked_it() {
    let Some(w) = world().await else { return };
    let info = w.slot("information", "tutors").await;
    let welcome = w.slot("welcome", "guardians").await;
    let (tutor, tok) = w.reachable("tutor").await;
    let (parent, parent_tok) = w.reachable("parent").await;
    let (_, gone) = w.reachable("tutor").await;
    assert_eq!(w.book(&tok, info).await.0, 200);
    assert_eq!(w.book(&gone, info).await.0, 200);
    assert_eq!(w.book(&parent_tok, welcome).await.0, 200);
    let left = format!("{info}/cancel");
    assert_eq!(w.call(&gone, None, "POST", &left, None).await.0, 200);
    w.sent().await;
    for m in [info, welcome] {
        let b = json!({ "inputs": { "starts_at": "2027-01-09T16:00:00Z", "ends_at": "2027-01-09T17:00:00Z",
            "reason": "schedule_change" } });
        let path = format!("/v1/commands/occurrences/{m}/move");
        w.ok(&w.a, "POST", &path, Some(b)).await;
    }
    let of = |all: Vec<(String, Uuid)>, end: &str| -> Vec<_> {
        all.into_iter().filter(|(n, _)| n.ends_with(end)).collect()
    };
    let moved = [to("info_moved", tutor), to("welcome_moved", parent)];
    assert_eq!(of(w.sent().await, "_moved"), moved, "who is told of a move");
    let at = json!("2027-01-09 16:00 (UTC)");
    assert_eq!(w.params("info_moved")["starts_at"], at);
    w.at("2027-01-07T16:01:00Z").await;
    assert_eq!(of(w.sent().await, "_day"), [], "a reminder of the old time");
    w.at("2027-01-08T16:01:00Z").await;
    let days = [
        to("info_reminder_day", tutor),
        to("welcome_reminder_day", parent),
    ];
    assert_eq!(
        of(w.sent().await, "_day"),
        days,
        "no reminder of the new time"
    );
    w.done().await;
}

/// Each step done is told to the person it is about, by their first name; the team's validation says that the file is
/// complete, in the words for a tutor or for a family.
#[tokio::test]
async fn a_step_done_is_told_and_so_is_a_complete_file() {
    let Some(w) = world().await else { return };
    w.set("background_check.dossier", json!(false)).await;
    let (tutor, tutor_user) = w.person("tutor", "tutor", "Ana").await;
    let (family, family_user) = w.person("guardian", "parent", "Ben").await;
    w.step(tutor, "info_meeting_on").await;
    assert_eq!(w.sent().await, [to("info_attended", tutor_user)]);
    assert_eq!(w.params("info_attended")["first_name"], json!("Ana"));
    w.step(tutor, "rules_accepted_on").await;
    let steps = [
        to("info_attended", tutor_user),
        to("step_completed", tutor_user),
    ];
    assert_eq!(w.sent().await, steps);
    w.step(tutor, "record_validated_on").await;
    w.step(family, "record_validated_on").await;
    let all = [
        to("completed", tutor_user),
        to("completed_family", family_user),
        steps[0].clone(),
        steps[1].clone(),
    ];
    assert_eq!(
        w.sent().await,
        all,
        "a complete file is told in the wrong words"
    );
    w.done().await;
}

/// An agency switches any of these messages off, and chooses the channel it goes by.
#[tokio::test]
async fn an_agency_switches_a_meeting_message_off_or_to_another_channel() {
    let Some(w) = world().await else { return };
    let info = w.slot("information", "tutors").await;
    let welcome = w.slot("welcome", "guardians").await;
    w.set("messaging.off", json!(["message.onboarding.info_booked"]))
        .await;
    let by = json!({ "message.onboarding.welcome_booked": { "email": "in_app" } });
    w.set("messaging.channels", by).await;
    let (_, tok) = w.reachable("tutor").await;
    let (parent, parent_tok) = w.reachable("parent").await;
    assert_eq!(w.book(&tok, info).await.0, 200);
    assert_eq!(w.book(&parent_tok, welcome).await.0, 200);
    assert_eq!(w.sent().await, [to("welcome_booked", parent)]);
    let all = w.s.channels.captured(w.a.tenant);
    let m = all
        .iter()
        .find(|m| m.template.ends_with("welcome_booked"))
        .unwrap();
    assert_eq!((m.channel.as_str(), &m.address), ("in_app", &None));
    w.done().await;
}

/// The coordinators have a copy of both reminders of a meeting once their agency asks, on the channel it asks for.
#[tokio::test]
async fn staff_are_reminded_of_a_meeting_once_the_agency_asks() {
    let Some(w) = world().await else { return };
    w.slot("information", "tutors").await;
    let channel = |c: &str| json!({ "message.onboarding.staff_reminder_first": { c: c }, "message.onboarding.staff_reminder_second": { c: c } });
    let copies = async || {
        w.sent().await;
        let all = w.s.channels.captured(w.a.tenant);
        let staff = all.iter().filter_map(|m| {
            let name = m
                .template
                .strip_prefix("message.onboarding.staff_reminder_")?;
            Some((name.to_string(), m.to, m.channel.clone()))
        });
        staff.collect::<Vec<_>>()
    };
    w.at("2027-01-07T16:01:00Z").await;
    assert_eq!(copies().await, [], "a reminder copied to STAFF unasked");
    w.set("messaging.channels", channel("in_app")).await;
    w.at("2027-01-08T15:01:00Z").await;
    let second = |channel: &str| ("second".to_string(), w.a.admin, channel.to_string());
    assert_eq!(copies().await, [second("in_app")], "the copy ASKED FOR");
    w.done().await;
}

/// The coordinators of the site have a copy of a booking once their agency asks for it.
#[tokio::test]
async fn staff_are_told_of_a_booking_once_the_agency_asks() {
    let Some(w) = world().await else { return };
    let info = w.slot("information", "tutors").await;
    let (_, unasked) = w.reachable("tutor").await;
    let (_, asked) = w.reachable("tutor").await;
    let copies = async || {
        w.sent().await;
        let all = w.s.channels.captured(w.a.tenant);
        let staff = all.iter().filter_map(|m| {
            let copy = m.template == "message.onboarding.staff_booked";
            copy.then(|| (m.to, m.channel.clone()))
        });
        staff.collect::<Vec<_>>()
    };
    assert_eq!(w.book(&unasked, info).await.0, 200);
    assert_eq!(copies().await, [], "a booking copied to STAFF unasked");
    let on = json!({ "message.onboarding.staff_booked": { "email": "in_app" } });
    w.set("messaging.channels", on).await;
    assert_eq!(w.book(&asked, info).await.0, 200);
    let copy = (w.a.admin, "in_app".to_string());
    assert_eq!(copies().await, [copy], "the copy of a booking ASKED FOR");
    w.done().await;
}
