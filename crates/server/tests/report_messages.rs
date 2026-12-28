//! What a session's tutors are told about its report (f-messages-report): two reminders while it is not written, each
//! agency on its own delays, and a word once staff validated it. Real database, real HTTP router, controlled clock,
//! captured channels.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::{ContactPoint, TestDb};
use kernel_api::{ActorId, Clock, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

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
    Some(W { db, s })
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

/// A session on site, its tutor, a second tutor when it has one, and the pupil.
struct Session {
    id: Uuid,
    tutor: Uuid,
    second: Uuid,
    child: Uuid,
}

const FIRST: &str = "reminder_first";
const SECOND: &str = "reminder_second";

impl W {
    async fn ok(&self, tok: &str, method: &str, path: &str, body: Option<J>) -> J {
        let (st, j) = send(&self.s, method, path, tok, body).await;
        assert!((200..300).contains(&st), "{method} {path}: {st} {j}");
        j
    }

    fn token(&self, a: &Agency, who: Uuid) -> String {
        let days = 86400 * 60;
        self.s.auth.issue(a.tenant, ActorId(who), days).unwrap()
    }

    async fn set(&self, a: &Agency, key: &str, value: J) {
        let ctx = RequestCtx::user(a.tenant, ActorId(a.admin));
        let k = &self.s.kernel;
        k.set_tenant_setting(&ctx, key, value).await.unwrap();
    }

    /// Sets the agency's clock and runs what is due; nothing dies.
    async fn at(&self, a: &Agency, now: &str) {
        let set = Some(json!({ "set": now }));
        self.ok(&a.staff, "POST", "/test/clock", set).await;
        let j = self
            .ok(&a.staff, "POST", "/test/timers/run", Some(json!({})))
            .await;
        assert_eq!(j["jobs"]["dead"], json!(0), "{j}");
        self.s.dispatch_tenant(a.tenant).await.unwrap();
    }

    /// Somebody with a record named `name` and an email address.
    async fn known(&self, a: &Agency, who: Uuid, kind: &str, name: &str) {
        self.db
            .exec(&format!(
                "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, status, actor_id) \
                 VALUES ('{}', '{}', '{}', '{name}', 'Test', '{kind}', 'active', '{who}')",
                a.tenant.0,
                Uuid::now_v7(),
                a.site
            ))
            .await;
        let mail = format!("{who}@example.test");
        let point = ContactPoint::verified(who, "email", &mail, &["session_updates"]);
        self.db.add_contact_point(a.tenant, point).await;
    }

    async fn tutor(&self, a: &Agency) -> Uuid {
        let at = Some(json!({ "site": a.site }));
        let t = self
            .ok(&a.staff, "POST", "/test/scenarios/provider_ready", at)
            .await;
        let who = id(&t["tutor"]);
        self.known(a, who, "tutor", "Tom").await;
        who
    }

    /// A session on site on this day of January, from 16:00 to 17:00 UTC, that everybody came to; `second` adds a tutor.
    async fn session(&self, a: &Agency, day: u32, second: bool) -> Session {
        let s = self.unsettled(a, day, second).await;
        self.present(&s).await;
        s
    }

    /// Everybody on the roster came.
    async fn present(&self, s: &Session) {
        self.db
            .exec(&format!(
                "UPDATE participations SET attendance = 'present' WHERE occurrence_id = '{}'",
                s.id
            ))
            .await;
    }

    /// The same, before anybody said who came.
    async fn unsettled(&self, a: &Agency, day: u32, second: bool) -> Session {
        let tutor = self.tutor(a).await;
        let at = Some(json!({ "site": a.site }));
        let f = self
            .ok(&a.staff, "POST", "/test/scenarios/family_with_child", at)
            .await;
        let child = id(&f["child"]);
        self.known(a, child, "learner", "Cleo").await;
        let b = json!({ "site_id": a.site, "provider_id": tutor, "beneficiary_id": child, "title": "Maths",
            "delivery_mode": "in_person", "starts_at": format!("2027-01-{day:02}T16:00:00Z"),
            "ends_at": format!("2027-01-{day:02}T17:00:00Z") });
        let j = self.ok(&a.staff, "POST", "/v1/occurrences", Some(b)).await;
        let mut s = Session {
            id: id(&j["id"]),
            tutor,
            second: Uuid::nil(),
            child,
        };
        let mut people = vec![(tutor, "provider"), (child, "beneficiary")];
        if second {
            s.second = self.tutor(a).await;
            people.push((s.second, "provider"));
        }
        for (who, role) in people {
            self.db
                .exec(&format!(
                    "INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role) \
                     VALUES ('{}', '{}', '{}', '{}', '{who}', '{role}')",
                    a.tenant.0,
                    Uuid::now_v7(),
                    s.id,
                    a.site
                ))
                .await;
        }
        s
    }

    /// The session's report, its sections opened by `who`.
    async fn open(&self, a: &Agency, s: &Session, who: Uuid) -> Uuid {
        let tok = self.token(a, who);
        let path = format!("/v1/occurrences/{}/report", s.id);
        let report = id(&self.ok(&tok, "GET", &path, None).await["id"]);
        let path = format!("/v1/reports/{report}/sections");
        self.ok(&tok, "POST", &path, None).await;
        report
    }

    async fn section(&self, a: &Agency, s: &Session, who: Uuid) -> String {
        let path = format!(
            "/v1/records/report_section?f.occurrence_id={}&limit=50",
            s.id
        );
        let j = self.ok(&a.staff, "GET", &path, None).await;
        let rows = j["items"].as_array().unwrap();
        let row = rows.iter().find(|r| r["author_id"] == json!(who)).unwrap();
        row["id"].as_str().unwrap().to_string()
    }

    async fn run(&self, a: &Agency, who: Uuid, section: &str, command: &str, inputs: J) {
        let path = format!("/v1/records/report_section/{section}/{command}");
        let b = Some(json!({ "inputs": inputs }));
        self.ok(&self.token(a, who), "POST", &path, b).await;
    }

    /// `who` hands their section in (these agencies ask for no answer).
    async fn hand_in(&self, a: &Agency, s: &Session, who: Uuid) -> String {
        let section = self.section(a, s, who).await;
        self.db
            .exec(&format!(
                "UPDATE report_scores SET score = 'secure', attitude = 'engaged' WHERE section_id = '{section}'"
            ))
            .await;
        self.run(a, who, &section, "hand_in", json!({})).await;
        section
    }

    /// Who got the report message `name`, on which channels, sorted.
    fn told(&self, a: &Agency, name: &str) -> Vec<(Uuid, String)> {
        let key = format!("message.report.{name}");
        let all = self.s.channels.captured(a.tenant);
        let ours = all.iter().filter(|m| m.template == key);
        let mut v: Vec<_> = ours.map(|m| (m.to, m.channel.clone())).collect();
        v.sort();
        v
    }

    async fn done(self) {
        let W { db, s } = self;
        drop(s);
        db.drop_db().await;
    }
}

/// Each of them, in the app and by email.
fn both(who: &[Uuid]) -> Vec<(Uuid, String)> {
    let two = |p: &Uuid| [(*p, "email".to_string()), (*p, "in_app".to_string())];
    let mut v: Vec<_> = who.iter().flat_map(two).collect();
    v.sort();
    v
}

/// The tutor who wrote nothing is asked twice, whether or not they ever opened the report, each agency on its delays.
#[tokio::test]
async fn a_report_not_written_is_asked_for_twice_on_the_agencys_delays() {
    let Some(w) = world().await else { return };
    let (a, b) = (agency(&w.db, &w.s).await, agency(&w.db, &w.s).await);
    w.set(&b, "report.reminder_first_minutes", json!(120)).await;
    w.set(&b, "report.reminder_second_minutes", json!(300))
        .await;
    let (ours, theirs) = (w.session(&a, 4, false).await, w.session(&b, 4, false).await);
    for of in [&a, &b] {
        w.at(of, "2027-01-04T18:00:00Z").await;
    }
    // The hours after it is asked for (18:00) at which the first and the second one go: a day and four, by default.
    for (of, s, before_first, first, second, name) in [
        (
            &a,
            &ours,
            "05T17:59",
            "05T18:01",
            "08T18:01",
            "THE DEFAULT delays",
        ),
        (
            &b,
            &theirs,
            "04T19:59",
            "04T20:01",
            "04T23:01",
            "ITS OWN delays",
        ),
    ] {
        w.at(of, &format!("2027-01-{before_first}:00Z")).await;
        assert_eq!(w.told(of, FIRST), vec![], "{name}: too early");
        w.at(of, &format!("2027-01-{first}:00Z")).await;
        assert_eq!(w.told(of, FIRST), both(&[s.tutor]), "{name}: the first");
        assert_eq!(w.told(of, SECOND), vec![], "{name}: the second waits");
        w.at(of, &format!("2027-01-{second}:00Z")).await;
        assert_eq!(w.told(of, SECOND), both(&[s.tutor]), "{name}: the second");
        w.at(of, "2027-01-30T12:00:00Z").await;
        assert_eq!(w.told(of, FIRST), both(&[s.tutor]), "{name}: once");
        assert_eq!(w.told(of, SECOND), both(&[s.tutor]), "{name}: twice in all");
    }
    let all = w.s.channels.captured(a.tenant);
    let m = all.iter().find(|m| m.template.ends_with(FIRST)).unwrap();
    assert_eq!(m.params["title"], json!("Maths"));
    let pupil = m.params["pupil_name"].as_str().unwrap();
    assert!(pupil.contains("Cleo"), "{m:?}");
    w.done().await;
}

/// A session said to have taken place days later is asked for from then, not from its end.
#[tokio::test]
async fn a_session_settled_late_is_asked_for_from_then() {
    let Some(w) = world().await else { return };
    let a = agency(&w.db, &w.s).await;
    let s = w.unsettled(&a, 4, false).await;
    w.at(&a, "2027-01-10T09:00:00Z").await;
    assert_eq!(w.told(&a, FIRST), vec![], "nobody said it took place");
    assert_eq!(w.told(&a, SECOND), vec![], "NOR ASKED AGAIN before that");
    let path = format!(
        "/v1/records/participation?f.occurrence_id={}&limit=10",
        s.id
    );
    let j = w.ok(&a.staff, "GET", &path, None).await;
    for p in j["items"].as_array().unwrap() {
        let b = json!({ "attendance": "present", "version": p["version"] });
        let path = format!("/v1/records/participation/{}", p["id"].as_str().unwrap());
        w.ok(&a.staff, "PATCH", &path, Some(b)).await;
    }
    w.at(&a, "2027-01-10T10:00:00Z").await;
    w.at(&a, "2027-01-11T08:59:00Z").await;
    assert_eq!(w.told(&a, FIRST), vec![], "a day has not passed");
    w.at(&a, "2027-01-11T10:01:00Z").await;
    assert_eq!(
        w.told(&a, FIRST),
        both(&[s.tutor]),
        "SETTLED LATE: the first"
    );
    w.at(&a, "2027-01-14T10:01:00Z").await;
    assert_eq!(
        w.told(&a, SECOND),
        both(&[s.tutor]),
        "SETTLED LATE: the second"
    );
    w.done().await;
}

/// Two tutors write a report each: one who handed theirs in is left alone, the other is still asked; and the session's
/// history shows the pupil's family the same runs whoever wrote what.
#[tokio::test]
async fn only_who_has_not_handed_theirs_in_is_asked() {
    let Some(w) = world().await else { return };
    let a = agency(&w.db, &w.s).await;
    for key in ["report.required_on_site", "report.required_by_video"] {
        w.set(&a, key, json!([])).await;
    }
    let pair = w.session(&a, 4, true).await;
    let handed = w.session(&a, 4, false).await;
    let deleted = w.session(&a, 4, false).await;
    let signed = w.session(&a, 4, true).await;
    let returned = w.session(&a, 4, false).await;
    let later = w.session(&a, 4, false).await;
    let validated = w.session(&a, 4, false).await;
    let idle = w.session(&a, 4, true).await;
    let removed = w.session(&a, 4, true).await;
    w.db.exec(&format!(
        "UPDATE participations SET status = 'removed' WHERE party_id = '{}'",
        removed.second
    ))
    .await;
    w.at(&a, "2027-01-04T18:00:00Z").await;
    for s in [&pair, &handed, &deleted, &signed, &returned, &validated] {
        w.open(&a, s, s.tutor).await;
    }
    w.hand_in(&a, &pair, pair.second).await;
    w.hand_in(&a, &handed, handed.tutor).await;
    let section = w.section(&a, &deleted, deleted.tutor).await;
    w.run(&a, a.admin, &section, "discard", json!({})).await;
    let report = w.open(&a, &signed, signed.tutor).await;
    let path = format!("/v1/reports/{report}/sign");
    w.ok(&w.token(&a, signed.tutor), "POST", &path, None).await;
    let section = w.hand_in(&a, &returned, returned.tutor).await;
    let section_v = w.hand_in(&a, &validated, validated.tutor).await;
    w.run(&a, a.admin, &section_v, "approve", json!({})).await;
    let why = json!({ "reason": "incomplete" });
    w.run(&a, a.admin, &section, "send_back", why).await;
    w.at(&a, "2027-01-05T18:01:00Z").await;
    let told = w.told(&a, FIRST);
    let frozen = [signed.tutor, signed.second];
    assert!(
        !told.iter().any(|(p, _)| frozen.contains(p)),
        "SIGNED: nobody can write in it any more"
    );
    let wrote = [pair.second, handed.tutor, deleted.tutor];
    assert!(
        !told.iter().any(|(p, _)| wrote.contains(p)),
        "LEFT OUT once handed in or deleted"
    );
    assert!(
        !told.iter().any(|(p, _)| *p == validated.tutor),
        "VALIDATED already"
    );
    // Not even a refused message: nothing is queued for them.
    let queued = w.db.deliveries(a.tenant).await;
    assert!(
        !queued.iter().any(|d| d.recipient == removed.second),
        "NO LONGER a tutor of the session"
    );
    let to_second = told.iter().filter(|(p, _)| *p == idle.second);
    assert_eq!(to_second.count(), 2, "THE SECOND TUTOR is asked too");
    assert_eq!(
        told,
        both(&[
            pair.tutor,
            returned.tutor,
            later.tutor,
            idle.tutor,
            idle.second,
            removed.tutor
        ]),
        "the others, and one sent back is asked for again"
    );
    // Handed in between the two: the second is for the others.
    w.open(&a, &later, later.tutor).await;
    w.hand_in(&a, &later, later.tutor).await;
    w.at(&a, "2027-01-08T18:01:00Z").await;
    assert_eq!(
        w.told(&a, SECOND),
        both(&[
            pair.tutor,
            returned.tutor,
            idle.tutor,
            idle.second,
            removed.tutor
        ]),
        "NOT ASKED AGAIN once written"
    );
    // What the pupil reads in the history of a session tells nothing of its report.
    let mut seen = vec![];
    for s in [&handed, &returned] {
        let path = format!("/v1/history/occurrence/{}", s.id);
        let j = w.ok(&w.token(&a, s.child), "GET", &path, None).await;
        let rows = j["items"].as_array().or(j["entries"].as_array()).unwrap();
        let runs = rows.iter().filter_map(|r| r["action"].as_str());
        let mut runs: Vec<String> = runs.map(String::from).collect();
        runs.retain(|r| r.contains("report_reminder"));
        assert_eq!(runs.len(), 2, "{j}");
        seen.push(runs);
    }
    assert_eq!(seen[0], seen[1], "THE HISTORY tells who was late");
    w.done().await;
}

/// No report is asked for where none is due: a cancelled or an archived session, one whose report is out of sight, a
/// kind that has none; and an agency that turned the message off sends none.
#[tokio::test]
async fn nothing_is_asked_where_no_report_is_due() {
    let Some(w) = world().await else { return };
    let (a, off) = (agency(&w.db, &w.s).await, agency(&w.db, &w.s).await);
    w.set(
        &off,
        "messaging.off",
        json!(["message.report.reminder_first"]),
    )
    .await;
    let asked = w.session(&a, 4, false).await;
    let silent = w.session(&off, 4, false).await;
    let others = [
        ("cancelled", "status = 'cancelled'"),
        ("archived", "status = 'archived'"),
        ("out of sight", "report_state = 'withheld'"),
        ("none", "has_report = NULL, report_asked_at = NULL"),
    ];
    let mut left = vec![];
    for _ in &others {
        left.push(w.session(&a, 4, false).await);
    }
    for of in [&a, &off] {
        w.at(of, "2027-01-04T18:00:00Z").await;
    }
    for (s, (_, set)) in left.iter().zip(others) {
        w.db.exec(&format!(
            "UPDATE occurrences SET {set} WHERE id = '{}'",
            s.id
        ))
        .await;
    }
    w.at(&a, "2027-01-05T18:01:00Z").await;
    let told = w.told(&a, FIRST);
    for (s, (what, _)) in left.iter().zip(others) {
        assert!(
            !told.iter().any(|(p, _)| *p == s.tutor),
            "ASKED FOR: {what}"
        );
    }
    assert_eq!(told, both(&[asked.tutor]), "the one that is due");
    w.at(&a, "2027-01-08T18:01:00Z").await;
    let again = w.told(&a, SECOND);
    for (s, (what, _)) in left.iter().zip(others) {
        assert!(
            !again.iter().any(|(p, _)| *p == s.tutor),
            "ASKED AGAIN FOR: {what}"
        );
    }
    assert_eq!(again, both(&[asked.tutor]), "the one that is due, again");
    w.at(&off, "2027-01-08T18:01:00Z").await;
    assert_eq!(w.told(&off, FIRST), vec![], "TURNED OFF");
    assert_eq!(
        w.told(&off, SECOND),
        both(&[silent.tutor]),
        "the other goes"
    );
    w.done().await;
}

/// Whoever wrote a section is told when staff validate it, each time, and nobody else is; handing in tells nobody.
#[tokio::test]
async fn an_author_is_told_their_report_is_validated() {
    let Some(w) = world().await else { return };
    let a = agency(&w.db, &w.s).await;
    w.set(&a, "report.required_on_site", json!([])).await;
    let s = w.session(&a, 4, true).await;
    w.at(&a, "2027-01-04T18:00:00Z").await;
    w.open(&a, &s, s.tutor).await;
    let section = w.hand_in(&a, &s, s.second).await;
    w.hand_in(&a, &s, s.tutor).await;
    w.at(&a, "2027-01-04T18:05:00Z").await;
    assert_eq!(w.told(&a, "validated"), vec![], "not when handed in");
    w.run(&a, a.admin, &section, "approve", json!({})).await;
    w.at(&a, "2027-01-04T18:10:00Z").await;
    assert_eq!(w.told(&a, "validated"), both(&[s.second]), "ITS AUTHOR");
    let all = w.s.channels.captured(a.tenant);
    let m = all
        .iter()
        .find(|m| m.template.ends_with("validated"))
        .unwrap();
    assert_eq!(m.params["title"], json!("Maths"), "{m:?}");
    // Reopened, corrected and validated again: told again.
    let detail = json!({ "detail": "Wrong subject" });
    w.run(&a, a.admin, &section, "reopen", detail).await;
    w.run(&a, s.second, &section, "hand_in", json!({})).await;
    w.run(&a, a.admin, &section, "approve", json!({})).await;
    w.at(&a, "2027-01-04T18:20:00Z").await;
    let twice = [both(&[s.second]), both(&[s.second])].concat();
    assert_eq!(w.told(&a, "validated").len(), twice.len(), "each time");
    w.done().await;
}
