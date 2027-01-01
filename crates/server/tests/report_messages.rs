//! What a session's tutors are told about its report (f-messages-report): two reminders while it is not written, each
//! agency on its own delays, a word once staff validated it, and its coordinators' when it rates the session low. Real database, real HTTP router, controlled clock,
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
    world_of(manifest::tutoring()).await
}

/// The tutoring pack with `from` replaced by `to` in its automations.
fn pack_with(edits: &[(&str, &str)]) -> &'static manifest::Manifest {
    const AUTO: &str = "packs/tutoring/automations.yaml";
    let src = manifest::tutoring_sources();
    let mut text = src
        .files
        .iter()
        .find(|(p, _)| *p == AUTO)
        .unwrap()
        .1
        .to_string();
    for (from, to) in edits {
        assert_eq!(text.matches(from).count(), 1, "{from}");
        text = text.replace(from, to);
    }
    let files = src.files.iter();
    let files = files.map(|(p, t)| (*p, if *p == AUTO { text.as_str() } else { *t }));
    let files = files.collect();
    let m = manifest::Manifest::from_sources(&manifest::Sources { files }).unwrap();
    Box::leak(Box::new(m))
}

async fn world_of(m: &'static manifest::Manifest) -> Option<W> {
    let db = TestDb::new().await?;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let s: Shared = Arc::new(AppState {
        kernel: Arc::new(
            server::edge::widest_rates(m)
                .into_iter()
                .chain([
                    ("messaging.quiet_hours_channels", json!([])),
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
    parent: Uuid,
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
            parent: id(&f["parent"]),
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

    /// `who` rates the session as a whole in their section.
    async fn rate(&self, a: &Agency, s: &Session, who: Uuid, rating: i64) {
        self.section(a, s, who).await;
        self.db
            .exec(&format!(
                "UPDATE report_sections SET rating_overall = {rating} WHERE occurrence_id = '{}' AND author_id = '{who}'",
                s.id
            ))
            .await;
    }

    /// Somebody with a role in the agency, at `at`, and an email address.
    async fn staff(&self, a: &Agency, role: &str, at: Uuid) -> Uuid {
        let who = Uuid::new_v4();
        self.db
            .bootstrap_member(a.tenant, ActorId(who), at, role, &[at])
            .await;
        self.known(a, who, "staff", "Sam").await;
        who
    }

    async fn run(&self, a: &Agency, who: Uuid, section: &str, command: &str, inputs: J) {
        let path = format!("/v1/records/report_section/{section}/{command}");
        let b = Some(json!({ "inputs": inputs }));
        self.ok(&self.token(a, who), "POST", &path, b).await;
    }

    /// The session's tutor opens its report and signs it, handing nothing in.
    async fn sign(&self, a: &Agency, s: &Session) {
        let report = self.open(a, s, s.tutor).await;
        let path = format!("/v1/reports/{report}/sign");
        self.ok(&self.token(a, s.tutor), "POST", &path, None).await;
    }

    /// `who` hands their section in (these agencies ask for no answer).
    async fn hand_in(&self, a: &Agency, s: &Session, who: Uuid) -> String {
        let section = self.filled(a, s, who).await;
        self.run(a, who, &section, "hand_in", json!({})).await;
        section
    }

    /// The section of `who`, its pupils scored.
    async fn filled(&self, a: &Agency, s: &Session, who: Uuid) -> String {
        let section = self.section(a, s, who).await;
        self.db
            .exec(&format!(
                "UPDATE report_scores SET score = 'secure', attitude = 'engaged' WHERE section_id = '{section}'"
            ))
            .await;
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
        let asked = vec![(s.tutor, "email".to_string())];
        assert_eq!(
            w.told(of, "write_now_email"),
            asked,
            "{name}: ASKED BY EMAIL"
        );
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

/// The email that asks for a report waits for the morning, and goes to nobody who handed theirs in meanwhile, nor about a
/// report signed since.
#[tokio::test]
async fn a_report_handed_in_overnight_is_not_asked_for_in_the_morning() {
    let Some(w) = world().await else { return };
    let a = agency(&w.db, &w.s).await;
    for key in ["report.required_on_site", "report.required_by_video"] {
        w.set(&a, key, json!([])).await;
    }
    w.set(&a, "messaging.quiet_hours_channels", json!(["email"]))
        .await;
    // Asked for at 18:00: the first one falls at 23:00, the second at 03:00 of the night after.
    w.set(&a, "report.reminder_first_minutes", json!(300)).await;
    w.set(&a, "report.reminder_second_minutes", json!(1980))
        .await;
    let mails = |what: &str| {
        let told = w.told(&a, what).into_iter();
        let mut to: Vec<Uuid> = told.filter(|(_, c)| c == "email").map(|(p, _)| p).collect();
        to.sort();
        to
    };
    let (kept, handed) = (w.session(&a, 4, false).await, w.session(&a, 4, true).await);
    let (signed, later) = (w.session(&a, 4, true).await, w.session(&a, 4, false).await);
    let closed = w.session(&a, 4, false).await;
    w.at(&a, "2027-01-04T18:00:00Z").await;
    for s in [&kept, &handed, &signed, &later, &closed] {
        w.open(&a, s, s.tutor).await;
    }
    w.at(&a, "2027-01-04T23:01:00Z").await;
    assert!(mails(FIRST).is_empty(), "in the night");
    let queued = w.db.deliveries(a.tenant).await;
    let queued = queued
        .iter()
        .filter(|d| d.channel == "email" && d.state == "pending")
        .count();
    assert_eq!(queued, 7, "every tutor's waits");
    w.hand_in(&a, &handed, handed.tutor).await;
    w.sign(&a, &signed).await;
    w.at(&a, "2027-01-05T08:01:00Z").await;
    let to = mails(FIRST);
    let no_more = [signed.tutor, signed.second];
    assert!(
        !to.iter().any(|p| no_more.contains(p)),
        "a report SIGNED OVERNIGHT is asked for"
    );
    let mut want = vec![kept.tutor, handed.second, later.tutor, closed.tutor];
    want.sort();
    assert_eq!(mails(FIRST), want, "the FIRST, to who still owes one");
    w.at(&a, "2027-01-06T03:01:00Z").await;
    w.hand_in(&a, &later, later.tutor).await;
    w.sign(&a, &closed).await;
    w.at(&a, "2027-01-06T08:01:00Z").await;
    let to = mails(SECOND);
    assert!(!to.contains(&closed.tutor), "SIGNED BEFORE THE SECOND");
    let mut want = vec![kept.tutor, handed.second];
    want.sort();
    assert_eq!(mails(SECOND), want, "the SECOND, to who still owes one");
    w.done().await;
}

/// Nor does the first request, which waits as well when the report opens in the evening.
#[tokio::test]
async fn a_report_written_the_same_night_is_not_asked_for() {
    let Some(w) = world().await else { return };
    let a = agency(&w.db, &w.s).await;
    for key in ["report.required_on_site", "report.required_by_video"] {
        w.set(&a, key, json!([])).await;
    }
    w.set(&a, "messaging.quiet_hours_channels", json!(["email"]))
        .await;
    let (kept, wrote) = (w.session(&a, 4, false).await, w.session(&a, 4, false).await);
    let signed = w.session(&a, 4, false).await;
    w.at(&a, "2027-01-04T23:01:00Z").await;
    assert_eq!(w.told(&a, "write_now_email"), vec![], "in the night");
    w.open(&a, &wrote, wrote.tutor).await;
    w.hand_in(&a, &wrote, wrote.tutor).await;
    w.sign(&a, &signed).await;
    w.at(&a, "2027-01-05T08:01:00Z").await;
    let told = w.told(&a, "write_now_email");
    assert!(
        !told.iter().any(|(p, _)| *p == signed.tutor),
        "SIGNED THE SAME NIGHT"
    );
    assert_eq!(
        told,
        vec![(kept.tutor, "email".to_string())],
        "the first request, to who WROTE NOTHING"
    );
    w.done().await;
}

/// A tutor who turned the report reminders off for themselves is not asked when a session ends, in the app or by email,
/// nor a day later.
#[tokio::test]
async fn a_tutor_who_turned_report_reminders_off_is_not_asked() {
    let Some(w) = world().await else { return };
    let a = agency(&w.db, &w.s).await;
    for key in ["report.required_on_site", "report.required_by_video"] {
        w.set(&a, key, json!([])).await;
    }
    let (asked, off) = (w.session(&a, 4, false).await, w.session(&a, 4, false).await);
    let own = Some(json!({ "actor_id": off.tutor, "report_reminders": false }));
    w.ok(
        &w.token(&a, off.tutor),
        "POST",
        "/v1/records/notification_setting",
        own,
    )
    .await;
    w.at(&a, "2027-01-04T18:00:00Z").await;
    let one = |channel: &str| vec![(asked.tutor, channel.to_string())];
    assert_eq!(w.told(&a, "write_now"), one("in_app"), "THEY TURNED IT OFF");
    assert_eq!(
        w.told(&a, "write_now_email"),
        one("email"),
        "THEY TURNED IT OFF, by email"
    );
    w.at(&a, "2027-01-05T18:01:00Z").await;
    assert_eq!(
        w.told(&a, FIRST),
        both(&[asked.tutor]),
        "THEY TURNED IT OFF, a day later"
    );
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

/// A report that rates its session low is told to the coordinators of its school as soon as it is handed in, before anybody
/// validates it, each agency by its own idea of low, and once however often it is handed in.
#[tokio::test]
async fn a_low_rating_is_told_to_the_schools_coordinators_once() {
    let Some(w) = world().await else { return };
    let (a, b) = (agency(&w.db, &w.s).await, agency(&w.db, &w.s).await);
    w.set(&b, "report.low_rating_max", json!(3)).await;
    let mut told = vec![];
    for x in [&a, &b] {
        w.set(x, "report.required_on_site", json!([])).await;
        let far = Uuid::new_v4();
        w.db.add_org(x.tenant, &[(far, None)]).await;
        let here = w.staff(x, "coordinator", x.site).await;
        w.staff(x, "manager", x.site).await;
        w.staff(x, "coordinator", far).await;
        // The agency's own coordinator has no address: in the app only.
        let mut who = both(&[here]);
        who.push((x.admin, "in_app".to_string()));
        who.sort();
        told.push(who);
    }
    for (day, rating) in [(4, None), (5, Some(4)), (6, Some(3))] {
        for x in [&a, &b] {
            let s = w.session(x, day, false).await;
            w.at(x, &format!("2027-01-{day:02}T18:00:00Z")).await;
            w.open(x, &s, s.tutor).await;
            if let Some(r) = rating {
                w.rate(x, &s, s.tutor, r).await;
            }
            w.hand_in(x, &s, s.tutor).await;
            w.at(x, &format!("2027-01-{day:02}T18:05:00Z")).await;
            let low = rating == Some(3) && x.tenant == b.tenant;
            let want = if low { told[1].clone() } else { vec![] };
            assert_eq!(
                w.told(x, "low_rating"),
                want,
                "ITS OWN idea of low: {rating:?}"
            );
        }
    }
    // At two, the shipped limit.
    let s = w.session(&a, 7, false).await;
    w.at(&a, "2027-01-07T18:00:00Z").await;
    w.open(&a, &s, s.tutor).await;
    w.rate(&a, &s, s.tutor, 2).await;
    w.at(&a, "2027-01-07T18:01:00Z").await;
    assert_eq!(w.told(&a, "low_rating"), vec![], "a draft tells nobody");
    let section = w.hand_in(&a, &s, s.tutor).await;
    w.at(&a, "2027-01-07T18:05:00Z").await;
    assert_eq!(
        w.told(&a, "low_rating"),
        told[0],
        "THE SCHOOL'S coordinators"
    );
    let all = w.s.channels.captured(a.tenant);
    let m = all
        .iter()
        .find(|m| m.template.ends_with("low_rating"))
        .unwrap();
    let link = format!("https://app.example.test#/page.report?id={section}");
    assert_eq!(m.params["link"], json!(link), "{m:?}");
    // Sent back and handed in again, still low: they know.
    let why = json!({ "reason": "incomplete" });
    w.run(&a, a.admin, &section, "send_back", why).await;
    w.run(&a, s.tutor, &section, "hand_in", json!({})).await;
    w.at(&a, "2027-01-07T18:10:00Z").await;
    assert_eq!(w.told(&a, "low_rating"), told[0], "ONCE per report");
    w.done().await;
}

/// A tutor who also coordinates the school is not told of the rating they gave, whoever hands their report in.
#[tokio::test]
async fn whoever_rated_the_session_is_not_told_of_it() {
    let Some(w) = world().await else { return };
    let a = agency(&w.db, &w.s).await;
    w.set(&a, "report.required_on_site", json!([])).await;
    let s = w.session(&a, 4, false).await;
    w.db.bootstrap_member(a.tenant, ActorId(s.tutor), a.site, "coordinator", &[a.site])
        .await;
    w.at(&a, "2027-01-04T18:00:00Z").await;
    w.open(&a, &s, s.tutor).await;
    w.rate(&a, &s, s.tutor, 1).await;
    w.hand_in(&a, &s, s.tutor).await;
    w.at(&a, "2027-01-04T18:05:00Z").await;
    let others = vec![(a.admin, "in_app".to_string())];
    assert_eq!(w.told(&a, "low_rating"), others, "NOT the author");

    let b = agency(&w.db, &w.s).await;
    w.set(&b, "report.required_on_site", json!([])).await;
    w.set(&b, "report.handed_in_by", json!(["coordinator"]))
        .await;
    let by = w.staff(&b, "coordinator", b.site).await;
    let s = w.session(&b, 5, false).await;
    w.db.bootstrap_member(b.tenant, ActorId(s.tutor), b.site, "coordinator", &[b.site])
        .await;
    w.at(&b, "2027-01-05T18:00:00Z").await;
    w.open(&b, &s, s.tutor).await;
    w.rate(&b, &s, s.tutor, 1).await;
    let section = w.filled(&b, &s, s.tutor).await;
    w.run(&b, by, &section, "hand_in_for", json!({})).await;
    w.at(&b, "2027-01-05T18:05:00Z").await;
    let others = vec![(b.admin, "in_app".to_string())];
    assert_eq!(
        w.told(&b, "low_rating"),
        others,
        "NOR when staff hand it in"
    );
    w.done().await;
}

/// Handed in for its author by staff the agency lists, a low report is told as if its author had: to the school's
/// coordinators, but not to the one who handed it in. When the author hands it in later that one is told too, and
/// nobody twice.
#[tokio::test]
async fn a_low_rating_is_told_when_staff_hand_the_report_in() {
    let Some(w) = world().await else { return };
    let a = agency(&w.db, &w.s).await;
    w.set(&a, "report.required_on_site", json!([])).await;
    w.set(&a, "report.handed_in_by", json!(["coordinator"]))
        .await;
    let (by, other) = (
        w.staff(&a, "coordinator", a.site).await,
        w.staff(&a, "coordinator", a.site).await,
    );
    let s = w.session(&a, 4, false).await;
    w.at(&a, "2027-01-04T18:00:00Z").await;
    w.open(&a, &s, s.tutor).await;
    w.rate(&a, &s, s.tutor, 1).await;
    let section = w.filled(&a, &s, s.tutor).await;
    w.run(&a, by, &section, "hand_in_for", json!({})).await;
    w.at(&a, "2027-01-04T18:05:00Z").await;
    let mut want = both(&[other]);
    want.push((a.admin, "in_app".to_string()));
    want.sort();
    let told = w.told(&a, "low_rating");
    assert!(!told.iter().any(|t| t.0 == by), "WHO handed it in is told");
    assert_eq!(told, want, "HANDED IN FOR ITS AUTHOR");
    let why = json!({ "reason": "incomplete" });
    w.run(&a, a.admin, &section, "send_back", why).await;
    w.run(&a, s.tutor, &section, "hand_in", json!({})).await;
    w.at(&a, "2027-01-04T18:10:00Z").await;
    let mut late = want.clone();
    late.extend(both(&[by]));
    late.sort();
    assert_eq!(w.told(&a, "low_rating"), late, "ONCE each");
    // Three people coordinate the site, and two may be written to: whoever hands it in takes no place. Counted, the step
    // is refused, tells nobody and its job is dead.
    w.set(&a, "messaging.recipients_max", json!(2)).await;
    let s = w.session(&a, 5, false).await;
    w.at(&a, "2027-01-05T18:00:00Z").await;
    w.open(&a, &s, s.tutor).await;
    w.rate(&a, &s, s.tutor, 1).await;
    let section = w.filled(&a, &s, s.tutor).await;
    w.run(&a, by, &section, "hand_in_for", json!({})).await;
    w.at(&a, "2027-01-05T18:05:00Z").await;
    late.extend(want);
    late.sort();
    assert_eq!(w.told(&a, "low_rating"), late, "AT THE CAP, without them");
    w.done().await;
}

/// A family reads a validated report without its ratings: neither its history nor a message tells them that one was low,
/// even if a pack writes to them.
#[tokio::test]
async fn nobody_learns_of_a_low_rating_they_may_not_read() {
    let trigger = "{ command_run: { entity: report_section, commands: [hand_in, hand_in_for] } }\n    internal: true";
    let m = pack_with(&[
        (
            trigger,
            "{ state_entered: { entity: report_section, states: [validated] } }\n    internal: true",
        ),
        (
            "          id: tell_coordinators\n          recipients: [",
            "          id: tell_coordinators\n          recipients: [{ guardians_of: beneficiary_id }, ",
        ),
    ]);
    let Some(w) = world_of(m).await else { return };
    let a = agency(&w.db, &w.s).await;
    w.set(&a, "report.required_on_site", json!([])).await;
    let coordinator = w.staff(&a, "coordinator", a.site).await;
    let s = w.session(&a, 4, false).await;
    w.at(&a, "2027-01-04T18:00:00Z").await;
    w.open(&a, &s, s.tutor).await;
    w.rate(&a, &s, s.tutor, 1).await;
    let section = w.hand_in(&a, &s, s.tutor).await;
    w.run(&a, a.admin, &section, "approve", json!({})).await;
    w.at(&a, "2027-01-04T18:05:00Z").await;
    let runs = |j: &J| {
        let all = j["items"].as_array().unwrap().iter();
        let all = all.map(|e| e["action"].as_str().unwrap().to_string());
        all.filter(|x| x.starts_with("automation."))
            .collect::<Vec<_>>()
    };
    // A run from an automation since taken out of the pack: what its condition read is not known any more.
    w.db.exec(&format!(
        "INSERT INTO trail (tenant_id, id, entity, record_id, action, actor_id, subject_id, cause) \
         VALUES ('{0}', gen_random_uuid(), 'report_sections', '{section}', 'automation.retired_warning@v1', \
         '{section}', '{section}', 'automation.retired_warning@v1'), \
         ('{0}', gen_random_uuid(), 'report_sections', '{section}', 'automation.report_validated@v0', \
         '{section}', '{section}', 'automation.report_validated@v0')",
        a.tenant.0
    ))
    .await;
    let path = format!("/v1/history/report_section/{section}");
    let staff = runs_of(&w, &a, a.admin, &path).await;
    assert!(
        runs(&staff).iter().any(|x| x.contains("retired_warning")),
        "staff read the old run: {staff}"
    );
    assert!(
        runs(&staff)
            .iter()
            .any(|x| x.starts_with("automation.report_low_rating")),
        "staff read the run: {staff}"
    );
    let family = runs_of(&w, &a, s.parent, &path).await;
    let seen = runs(&family);
    assert!(
        !seen.iter().any(|x| x.contains("low_rating")),
        "THE FAMILY reads that the rating was low: {seen:?}"
    );
    assert!(
        !seen.iter().any(|x| x.contains("retired_warning")),
        "the family reads the run of a RETIRED automation: {seen:?}"
    );
    assert!(
        !seen.iter().any(|x| x.ends_with("@v0")),
        "the family reads the run of a RETIRED version: {seen:?}"
    );
    assert!(
        seen.iter().any(|x| x.contains("report_validated")),
        "the other runs stay: {family}"
    );
    // The parent may see the report, so the plain rule lets the message through: only the hidden field holds it.
    let got = w.told(&a, "low_rating");
    assert_eq!(got, both(&[coordinator]), "ONLY who may read the rating");
    w.done().await;
}

async fn runs_of(w: &W, a: &Agency, who: Uuid, path: &str) -> J {
    w.ok(&w.token(a, who), "GET", path, None).await
}

/// How many of the messages a list shows are about a low rating.
fn low(j: &J) -> usize {
    let all = j["items"].as_array().unwrap().iter();
    all.filter(|i| i["template"] == json!("message.report.low_rating"))
        .count()
}

/// A parent who coordinates the school is told as its coordinator. Once they are only a parent, their inbox shows the
/// message no more; coordinating another school lets them read the agency's failed messages and email log, not that one.
#[tokio::test]
async fn a_low_rating_leaves_the_lists_of_who_may_no_longer_read_it() {
    let Some(w) = world().await else { return };
    let a = agency(&w.db, &w.s).await;
    w.set(&a, "report.required_on_site", json!([])).await;
    let s = w.session(&a, 4, false).await;
    let parent = ActorId(s.parent);
    w.db.bootstrap_member(a.tenant, parent, a.site, "coordinator", &[a.site])
        .await;
    w.at(&a, "2027-01-04T18:00:00Z").await;
    w.open(&a, &s, s.tutor).await;
    w.rate(&a, &s, s.tutor, 1).await;
    let section = w.hand_in(&a, &s, s.tutor).await;
    w.run(&a, a.admin, &section, "approve", json!({})).await;
    w.at(&a, "2027-01-04T18:05:00Z").await;
    let tok = w.token(&a, s.parent);
    let get = |path: &'static str| w.ok(&tok, "GET", path, None);
    const FAILED: &str = "/v1/messages/failed";
    const LOG: &str = "/v1/settings/connections/email/deliveries";
    assert_eq!(low(&get("/v1/inbox").await), 1, "told as a coordinator");
    // Neither they nor the agency's coordinator has an email address: two mails failed.
    assert_eq!(low(&get(FAILED).await), 2);
    assert_eq!(low(&get(LOG).await), 2);
    w.db.exec(&format!(
        "DELETE FROM memberships WHERE actor_id = '{}' AND role = 'coordinator'",
        s.parent
    ))
    .await;
    let path = format!("/v1/records/report_section/{section}");
    let seen = w.ok(&tok, "GET", &path, None).await;
    assert_eq!(seen["rating_overall"], J::Null, "they may read the report");
    assert_eq!(low(&get("/v1/inbox").await), 0, "THE INBOX tells a rating");
    let far = Uuid::new_v4();
    w.db.add_org(a.tenant, &[(far, None)]).await;
    w.db.bootstrap_member(a.tenant, parent, far, "coordinator", &[far])
        .await;
    assert_eq!(low(&get(FAILED).await), 0, "THE FAILED LIST tells a rating");
    assert_eq!(low(&get(LOG).await), 0, "THE EMAIL LOG tells a rating");
    w.done().await;
}

/// A message nobody got does not count as told: switched on again, the next low hand-in tells the coordinators.
#[tokio::test]
async fn a_low_rating_that_reached_nobody_is_told_at_the_next_hand_in() {
    let Some(w) = world().await else { return };
    let a = agency(&w.db, &w.s).await;
    w.set(&a, "report.required_on_site", json!([])).await;
    let off = json!(["message.report.low_rating"]);
    w.set(&a, "messaging.off", off).await;
    let s = w.session(&a, 4, false).await;
    w.at(&a, "2027-01-04T18:00:00Z").await;
    w.open(&a, &s, s.tutor).await;
    w.rate(&a, &s, s.tutor, 1).await;
    let section = w.hand_in(&a, &s, s.tutor).await;
    w.at(&a, "2027-01-04T18:05:00Z").await;
    assert_eq!(w.told(&a, "low_rating"), vec![], "switched off");
    w.set(&a, "messaging.off", json!([])).await;
    let why = json!({ "reason": "incomplete" });
    w.run(&a, a.admin, &section, "send_back", why).await;
    w.run(&a, s.tutor, &section, "hand_in", json!({})).await;
    w.at(&a, "2027-01-04T18:10:00Z").await;
    let want = vec![(a.admin, "in_app".to_string())];
    assert_eq!(w.told(&a, "low_rating"), want, "NOBODY was told before");
    w.done().await;
}

/// The site's coordinators have a copy of both reminders once their agency asks, of a report nobody has handed in; staff
/// of another site never.
#[tokio::test]
async fn coordinators_have_a_copy_of_the_reminders_once_the_agency_asks() {
    let Some(w) = world().await else { return };
    let a = agency(&w.db, &w.s).await;
    w.set(&a, "report.required_on_site", json!([])).await;
    let at_site = w.staff(&a, "coordinator", a.site).await;
    let missing = w.session(&a, 4, false).await;
    let written = w.session(&a, 5, false).await;
    w.at(&a, "2027-01-04T18:00:00Z").await;
    w.at(&a, "2027-01-05T18:01:00Z").await;
    let copies = |name: &str| -> Vec<(Uuid, String)> {
        let all = w.told(&a, name);
        let to_them = all.into_iter().filter(|(who, _)| *who == at_site);
        to_them.collect()
    };
    let (first, second) = ("staff_reminder_first", "staff_reminder_second");
    assert_eq!(
        copies(first),
        [],
        "a missing REPORT copied to staff unasked"
    );
    let on = json!({ "message.report.staff_reminder_first": { "email": "email" },
        "message.report.staff_reminder_second": { "email": "email" } });
    w.set(&a, "messaging.channels", on).await;
    w.open(&a, &written, written.tutor).await;
    w.hand_in(&a, &written, written.tutor).await;
    w.at(&a, "2027-01-06T18:01:00Z").await;
    assert_eq!(copies(first), [], "a copy about a report HANDED IN");
    w.at(&a, "2027-01-08T18:01:00Z").await;
    let one = vec![(at_site, "email".to_string())];
    assert_eq!(copies(second), one, "the copy of a report still missing");
    assert_eq!(w.told(&a, SECOND), both(&[missing.tutor]), "the tutor too");
    w.at(&a, "2027-01-20T18:01:00Z").await;
    assert_eq!(copies(second), one, "ONE copy, for the one missing");
    w.done().await;
}
