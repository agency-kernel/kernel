//! Who is told of a cancelled session, one session of each kind (G-TRI-SESJ-8): really sent, to these people and to
//! nobody else. Real database, real HTTP router, controlled clock, captured channels.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::{ContactPoint, TestDb};
use kernel_api::{ActorId, Clock, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

#[path = "session_messages/emails.rs"]
mod emails;
#[path = "session_messages/reminders.rs"]
mod reminders;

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
                .chain([
                    ("messaging.quiet_hours_channels", json!([])),
                    // One person gets more here in an hour than an agency sends.
                    ("messaging.rate_limit_per_hour", json!(1000)),
                    ("messaging.app_url", json!("https://app.example.test")),
                ])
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

/// The people around one session, each with an email address; the parent has a phone too.
struct People {
    tutor: Uuid,
    child: Uuid,
    parent: Uuid,
    volunteer: Uuid,
}

/// (message, to, channel) of each message sent.
type Sent = Vec<(String, Uuid, String)>;

impl W {
    async fn ok(&self, tok: &str, path: &str, body: J) -> J {
        let (st, j) = send(&self.s, "POST", path, tok, Some(body)).await;
        assert!((200..300).contains(&st), "{path}: {st} {j}");
        j
    }

    fn token(&self, who: Uuid) -> String {
        self.s
            .auth
            .issue(self.a.tenant, ActorId(who), 86400 * 60)
            .unwrap()
    }

    async fn reach(&self, who: Uuid) {
        self.point(who, "email", &address(who)).await;
    }

    async fn point(&self, who: Uuid, channel: &'static str, value: &str) {
        let point = ContactPoint::verified(who, channel, value, &["session_updates"]);
        self.db.add_contact_point(self.a.tenant, point).await;
    }

    /// Someone of the school, a volunteer with these roles.
    async fn person(&self, roles: J) -> Uuid {
        let who = Uuid::new_v4();
        self.db
            .bootstrap_member(self.a.tenant, ActorId(who), self.a.site, "referent", &[])
            .await;
        self.record(who, ("staff", "Vic", "active"), roles).await;
        self.reach(who).await;
        who
    }

    /// A record of `who` in the directory: its kind, first name and status, and their volunteer roles.
    async fn record(&self, who: Uuid, (kind, name, status): (&str, &str, &str), roles: J) {
        self.db
            .exec(&format!(
                "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, status, actor_id, \
                 volunteer_roles) VALUES ('{}', '{}', '{}', '{name}', 'Test', '{kind}', '{status}', '{who}', '{roles}')",
                self.a.tenant.0,
                Uuid::now_v7(),
                self.a.site
            ))
            .await;
    }

    /// `who` may cancel sessions of the school from now on, as its coordinator.
    async fn coordinates(&self, who: Uuid) {
        self.db
            .bootstrap_member(
                self.a.tenant,
                ActorId(who),
                self.a.site,
                "coordinator",
                &[self.a.site],
            )
            .await;
    }

    async fn people(&self) -> People {
        let at = json!({ "site": self.a.site });
        let staff = &self.a.staff;
        let t = self
            .ok(staff, "/test/scenarios/provider_ready", at.clone())
            .await;
        let f = self
            .ok(staff, "/test/scenarios/family_with_child", at)
            .await;
        let p = People {
            tutor: id(&t["tutor"]),
            child: id(&f["child"]),
            parent: id(&f["parent"]),
            volunteer: self.person(json!(["civic_service", "other"])).await,
        };
        self.reach(self.a.admin).await;
        // The child too: a family's email is its guardians', never the child's.
        for who in [p.tutor, p.child, p.parent] {
            self.reach(who).await;
        }
        self.point(p.parent, "sms", "+15550101").await;
        self.record(p.tutor, ("tutor", "Tom", "active"), json!([]))
            .await;
        self.record(p.child, ("learner", "Cleo", "active"), json!([]))
            .await;
        p
    }

    /// A session of `p` on this day of January, `more` on top.
    async fn session(&self, p: &People, day: u32, more: J) -> Uuid {
        let mut b = json!({ "site_id": self.a.site, "provider_id": p.tutor, "beneficiary_id": p.child, "title": "Maths",
            "starts_at": format!("2027-01-{day:02}T16:00:00Z"), "ends_at": format!("2027-01-{day:02}T17:00:00Z") });
        for (k, v) in more.as_object().unwrap() {
            b[k] = v.clone();
        }
        id(&self.ok(&self.a.staff, "/v1/occurrences", b).await["id"])
    }

    /// `who` takes part in the session, or did (`status`).
    async fn takes_part(&self, session: Uuid, who: Uuid, status: &str) {
        self.takes_part_as("organiser", session, who, status).await;
    }

    async fn takes_part_as(&self, role: &str, session: Uuid, who: Uuid, status: &str) {
        self.db
            .exec(&format!(
                "INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role, status) \
                 VALUES ('{}', '{}', '{session}', '{}', '{who}', '{role}', '{status}')",
                self.a.tenant.0,
                Uuid::now_v7(),
                self.a.site
            ))
            .await;
    }

    /// Cancels the session as `who` and returns what that sent, sorted.
    async fn cancelled_by(&self, who: Uuid, session: Uuid) -> Sent {
        let path = format!("/v1/commands/occurrences/{session}/cancel");
        let why = json!({ "inputs": { "reason": "site_closed" } });
        self.sent_by(who, &path, why).await
    }

    /// Runs this command as `who` and returns what that sent, sorted.
    async fn sent_by(&self, who: Uuid, path: &str, body: J) -> Sent {
        self.settle().await;
        let before = self.s.channels.captured(self.a.tenant).len();
        self.ok(&self.token(who), path, body).await;
        self.settle().await;
        let all = self.s.channels.captured(self.a.tenant);
        let new = all[before..].iter().map(|m| {
            let name = m.template.strip_prefix("message.occurrence.");
            let name = name.unwrap_or(&m.template).to_string();
            (name, m.to, m.channel.clone())
        });
        sorted(new.collect())
    }

    async fn settle(&self) {
        self.s.drain_jobs(self.a.tenant).await.unwrap();
        self.s.dispatch_tenant(self.a.tenant).await.unwrap();
    }

    async fn done(self) {
        let W { db, s, .. } = self;
        drop(s);
        db.drop_db().await;
    }
}

fn address(who: Uuid) -> String {
    format!("{who}@example.test")
}

fn sorted(mut v: Sent) -> Sent {
    v.sort();
    v
}

fn want<const N: usize>(all: [(&str, Uuid, &str); N]) -> Sent {
    sorted(
        all.map(|(m, who, ch)| (m.to_string(), who, ch.to_string()))
            .to_vec(),
    )
}

/// A remote session: the pupil in the app, the family and the tutor by an email each, whoever cancels; never the
/// coordinator, and not the one who cancelled.
#[tokio::test]
async fn a_remote_cancel_writes_to_the_family_and_to_the_tutor_apart() {
    let Some(w) = world().await else { return };
    let p = w.people().await;
    let remote = || json!({ "delivery_mode": "remote" });
    let first = w.session(&p, 8, remote()).await;
    w.takes_part(first, p.volunteer, "active").await;
    let pupil = ("cancelled", p.child, "in_app");
    let family = ("cancelled_family", p.parent, "email");
    let tutor = ("cancelled_provider", p.tutor, "email");
    assert_eq!(
        w.cancelled_by(w.a.admin, first).await,
        want([pupil, family, tutor]),
        "staff cancel a remote session"
    );
    // Neither email shows the other's address, whatever part of the message holds it.
    let all = w.s.channels.captured(w.a.tenant);
    let mails: Vec<_> = all.iter().filter(|m| m.channel == "email").collect();
    for (to, other) in [(p.parent, p.tutor), (p.tutor, p.parent)] {
        let mail = mails.iter().find(|m| m.to == to).unwrap();
        let whole = format!("{mail:?}");
        assert!(whole.contains(&address(to)), "sent to their own address");
        assert!(
            !whole.contains(&address(other)),
            "an email shows another person's address"
        );
    }
    let name = |to: Uuid, which: &str| {
        let mail = mails.iter().find(|m| m.to == to).unwrap();
        mail.params[which].as_str().unwrap_or_default().to_string()
    };
    assert!(
        name(p.parent, "pupil_name").contains("Cleo"),
        "the family reads their child's name"
    );
    assert!(
        name(p.parent, "tutor_name").contains("Tom"),
        "the family reads the tutor's name"
    );
    assert!(
        name(p.tutor, "pupil_name").contains("Cleo"),
        "the tutor reads the pupil's name"
    );
    let second = w.session(&p, 9, remote()).await;
    assert_eq!(
        w.cancelled_by(p.tutor, second).await,
        want([pupil, family, ("cancelled_by_lead", p.parent, "in_app")]),
        "the tutor cancels a remote session"
    );
    w.done().await;
}

/// A pupil with no guardian, an adult, gets the family's email themself; a tutor who is the pupil's guardian too gets the
/// tutor's alone, and the pupil is not written to in their place.
#[tokio::test]
async fn a_remote_cancel_reaches_a_pupil_alone_and_a_tutor_of_their_own_child_once() {
    let Some(w) = world().await else { return };
    let mut p = w.people().await;
    let minor = p.child;
    let adult = Uuid::new_v4();
    w.db.bootstrap_member(w.a.tenant, ActorId(adult), w.a.site, "learner", &[])
        .await;
    w.record(adult, ("learner", "Ada", "active"), json!([]))
        .await;
    w.reach(adult).await;
    w.point(adult, "sms", "+15550102").await;
    p.child = adult;
    let remote = || json!({ "delivery_mode": "remote" });
    let told = [
        ("cancelled", adult, "in_app"),
        ("cancelled_family", adult, "email"),
    ];
    let first = w.session(&p, 8, remote()).await;
    assert_eq!(
        w.cancelled_by(p.tutor, first).await,
        want(told),
        "a pupil without a guardian, the tutor cancels"
    );
    let second = w.session(&p, 9, remote()).await;
    assert_eq!(
        w.cancelled_by(w.a.admin, second).await,
        want([told[0], told[1], ("cancelled_provider", p.tutor, "email")]),
        "a pupil without a guardian, staff cancel"
    );

    // The tutor becomes a guardian of the child, beside the parent, then alone.
    p.child = minor;
    let guard = |who: Uuid, of: &str| {
        format!("UPDATE memberships SET children = '{of}' WHERE actor_id = '{who}'")
    };
    w.db.exec(&guard(p.tutor, &format!("[\"{minor}\"]"))).await;
    let pupil = ("cancelled", minor, "in_app");
    let tutor = ("cancelled_provider", p.tutor, "email");
    let third = w.session(&p, 10, remote()).await;
    assert_eq!(
        w.cancelled_by(w.a.admin, third).await,
        want([pupil, tutor, ("cancelled_family", p.parent, "email")]),
        "a tutor who is a guardian"
    );
    w.db.exec(&guard(p.parent, "[]")).await;
    let last = w.session(&p, 11, remote()).await;
    assert_eq!(
        w.cancelled_by(w.a.admin, last).await,
        want([pupil, tutor]),
        "a tutor who is the one guardian"
    );
    w.done().await;
}

/// A session on site: the pupil, the tutor and the volunteers on civic service who take part in it; the family by SMS
/// when the tutor cancelled.
#[tokio::test]
async fn a_cancel_on_site_tells_the_tutor_and_the_service_volunteers() {
    let Some(w) = world().await else { return };
    let p = w.people().await;
    let teacher = w.person(json!(["teacher"])).await;
    let left = w.person(json!(["civic_service"])).await;
    let elsewhere = w.person(json!(["civic_service"])).await;
    let (first, second) = (
        w.session(&p, 8, json!({})).await,
        w.session(&p, 9, json!({})).await,
    );
    for s in [first, second] {
        w.takes_part(s, p.volunteer, "active").await;
        w.takes_part(s, teacher, "active").await;
        w.takes_part(s, left, "removed").await;
    }
    w.takes_part(second, elsewhere, "active").await;
    let pupil = ("cancelled", p.child, "in_app");
    let tutor = ("cancelled", p.tutor, "in_app");
    let volunteer = ("cancelled_volunteer", p.volunteer, "in_app");
    let tutor_mail_site = ("cancelled_provider_site", p.tutor, "email");
    let volunteer_mail = ("cancelled_volunteer_email", p.volunteer, "email");
    let sent = w.cancelled_by(w.a.admin, first).await;
    // Not even a message held back when it was to be sent.
    let rows = format!("SELECT count(*) FROM deliveries WHERE recipient_id = '{left}'");
    assert_eq!(
        w.db.scalar(&rows).await,
        0,
        "someone taken off the session is told"
    );
    assert_eq!(
        sent,
        want([pupil, tutor, volunteer, tutor_mail_site, volunteer_mail]),
        "staff cancel a session on site"
    );
    let family = ("cancelled", p.parent, "sms");
    let other = ("cancelled_volunteer", elsewhere, "in_app");
    let other_mail = ("cancelled_volunteer_email", elsewhere, "email");
    assert_eq!(
        w.cancelled_by(p.tutor, second).await,
        want([
            pupil,
            family,
            volunteer,
            other,
            volunteer_mail,
            other_mail,
            ("cancelled_by_lead", p.parent, "in_app")
        ]),
        "the tutor cancels a session on site"
    );
    w.done().await;
}

/// A meeting, a field event and a joint session with its children: each its own people, nobody twice.
#[tokio::test]
async fn a_cancel_of_every_other_kind_tells_its_own_people() {
    let Some(w) = world().await else { return };
    let p = w.people().await;
    let pupil = ("cancelled", p.child, "in_app");
    let tutor = ("cancelled", p.tutor, "in_app");
    let volunteer = ("cancelled_volunteer", p.volunteer, "in_app");
    let led = |mut b: J| {
        b["organisers"] = json!([p.volunteer]);
        b
    };
    let meeting = led(json!({ "kind": "meeting", "meeting_type": "collective" }));
    let meeting = w.session(&p, 8, meeting).await;
    assert_eq!(
        w.cancelled_by(w.a.admin, meeting).await,
        want([pupil, tutor, volunteer]),
        "a meeting and its volunteer"
    );
    // A field event's record holds its budget: whoever only takes part may not view it, so is not written to.
    let event = w
        .session(&p, 9, led(json!({ "kind": "field_event" })))
        .await;
    assert_eq!(
        w.cancelled_by(w.a.admin, event).await,
        want([pupil, tutor]),
        "a field event"
    );
    let rows = format!(
        "SELECT count(*) FROM deliveries WHERE recipient_id = '{}' AND state <> 'sent'",
        p.volunteer
    );
    assert_eq!(
        w.db.scalar(&rows).await,
        0,
        "a message nobody may read is written"
    );
    let joint = w.session(&p, 10, json!({ "kind": "joint" })).await;
    w.takes_part(joint, p.volunteer, "active").await;
    let child = w.session(&p, 10, json!({ "parent_id": joint })).await;
    assert_ne!(joint, child);
    assert_eq!(
        w.cancelled_by(w.a.admin, joint).await,
        want([
            pupil,
            tutor,
            volunteer,
            ("cancelled_provider_site", p.tutor, "email"),
            ("cancelled_volunteer_email", p.volunteer, "email"),
        ]),
        "a joint session"
    );
    w.done().await;
}

/// What is no remote tutorial keeps the family's SMS, one per session, when the tutor cancels: a remote meeting, and a
/// joint session, whose own cancel is its children's.
#[tokio::test]
async fn the_family_s_sms_is_for_whatever_is_no_remote_tutorial() {
    let Some(w) = world().await else { return };
    let p = w.people().await;
    let pupil = ("cancelled", p.child, "in_app");
    let tutor = ("cancelled", p.tutor, "in_app");
    let family = ("cancelled", p.parent, "sms");
    let remote = || json!({ "kind": "meeting", "meeting_type": "collective", "delivery_mode": "remote", "organisers": [p.volunteer] });
    let meeting = w.session(&p, 8, remote()).await;
    assert_eq!(
        w.cancelled_by(w.a.admin, meeting).await,
        want([pupil, tutor]),
        "staff cancel a remote meeting"
    );
    let meeting = w.session(&p, 9, remote()).await;
    assert_eq!(
        w.cancelled_by(p.tutor, meeting).await,
        want([pupil, family, ("cancelled_by_lead", p.parent, "in_app")]),
        "the tutor cancels a remote meeting"
    );
    let joint = w.session(&p, 10, json!({ "kind": "joint" })).await;
    w.session(&p, 10, json!({ "parent_id": joint })).await;
    assert_eq!(
        w.cancelled_by(p.tutor, joint).await,
        want([pupil, family, ("cancelled_by_lead", p.parent, "in_app")]),
        "the tutor cancels a joint session"
    );
    w.done().await;
}

/// Whoever cancels hears nothing of it, be they the volunteer, the pupil or the pupil's guardian.
#[tokio::test]
async fn whoever_cancels_is_left_out_whatever_else_they_are() {
    let Some(w) = world().await else { return };
    let p = w.people().await;
    let pupil = ("cancelled", p.child, "in_app");
    let tutor = ("cancelled", p.tutor, "in_app");
    let volunteer = ("cancelled_volunteer", p.volunteer, "in_app");
    let tutor_mail_site = ("cancelled_provider_site", p.tutor, "email");
    let volunteer_mail = ("cancelled_volunteer_email", p.volunteer, "email");
    let family = ("cancelled_family", p.parent, "email");
    let tutor_mail = ("cancelled_provider", p.tutor, "email");
    for who in [p.volunteer, p.child, p.parent] {
        w.coordinates(who).await;
    }
    let remote = || json!({ "delivery_mode": "remote" });
    let mut day = 7;
    for (who, more, told, what) in [
        (
            p.volunteer,
            json!({}),
            want([pupil, tutor, tutor_mail_site]),
            "the volunteer cancels",
        ),
        (
            p.child,
            json!({}),
            want([tutor, volunteer, tutor_mail_site, volunteer_mail]),
            "the pupil cancels on site",
        ),
        (
            p.child,
            remote(),
            want([family, tutor_mail]),
            "the pupil cancels a remote one",
        ),
        (
            p.parent,
            remote(),
            want([pupil, tutor_mail]),
            "the guardian cancels a remote one",
        ),
    ] {
        day += 1;
        let s = w.session(&p, day, more).await;
        w.takes_part(s, p.volunteer, "active").await;
        let sent = w.cancelled_by(who, s).await;
        let to_self = sent.iter().any(|m| m.1 == who && m.2 == "email");
        assert!(!to_self, "an EMAIL to whoever cancelled: {what}");
        assert_eq!(sent, told, "{what}");
    }
    w.done().await;
}

/// Volunteers are told whatever their part in the session, by their live record; the tutor and the pupil, volunteers
/// too, are told as such and once.
#[tokio::test]
async fn a_volunteer_is_told_once_by_their_live_record() {
    let Some(w) = world().await else { return };
    let p = w.people().await;
    let watches = w.person(json!(["civic_service"])).await;
    let attends = w.person(json!(["civic_service"])).await;
    let once = w.person(json!(["teacher"])).await;
    w.record(once, ("staff", "Old", "archived"), json!(["civic_service"]))
        .await;
    for who in [p.tutor, p.child] {
        w.record(who, ("staff", "Too", "active"), json!(["civic_service"]))
            .await;
    }
    let meeting = w
        .session(
            &p,
            8,
            json!({ "kind": "meeting", "meeting_type": "collective", "organisers": [p.tutor] }),
        )
        .await;
    w.takes_part_as("observer", meeting, watches, "active")
        .await;
    w.takes_part_as("beneficiary", meeting, attends, "active")
        .await;
    w.takes_part(meeting, once, "active").await;
    w.takes_part_as("beneficiary", meeting, p.child, "active")
        .await;
    let sent = w.cancelled_by(w.a.admin, meeting).await;
    assert!(
        sent.iter().all(|(_, to, _)| *to != once),
        "someone is a volunteer by an archived record"
    );
    let on_roster = format!(
        "SELECT count(*) FROM participations WHERE occurrence_id = '{meeting}' AND party_id IN ('{}', '{}')",
        p.tutor, p.child
    );
    assert_eq!(w.db.scalar(&on_roster).await, 2, "both are on the roster");
    assert_eq!(
        sent,
        want([
            ("cancelled", p.child, "in_app"),
            ("cancelled", p.tutor, "in_app"),
            ("cancelled_volunteer", watches, "in_app"),
            ("cancelled_volunteer", attends, "in_app"),
        ]),
        "volunteers who watch or attend, a tutor and a pupil who are volunteers"
    );
    w.done().await;
}

/// An ended pair: its people are told once, of the pair, whatever sessions it cancels, by video the family and the tutor by
/// email too; the volunteers of each session on site.
#[tokio::test]
async fn an_ended_pair_is_told_once_whatever_it_cancels() {
    let Some(w) = world().await else { return };
    let p = w.people().await;
    let help = w
        .ok(
            &w.a.staff,
            "/v1/records/service_type",
            json!({ "name": "Homework help" }),
        )
        .await;
    let ended = "message.engagement.ended";
    let both = [(ended, p.child, "in_app"), (ended, p.tutor, "in_app")];
    let emails = [
        ("message.pair.ended_family", p.parent, "email"),
        ("message.pair.ended_provider", p.tutor, "email"),
    ];
    let volunteer = ("cancelled_volunteer", p.volunteer, "in_app");
    for (day, mode, told) in [
        (8, "in_person", want([both[0], both[1], volunteer])),
        (9, "remote", want([both[0], both[1], emails[0], emails[1]])),
    ] {
        let pair = json!({ "site_id": w.a.site, "title": "Maths", "service_type_id": help["id"], "delivery_mode": mode,
            "provider_id": p.tutor, "beneficiary_id": p.child, "starts_on": "2026-09-01" });
        let pair = id(&w.ok(&w.a.staff, "/v1/records/engagement", pair).await["id"]);
        let session = w
            .session(
                &p,
                day,
                json!({ "engagement_id": pair, "delivery_mode": mode }),
            )
            .await;
        w.takes_part(session, p.volunteer, "active").await;
        let path = format!("/v1/records/engagement/{pair}/end_pair");
        let why = json!({ "inputs": { "end_kind": "completed" } });
        let sent = w.sent_by(w.a.admin, &path, why).await;
        let mail = (
            "cancelled_provider_site".to_string(),
            p.tutor,
            "email".to_string(),
        );
        assert!(
            !sent.contains(&mail),
            "an EMAIL for each session of an ended pair"
        );
        assert_eq!(sent, told, "an ended pair, {mode}");
        let gone = format!(
            "SELECT count(*) FROM occurrences WHERE id = '{session}' AND status = 'cancelled'"
        );
        assert_eq!(w.db.scalar(&gone).await, 1, "its session is cancelled");
    }
    w.done().await;
}

/// Who is put on a single session at a school to help is told, without its title: not of a meeting, a session by video,
/// one of a series, one begun or one past, not a pupil, and not whoever puts themself on it.
#[tokio::test]
async fn someone_put_on_a_session_on_site_is_told() {
    let Some(w) = world().await else { return };
    let p = w.people().await;
    let admin = w.a.admin;
    let add = async |session: Uuid, who: Uuid, role: &str| {
        let path = format!("/v1/occurrences/{session}/participants");
        w.sent_by(admin, &path, json!({ "party_id": who, "role": role }))
            .await
    };
    let told = want([
        ("scheduled_at_site", p.volunteer, "in_app"),
        ("joined_roster_email", p.volunteer, "email"),
    ]);
    let single = w.session(&p, 8, json!({})).await;
    assert_eq!(
        add(single, p.volunteer, "organiser").await,
        told,
        "NOT TOLD"
    );
    let mail = w.s.channels.captured(w.a.tenant);
    let mail: Vec<_> = mail.iter().filter(|m| m.to == p.volunteer).collect();
    assert_eq!(mail.len(), 2, "in the app and by email");
    assert!(
        !format!("{mail:?}").contains("Maths"),
        "TELLS THE TITLE: {mail:?}"
    );
    let own = w.session(&p, 9, json!({})).await;
    assert_eq!(
        add(own, admin, "organiser").await,
        [],
        "told of WHAT THEY DID"
    );
    let pupil = w.session(&p, 10, json!({ "kind": "joint" })).await;
    let got = add(pupil, p.child, "beneficiary").await;
    assert_eq!(got, [], "A PUPIL is told they help");
    let video = w
        .session(&p, 11, json!({ "delivery_mode": "remote" }))
        .await;
    assert_eq!(add(video, p.volunteer, "organiser").await, [], "BY VIDEO");
    let meeting = json!({ "kind": "meeting", "meeting_type": "information" });
    let meeting = w.session(&p, 12, meeting).await;
    assert_eq!(
        add(meeting, p.volunteer, "organiser").await,
        [],
        "A MEETING"
    );
    let series = w.session(&p, 13, json!({})).await;
    w.db.exec(&format!(
        "UPDATE occurrences SET series_id = '{}' WHERE id = '{series}'",
        Uuid::now_v7()
    ))
    .await;
    assert_eq!(add(series, p.volunteer, "organiser").await, [], "A SERIES");
    for (day, set, what) in [
        (14, "status = 'in_progress'", "ALREADY BEGUN"),
        (
            15,
            "starts_at = now() - interval '30 days', ends_at = now() - interval '29 days'",
            "ALREADY PAST",
        ),
    ] {
        let s = w.session(&p, day, json!({})).await;
        w.db.exec(&format!("UPDATE occurrences SET {set} WHERE id = '{s}'"))
            .await;
        assert_eq!(add(s, p.volunteer, "organiser").await, [], "{what}");
    }
    w.done().await;
}
