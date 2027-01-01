//! Who is on a session (k-session-roster-edit): people are added and taken off while it is planned, under way or over;
//! its tutor may do either only where their agency lets them; "this and following" only adds. Real database, real
//! HTTP router, controlled clock. Also who and what a series of meetings gives each of its sessions (k-collective-plan).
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
    staff_id: Uuid,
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
    let staff_id = staff;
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
        staff_id,
    }
}

async fn send(s: &Shared, method: &str, path: &str, tok: &str, body: Option<J>) -> (u16, J) {
    send_for(s, method, path, tok, None, body).await
}

/// `send`, acting for `subject` when one is given (the `x-acting-for` header).
async fn send_for(
    s: &Shared,
    method: &str,
    path: &str,
    tok: &str,
    subject: Option<Uuid>,
    body: Option<J>,
) -> (u16, J) {
    let mut req = Request::builder().method(method).uri(path);
    if let Some(subject) = subject {
        req = req.header("x-acting-for", subject.to_string());
    }
    let req = req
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

    /// Adds or takes off (`path` is `participants` or `participants/remove`) as `tok`.
    async fn roster(&self, tok: &str, session: &J, path: &str, body: J) -> (u16, J) {
        let path = format!("/v1/occurrences/{}/{path}", session.as_str().unwrap());
        send(&self.s, "POST", &path, tok, Some(body)).await
    }

    async fn add(&self, tok: &str, session: &J, who: Uuid, role: &str) -> (u16, J) {
        let b = json!({ "party_id": who, "role": role });
        self.roster(tok, session, "participants", b).await
    }

    async fn remove(&self, tok: &str, session: &J, who: Uuid) -> (u16, J) {
        let b = json!({ "party_id": who });
        self.roster(tok, session, "participants/remove", b).await
    }

    /// `add`, sent acting for `subject`.
    async fn add_for(&self, tok: &str, subject: Uuid, o: &J, who: Uuid, role: &str) -> u16 {
        let path = format!("/v1/occurrences/{}/participants", o.as_str().unwrap());
        let b = json!({ "party_id": who, "role": role });
        let sent = send_for(&self.s, "POST", &path, tok, Some(subject), Some(b));
        sent.await.0
    }

    /// `remove`, sent acting for `subject`.
    async fn remove_for(&self, tok: &str, subject: Uuid, o: &J, who: Uuid) -> u16 {
        let path = format!(
            "/v1/occurrences/{}/participants/remove",
            o.as_str().unwrap()
        );
        let b = json!({ "party_id": who });
        let sent = send_for(&self.s, "POST", &path, tok, Some(subject), Some(b));
        sent.await.0
    }

    /// Makes `who` the guardian of a child of the school too: the child.
    async fn child_of(&self, a: &Agency, who: Uuid) -> Uuid {
        let (_, child) = self.people(a).await;
        self.db
            .add_guardian(a.tenant, ActorId(who), a.site, &[child])
            .await;
        child
    }

    /// The people on the session's roster, as staff list it.
    async fn on(&self, a: &Agency, session: &J) -> Vec<Uuid> {
        let path = format!(
            "/v1/records/participation?f.occurrence_id={}&f.status=active&limit=100",
            session.as_str().unwrap()
        );
        let j = self.ok(a, "GET", &path, None).await;
        let rows = j["items"].as_array().unwrap();
        rows.iter().map(|r| id(&r["party_id"])).collect()
    }

    async fn state(&self, a: &Agency, session: &J) -> J {
        let path = format!("/v1/records/occurrence/{}", session.as_str().unwrap());
        self.ok(a, "GET", &path, None).await
    }

    fn token(&self, a: &Agency, who: Uuid) -> String {
        self.s
            .auth
            .issue(a.tenant, ActorId(who), 86400 * 60)
            .unwrap()
    }

    /// `tutor` delivers an active pair with a pupil of the school: the pupil.
    async fn pupil_of(&self, a: &Agency, tutor: Uuid) -> Uuid {
        let (_, child) = self.people(a).await;
        let (tenant, site) = (a.tenant.0, a.site);
        self.db
            .exec(&format!(
                "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, delivery_mode, provider_id,
                   beneficiary_id, starts_on, commitment_ends_on, status)
                 VALUES ('{tenant}', '{}', '{site}', 'Pair', '{}', 'in_person', '{tutor}', '{child}', '2027-01-01',
                   '2027-06-30', 'active')",
                Uuid::now_v7(),
                Uuid::now_v7()
            ))
            .await;
        self.db
            .exec(&format!(
                "INSERT INTO learners (tenant_id, id, site_id, first_name, last_name, level, status, person_id)
                 VALUES ('{tenant}', '{}', '{site}', 'Ada', 'Low', 'primary', 'active', '{child}')",
                Uuid::now_v7()
            ))
            .await;
        child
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

/// Staff change a roster while the session is planned, under way and over, never once it is cancelled. Someone taken
/// off keeps their row, no longer counts, reads it no more, and is put back on the same row.
#[tokio::test]
async fn staff_change_a_roster_until_the_session_is_cancelled() {
    let Some(w) = world().await else { return };
    let staff = w.a.staff.clone();
    let b = w.body(&w.a, "2027-01-04T16:00:00Z", json!({})).await;
    let (tutor, child) = (id(&b["provider_id"]), id(&b["beneficiary_id"]));
    let (_, o) = w.create(&w.a, b).await;
    let o = o["id"].clone();
    let (_, pupil) = w.people(&w.a).await;
    for (clock, state) in [
        ("2027-01-04T10:00:00Z", "planned"),
        ("2027-01-04T16:10:00Z", "in_progress"),
        ("2027-01-05T10:00:00Z", "missed"),
    ] {
        w.clock(&w.a, clock).await;
        assert_eq!(w.state(&w.a, &o).await["status"], json!(state));
        let (st, j) = w.add(&staff, &o, pupil, "beneficiary").await;
        assert_eq!((st, &j["status"]), (201, &json!("active")), "{state}: {j}");
        let again = w.add(&staff, &o, pupil, "beneficiary").await;
        assert_eq!(code(&again), (409, "record.duplicate"), "added twice");
        assert_eq!(w.on(&w.a, &o).await, [pupil]);
        assert_eq!(w.state(&w.a, &o).await["expected_count"], json!(3));
        // A preview takes nobody off.
        let who = json!({ "party_id": pupil });
        let (st, p) = w
            .roster(&staff, &o, "participants/remove?dry_run=true", who)
            .await;
        assert_eq!((st, &p["dry_run"]), (200, &json!(true)), "{p}");
        assert_eq!(w.on(&w.a, &o).await, [pupil], "a preview took someone off");
        // Neither command runs on the generic route, each tried in the state it starts from.
        let outside = |run: &str| {
            let path = format!(
                "/v1/commands/participations/{}/{run}",
                j["id"].as_str().unwrap()
            );
            let (w, staff) = (&w, &staff);
            async move {
                let (st, _) = send(&w.s, "POST", &path, staff, Some(json!({}))).await;
                (400..500).contains(&st)
            }
        };
        assert!(outside("take_off").await, "remove runs outside its module");
        let (st, r) = w.remove(&staff, &o, pupil).await;
        assert_eq!((st, &r["status"]), (200, &json!("removed")), "{state}: {r}");
        assert_eq!(r["id"], j["id"], "one row per person and session");
        assert_eq!(w.on(&w.a, &o).await, [] as [Uuid; 0]);
        assert_eq!(
            w.state(&w.a, &o).await["expected_count"],
            json!(2),
            "someone taken off is still expected"
        );
        assert_eq!(w.remove(&staff, &o, pupil).await.0, 404, "taken off twice");
        let path = format!("/v1/records/participation/{}", j["id"].as_str().unwrap());
        assert!(
            outside("put_back").await,
            "put_back runs outside its module"
        );
        let (st, _) = send(&w.s, "GET", &path, &w.token(&w.a, pupil), None).await;
        assert_eq!(st, 404, "someone taken off still reads their row");
    }
    // The two people it is planned for stay.
    for who in [tutor, child] {
        let _ = w.add(&staff, &o, who, "beneficiary").await;
        assert_eq!(
            code(&w.remove(&staff, &o, who).await),
            (409, "occurrence.participant_fixed"),
            "a session lost the people it is for"
        );
    }
    // Nor its substitute, once one is named.
    w.db.exec(&format!(
        "UPDATE occurrences SET substitute_id = '{pupil}' WHERE id = '{}'",
        o.as_str().unwrap()
    ))
    .await;
    assert_eq!(w.add(&staff, &o, pupil, "beneficiary").await.0, 201);
    assert_eq!(
        code(&w.remove(&staff, &o, pupil).await),
        (409, "occurrence.participant_fixed"),
        "a session lost its substitute"
    );
    // Another school's staff and another agency: the session does not exist.
    assert_eq!(w.remove(&w.b.staff, &o, pupil).await.0, 404);
    // Cancelled: the roster is what it was.
    let b = w.body(&w.a, "2027-01-08T16:00:00Z", json!({})).await;
    let (_, c) = w.create(&w.a, b).await;
    let c = c["id"].clone();
    assert_eq!(w.add(&staff, &c, pupil, "beneficiary").await.0, 201);
    let cancel = format!("/v1/commands/occurrences/{}/cancel", c.as_str().unwrap());
    let why = json!({ "inputs": { "reason": "site_closed" } });
    w.ok(&w.a, "POST", &cancel, Some(why)).await;
    let (_, other) = w.people(&w.a).await;
    for r in [
        w.add(&staff, &c, other, "beneficiary").await,
        w.remove(&staff, &c, pupil).await,
    ] {
        assert_eq!(
            code(&r),
            (409, "occurrence.not_open"),
            "a cancelled session changed its people"
        );
    }
    w.done().await;
}

/// The tutor of an in-person session adds people and takes them off only as far as their agency allows, each right on
/// its own and both off by default: the pupils of their pairs, on their own sessions.
#[tokio::test]
async fn a_tutor_changes_a_roster_only_with_each_right() {
    let Some(w) = world().await else { return };
    let (adds, removes) = (
        "occurrence.provider_adds_people",
        "occurrence.provider_removes_people",
    );
    for a in [&w.a, &w.b] {
        let b = w.body(a, "2027-01-04T16:00:00Z", json!({})).await;
        let tutor = id(&b["provider_id"]);
        let tok = w.token(a, tutor);
        let (_, o) = w.create(a, b.clone()).await;
        let o = o["id"].clone();
        let (pupil, second) = (w.pupil_of(a, tutor).await, w.pupil_of(a, tutor).await);
        assert_eq!(w.add(&a.staff, &o, second, "beneficiary").await.0, 201);
        // Both off. The tutor is a parent of the school as well: acting for their child, they are held to the same limits.
        let own_child = w.child_of(a, tutor).await;
        assert_eq!(
            w.add(&tok, &o, pupil, "beneficiary").await.0,
            403,
            "a tutor adds people with the right off"
        );
        assert_eq!(
            w.remove(&tok, &o, second).await.0,
            403,
            "a tutor takes people off with the right off"
        );
        assert_eq!(
            w.add_for(&tok, own_child, &o, pupil, "beneficiary").await,
            403,
            "a tutor acting for their own child adds people with the right off"
        );
        assert_eq!(
            w.remove_for(&tok, own_child, &o, second).await,
            403,
            "a tutor acting for their own child takes people off with the right off"
        );
        // One agency lets its tutors add, the other lets them take off.
        let may_add = a.tenant == w.a.tenant;
        w.set(a, if may_add { adds } else { removes }, json!(true))
            .await;
        let added = w.add(&tok, &o, pupil, "beneficiary").await.0;
        let removed = w.remove(&tok, &o, second).await.0;
        assert_eq!(
            (added, removed),
            if may_add { (201, 403) } else { (403, 200) },
            "one right gives the other"
        );
        w.set(a, if may_add { removes } else { adds }, json!(true))
            .await;
        // Only pupils, and only those the tutor knows.
        let (colleague, stranger) = w.people(a).await;
        assert_eq!(
            w.add(&tok, &o, pupil, "organiser").await.0,
            403,
            "a tutor names an organiser"
        );
        assert_eq!(
            w.add_for(&tok, own_child, &o, second, "organiser").await,
            403,
            "a tutor acting for their own child names an organiser"
        );
        assert_eq!(
            code(&w.add(&tok, &o, stranger, "beneficiary").await),
            (422, "occurrence.participant_not_a_member")
        );
        assert_eq!(w.add(&a.staff, &o, colleague, "organiser").await.0, 201);
        assert_eq!(
            w.remove(&tok, &o, colleague).await.0,
            403,
            "a tutor takes staff off"
        );
        assert_eq!(
            w.remove_for(&tok, own_child, &o, colleague).await,
            403,
            "a tutor acting for their own child takes staff off"
        );
        // Another tutor's session, and a remote one of their own.
        let theirs = w.body(a, "2027-01-05T16:00:00Z", json!({})).await;
        let (_, theirs) = w.create(a, theirs).await;
        assert_eq!(
            w.add(&tok, &theirs["id"], pupil, "beneficiary").await.0,
            404
        );
        assert_eq!(w.remove(&tok, &theirs["id"], pupil).await.0, 404);
        let mut b = b;
        b["starts_at"] = json!("2027-01-06T16:00:00Z");
        b["ends_at"] = json!("2027-01-06T17:00:00Z");
        b["delivery_mode"] = json!("remote");
        let (_, r) = w.create(a, b).await;
        assert_eq!(
            w.add(&tok, &r["id"], pupil, "beneficiary").await.0,
            403,
            "a tutor changes a remote session"
        );
        assert_eq!(
            w.add_for(&tok, own_child, &r["id"], pupil, "beneficiary")
                .await,
            403,
            "a tutor acting for their own child changes a remote session"
        );
    }
    w.done().await;
}

/// "This and following" adds someone to this session and the planned ones after it, never to those before; taking
/// someone off is for one session, whatever is asked.
#[tokio::test]
async fn this_and_following_only_adds() {
    let Some(w) = world().await else { return };
    let staff = w.a.staff.clone();
    let (tutor, child) = w.people(&w.a).await;
    let (_, pupil) = w.people(&w.a).await;
    let s = w
        .ok(
            &w.a,
            "POST",
            "/v1/series",
            Some(json!({ "site_id": w.a.site, "provider_id": tutor, "beneficiary_id": child,
                "period_id": w.a.period, "title": "Maths", "starts_at": "2027-01-04T16:00:00Z",
                "time_zone": "Europe/Paris", "rrule": "FREQ=WEEKLY;BYDAY=MO", "duration_minutes": 60,
                "until_on": "2027-01-31", "roster": [] })),
        )
        .await;
    let mut all = s["occurrences"].as_array().unwrap().clone();
    all.sort_by_key(|o| o["starts_at"].as_str().unwrap().to_string());
    let ids: Vec<J> = all.iter().map(|o| o["id"].clone()).collect();
    assert_eq!(ids.len(), 4);
    let on = || async {
        let mut out = vec![];
        for o in &ids {
            out.push(w.on(&w.a, o).await.contains(&pupil));
        }
        out
    };
    let following = json!({ "party_id": pupil, "role": "beneficiary", "scope": "following" });
    // Already on the last one: left as they are there.
    assert_eq!(w.add(&staff, &ids[3], pupil, "beneficiary").await.0, 201);
    let (st, j) = w
        .roster(&staff, &ids[1], "participants", following.clone())
        .await;
    assert_eq!(st, 201, "{j}");
    assert_eq!(
        on().await,
        [false, true, true, true],
        "someone added from the second session on is on the wrong ones"
    );
    assert_eq!(j["sessions"], json!(2), "{j}");
    let all_of_them = json!({ "party_id": pupil, "scope": "following" });
    let (st, _) = w
        .roster(&staff, &ids[1], "participants/remove", all_of_them)
        .await;
    assert!((400..500).contains(&st), "a removal takes a scope");
    assert_eq!(w.remove(&staff, &ids[1], pupil).await.0, 200);
    assert_eq!(
        on().await,
        [false, false, true, true],
        "a removal reaches later sessions"
    );
    // Put back from there on.
    let (st, j) = w.roster(&staff, &ids[1], "participants", following).await;
    assert_eq!((st, &j["sessions"]), (201, &json!(1)), "{j}");
    assert_eq!(on().await, [false, true, true, true]);
    w.done().await;
}

/// Someone taken off is free for another session at that time, and is put back only if they still are; what their
/// attendance said of the session goes with them.
#[tokio::test]
async fn someone_taken_off_is_free_and_no_longer_counts() {
    let Some(w) = world().await else { return };
    let staff = w.a.staff.clone();
    let slot = "2027-01-04T16:00:00Z";
    let b = w.body(&w.a, slot, json!({})).await;
    let child = id(&b["beneficiary_id"]);
    let (_, o) = w.create(&w.a, b).await;
    let o = o["id"].clone();
    let b = w.body(&w.a, slot, json!({})).await;
    let (_, other) = w.create(&w.a, b).await;
    let (organiser, pupil) = w.people(&w.a).await;
    assert_eq!(w.add(&staff, &o, organiser, "organiser").await.0, 201);
    let busy = w.add(&staff, &other["id"], organiser, "organiser").await;
    assert_eq!(code(&busy), (409, "occurrence.conflict"));
    assert_eq!(w.remove(&staff, &o, organiser).await.0, 200);
    let free = w.add(&staff, &other["id"], organiser, "organiser").await;
    assert_eq!(free.0, 201, "someone taken off is still busy: {}", free.1);
    let back = w.add(&staff, &o, organiser, "organiser").await;
    assert_eq!(
        code(&back),
        (409, "occurrence.conflict"),
        "someone is put back while busy elsewhere"
    );
    // The pupil it was for is absent, another was present: held, until that one is taken off.
    for (who, attendance) in [(child, "absent_excused"), (pupil, "present")] {
        let (st, row) = w.add(&staff, &o, who, "beneficiary").await;
        assert_eq!(st, 201, "{row}");
        let path = format!("/v1/records/participation/{}", row["id"].as_str().unwrap());
        let version = w.ok(&w.a, "GET", &path, None).await["version"].clone();
        let mut set = json!({ "attendance": attendance, "version": version });
        if who == child {
            set["absence_reason"] = json!("illness");
        }
        w.ok(&w.a, "PATCH", &path, Some(set)).await;
    }
    w.clock(&w.a, "2027-01-05T10:00:00Z").await;
    assert_eq!(w.state(&w.a, &o).await["status"], json!("done"));
    assert_eq!(w.remove(&staff, &o, pupil).await.0, 200);
    w.clock(&w.a, "2027-01-05T10:01:00Z").await;
    assert_ne!(
        w.state(&w.a, &o).await["status"],
        json!("done"),
        "a session is held by someone taken off it"
    );
    w.done().await;
}

/// Being on a session lets a pupil see it and an organiser join it; taken off, neither holds, and both come back with
/// the person. The organiser is a coordinator, who still reads the session and the row of whoever was taken off.
#[tokio::test]
async fn someone_taken_off_neither_sees_nor_joins_the_session() {
    let Some(w) = world().await else { return };
    let staff = w.a.staff.clone();
    let b = w
        .body(
            &w.a,
            "2027-01-04T16:00:00Z",
            json!({ "delivery_mode": "remote" }),
        )
        .await;
    let (_, o) = w.create(&w.a, b).await;
    let o = o["id"].clone();
    w.clock(&w.a, "2027-01-04T10:00:00Z").await;
    let (_, pupil) = w.people(&w.a).await;
    let lead = Uuid::new_v4();
    w.db.bootstrap_member(
        w.a.tenant,
        ActorId(lead),
        w.a.site,
        "coordinator",
        &[w.a.site],
    )
    .await;
    let path = format!("/v1/occurrences/{}", o.as_str().unwrap());
    let join = format!("{path}/join");
    // What the pupil's view, the coordinator's view and the coordinator's join answer.
    let get = async || {
        let mut got = vec![];
        for (who, path) in [(pupil, &path), (lead, &path), (lead, &join)] {
            got.push(send(&w.s, "GET", path, &w.token(&w.a, who), None).await.0);
        }
        got
    };
    assert_eq!(get().await, [404, 200, 404], "nobody is on it yet");
    for round in ["added", "put back"] {
        assert_eq!(w.add(&staff, &o, pupil, "beneficiary").await.0, 201);
        assert_eq!(w.add(&staff, &o, lead, "organiser").await.0, 201);
        assert_eq!(get().await, [200, 200, 200], "{round}");
        assert_eq!(w.remove(&staff, &o, pupil).await.0, 200);
        assert_eq!(w.remove(&staff, &o, lead).await.0, 200);
        let left = get().await;
        assert_eq!(left[0], 404, "someone taken off still sees the session");
        assert_eq!(left[2], 404, "someone taken off still joins the session");
        assert_eq!(left[1], 200, "the coordinator lost their own view");
    }
    w.done().await;
}

/// k-collective-plan: a collective meeting is planned as a series, with several organisers and no pupil, by a plain
/// repeat or a rule. It stops at the end of the school year, and an agency says which repeats it plans.
#[tokio::test]
async fn collective_meetings_are_planned_as_a_series() {
    let Some(w) = world().await else { return };
    // One agency plans every repeat, the other only weekly ones.
    w.set(&w.b, "series.frequencies", json!(["weekly"])).await;
    for a in [&w.a, &w.b] {
        let any = a.tenant == w.a.tenant;
        let (lead, _) = w.people(a).await;
        let (one, two) = (w.people(a).await.0, w.people(a).await.0);
        let plan = async |tok: &str, start: &str, more: J| {
            let mut b = json!({ "site_id": a.site, "provider_id": lead, "period_id": a.period, "title": "Tutors' meeting",
                "starts_at": start, "time_zone": "Europe/Paris", "duration_minutes": 60, "kind": "meeting",
                "meeting_type": "collective", "audience": "tutors", "max_participants": 30, "organisers": [two, one, two] });
            for (k, v) in more.as_object().unwrap() {
                match v {
                    J::Null => b.as_object_mut().unwrap().remove(k),
                    v => b.as_object_mut().unwrap().insert(k.clone(), v.clone()),
                };
            }
            send(&w.s, "POST", "/v1/series", tok, Some(b)).await
        };
        for (start, more, days) in [
            (
                "2027-01-15T17:00:00Z",
                json!({ "repeat": "monthly" }),
                &["01-15", "02-15", "03-15", "04-15", "05-15", "06-15"][..],
            ),
            (
                "2027-02-10T17:00:00Z",
                json!({ "repeat": "yearly" }),
                &["02-10"][..],
            ),
            (
                "2027-06-28T20:00:00Z",
                json!({ "repeat": "daily" }),
                &["06-28", "06-29", "06-30"][..],
            ),
            (
                "2027-03-10T17:00:00Z",
                json!({ "rrule": "FREQ=YEARLY" }),
                &["03-10"][..],
            ),
            (
                "2027-06-14T17:00:00Z",
                json!({ "repeat": "weekly" }),
                &["06-14", "06-21", "06-28"][..],
            ),
        ] {
            let weekly = more["repeat"] == json!("weekly");
            let repeat = more["repeat"].as_str().unwrap_or("by rule").to_string();
            let (st, j) = plan(&a.staff, start, more).await;
            if !any && !weekly {
                assert_eq!(
                    code(&(st, j)),
                    (422, "series.frequency_not_allowed"),
                    "a repeat the agency does not plan"
                );
                continue;
            }
            assert_eq!(st, 201, "{j}");
            assert_eq!(j["series"]["beneficiary_id"], J::Null, "{j}");
            let mut on: Vec<&str> = j["occurrences"]
                .as_array()
                .unwrap()
                .iter()
                .map(|o| &o["starts_at"].as_str().unwrap()[5..10])
                .collect();
            on.sort_unstable();
            assert_eq!(on, days, "{repeat}: a series runs past the school year");
            for o in j["occurrences"].as_array().unwrap() {
                let row = w.state(a, &o["id"]).await;
                let what = [
                    "kind",
                    "meeting_type",
                    "audience",
                    "max_participants",
                    "beneficiary_id",
                ]
                .map(|f| &row[f]);
                let want = [
                    json!("meeting"),
                    json!("collective"),
                    json!("tutors"),
                    json!(30),
                    J::Null,
                ];
                assert_eq!(
                    what,
                    want.each_ref(),
                    "a session of the series is not what was planned"
                );
                let mut there = w.on(a, &o["id"]).await;
                there.sort_unstable();
                let mut both = [one, two];
                both.sort_unstable();
                assert_eq!(there, both, "the organisers of a session of the series");
            }
        }
        let start = "2027-01-18T17:00:00Z";
        let weekly = |more: J| {
            let mut b = json!({ "repeat": "weekly" });
            for (k, v) in more.as_object().unwrap() {
                b[k] = v.clone();
            }
            b
        };
        // Another repeat among several is refused too.
        let (st, j) = plan(
            &a.staff,
            start,
            weekly(json!({ "until_on": "2027-01-18", "rules": [{ "rrule": "freq=daily", "starts_on": "2027-01-18" }] })),
        )
        .await;
        assert_eq!(st, if any { 201 } else { 422 }, "a second repeat: {j}");
        let past = plan(&a.staff, "2027-07-05T17:00:00Z", weekly(json!({}))).await;
        assert_eq!(
            code(&past),
            (422, "series.after_period_end"),
            "a series past the school year"
        );
        let late = "2027-05-03T17:00:00Z";
        for who in [one, lead] {
            let (st, j) = plan(
                &w.token(a, who),
                late,
                weekly(json!({ "organisers": [who] })),
            )
            .await;
            assert_eq!(st, 403, "someone who may not plan: {j}");
        }
        for (more, why) in [
            (
                json!({ "organisers": null }),
                "occurrence.organiser_required",
            ),
            (
                json!({ "organisers": [Uuid::now_v7()] }),
                "occurrence.organiser_not_a_member",
            ),
            (
                json!({ "roster": [{ "party_id": Uuid::now_v7(), "role": "organiser" }] }),
                "occurrence.organiser_not_a_member",
            ),
            (
                json!({ "kind": null, "meeting_type": null }),
                "occurrence.beneficiary_required",
            ),
            (json!({ "rrule": "FREQ=WEEKLY" }), "series.one_repeat"),
            (json!({ "repeat": null }), "series.one_repeat"),
        ] {
            let r = plan(&a.staff, late, weekly(more)).await;
            assert_eq!(code(&r), (422, why), "{}", r.1);
        }
    }
    w.done().await;
}

/// A series planned while its repeat was allowed goes on when the agency no longer plans it.
#[tokio::test]
async fn a_planned_series_goes_on_after_its_repeat_is_no_longer_planned() {
    let Some(w) = world().await else { return };
    let (lead, _) = w.people(&w.a).await;
    let b = json!({ "site_id": w.a.site, "provider_id": lead, "period_id": w.a.period, "title": "Tutors' meeting",
        "starts_at": "2027-01-15T17:00:00Z", "time_zone": "Europe/Paris", "duration_minutes": 60, "kind": "meeting",
        "meeting_type": "collective", "organisers": [lead], "repeat": "monthly", "until_on": "2027-02-28" });
    let j = w.ok(&w.a, "POST", "/v1/series", Some(b)).await;
    assert_eq!(j["recurrence"]["count"], json!(2), "{j}");
    w.set(&w.a, "series.frequencies", json!(["weekly"])).await;
    let path = format!("/v1/series/{}/extend", j["series"]["id"].as_str().unwrap());
    let more = json!({ "until_on": "2027-04-30" });
    let j = w.ok(&w.a, "POST", &path, Some(more)).await;
    let added = j["items"].as_array().unwrap();
    assert_eq!(added.len(), 2, "a planned series stops: {j}");
    assert_eq!(added[0]["kind"], json!("meeting"), "{j}");
    w.done().await;
}

/// A series keeps the theme it was planned with once that is archived, extended or split; a new one takes only a theme in
/// use. Its places are asked of its room.
#[tokio::test]
async fn a_series_keeps_its_theme_and_fits_its_room() {
    let Some(w) = world().await else { return };
    let (lead, _) = w.people(&w.a).await;
    let item = async |kind: &str| {
        let id = Uuid::now_v7();
        w.db.exec(&format!(
            "INSERT INTO ref_items (tenant_id, id, kind, code, label, status) VALUES ('{}', '{id}', '{kind}', 'news', 'News', 'active')",
            w.a.tenant.0
        ))
        .await;
        id
    };
    let (theme, level) = (item("theme").await, item("level").await);
    let plan = async |start: &str, more: J| {
        let mut b = json!({ "site_id": w.a.site, "provider_id": lead, "period_id": w.a.period, "title": "Tutors' meeting",
            "starts_at": start, "time_zone": "Europe/Paris", "duration_minutes": 60, "kind": "meeting",
            "meeting_type": "collective", "organisers": [lead], "repeat": "monthly" });
        for (k, v) in more.as_object().unwrap() {
            b[k] = v.clone();
        }
        send(&w.s, "POST", "/v1/series", &w.a.staff, Some(b)).await
    };
    let start = "2027-01-15T17:00:00Z";
    let r = plan(start, json!({ "theme_id": level })).await;
    assert_eq!(
        code(&r),
        (422, "occurrence.reference_kind"),
        "a level is no theme"
    );
    let until = json!({ "theme_id": theme, "until_on": "2027-03-20" });
    let (st, j) = plan(start, until).await;
    assert_eq!(st, 201, "{j}");
    let archive = format!("UPDATE ref_items SET status = 'archived' WHERE id = '{theme}'");
    w.db.exec(&archive).await;
    let path = format!("/v1/series/{}/extend", j["series"]["id"].as_str().unwrap());
    let more = json!({ "until_on": "2027-04-30" });
    let (st, more) = send(&w.s, "POST", &path, &w.a.staff, Some(more)).await;
    assert_eq!(st, 200, "a series stops when its theme is archived: {more}");
    let added = w.state(&w.a, &more["items"][0]["id"]).await;
    assert_eq!(added["theme_id"], json!(theme), "{added}");
    // "This and following": the part split off goes on with its theme.
    let path = format!(
        "/v1/occurrences/{}/edit",
        j["occurrences"][1]["id"].as_str().unwrap()
    );
    let later = json!({ "scope": "following", "local_time": "19:00:00" });
    let (st, split) = send(&w.s, "POST", &path, &w.a.staff, Some(later)).await;
    assert_eq!(
        st, 200,
        "a series cannot be split once its theme is archived: {split}"
    );
    let r = plan("2027-05-03T17:00:00Z", json!({ "theme_id": theme })).await;
    assert_eq!(
        code(&r),
        (422, "occurrence.reference_archived"),
        "a new series takes an archived theme"
    );

    w.set(&w.a, "occurrence.room_seats_policy", json!("refuse"))
        .await;
    let room = json!({ "site_id": w.a.site, "name": "Small", "capacity": 2 });
    let room = w
        .ok(&w.a, "POST", "/v1/records/classroom", Some(room))
        .await;
    let more = json!({ "classroom_id": room["id"], "max_participants": 3 });
    let r = plan("2027-05-03T17:00:00Z", more).await;
    assert_eq!(
        code(&r),
        (409, "occurrence.room_too_small"),
        "a series with more places than its room"
    );
    w.done().await;
}
/// A tutor brings in a pupil they meet at their own in-person session (k-tutor-creates-pupil): the pupil's record at the
/// session's site, a new member there, and their place on it, in one step. Who may is the record's access rules', the
/// tutor's own right (`adds_pupils`) once the agency lists tutors, not the site's `occurrence.provider_adds_people`,
/// which still holds for the add of someone who exists.
#[tokio::test]
async fn a_tutor_brings_in_a_pupil_met_at_their_session() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    w.set(
        a,
        "people.create_pupil_roles",
        json!(["manager", "coordinator", "tutor"]),
    )
    .await;
    w.set(
        a,
        "people.create_teaching_roles",
        json!(["manager", "coordinator"]),
    )
    .await;
    let b = w.body(a, "2027-01-04T16:00:00Z", json!({})).await;
    let tutor = id(&b["provider_id"]);
    let tok = w.token(a, tutor);
    let (_, o) = w.create(a, b.clone()).await;
    let o = o["id"].clone();
    let pupil = |first: &str| {
        json!({ "entity": "individual", "role": "beneficiary",
            "fields": { "first_name": first, "last_name": "Stone", "kind": "learner" } })
    };
    let (st, j) = w.roster(&tok, &o, "pupils", pupil("Tia")).await;
    assert_eq!(st, 403, "A TUTOR WITHOUT THE RIGHT BRINGS IN A PUPIL: {j}");
    // Two pupils this tutor does not see: one at the session's site, one at another.
    let far = Uuid::new_v4();
    w.db.add_org(a.tenant, &[(far, None)]).await;
    for (site, first) in [(a.site, "Zed"), (far, "Yan")] {
        w.db.exec(&format!(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, status) \
             VALUES ('{}', '{}', '{site}', '{first}', 'Stone', 'learner', 'active')",
            a.tenant.0,
            Uuid::new_v4()
        ))
        .await;
    }
    let (st, j) = w.roster(&tok, &o, "pupils", pupil("Zed")).await;
    assert_ne!(
        j["code"], "identity.same_person",
        "WHO MAY ADD NO ONE IS TOLD OF A HIDDEN PERSON: {j}"
    );
    assert_eq!(st, 403, "WHO MAY ADD NO ONE LEARNS THE NAME EXISTS: {j}");
    // Staff give the tutor the right on their own tutor record.
    let me = json!({ "site_id": a.site, "first_name": "Sam", "last_name": "Hale", "kind": "tutor",
        "actor_id": tutor, "adds_pupils": true });
    w.ok(a, "POST", "/v1/records/individual", Some(me)).await;
    let (st, j) = w.roster(&tok, &o, "pupils", pupil("Tia")).await;
    assert_eq!(st, 201, "{j}");
    let new = id(&j["record"]["party_id"]);
    assert!(
        w.on(a, &o).await.contains(&new),
        "the pupil is on the session"
    );
    // Their record, at the session's site, is theirs; they are a learner there.
    let path = format!("/v1/records/individual?f.actor_id={new}&limit=5");
    let rows = w.ok(a, "GET", &path, None).await;
    let rows = rows["items"].as_array().unwrap();
    assert_eq!(
        rows.len(),
        1,
        "THE PERSON ON THE SESSION IS NOT THE ONE BROUGHT IN: {rows:?}"
    );
    assert_eq!(
        (&rows[0]["site_id"], &rows[0]["kind"]),
        (&json!(a.site), &json!("learner"))
    );
    let path = format!("/v1/records/membership?f.actor_id={new}&limit=5");
    let m = w.ok(a, "GET", &path, None).await;
    let m = m["items"].as_array().unwrap();
    assert_eq!(m.len(), 1, "{m:?}");
    assert_eq!(
        (&m[0]["org_unit_id"], &m[0]["role"]),
        (&json!(a.site), &json!("learner"))
    );
    // Someone of that name at that site refuses it, seen or not, and the refusal is the code alone (ADR 006). It is the
    // same for the one the tutor brought in, whom they do not read either.
    for name in [" zed ", "TIA"] {
        let (st, j) = w.roster(&tok, &o, "pupils", pupil(name)).await;
        assert_ne!(
            j["code"], "identity.same_person",
            "A HIDDEN PERSON ANSWERS AS ONE THE TUTOR SEES: {j}"
        );
        assert_eq!(
            (st, &j["code"]),
            (409, &json!("identity.same_name_here")),
            "A SECOND RECORD OF {name} AT THE SITE: {j}"
        );
        // `write` is the refused write's place in the request, 0 here for anyone.
        assert_eq!(
            j["params"],
            json!({ "write": 0 }),
            "THE REFUSAL SAYS MORE THAN THE NAME EXISTS: {j}"
        );
    }
    // At another site it changes nothing: the answer tells no one exists.
    let (st, j) = w.roster(&tok, &o, "pupils", pupil("Yan")).await;
    assert_eq!(
        st, 201,
        "SOMEONE OF THAT NAME AT ANOTHER SITE CHANGES THE ANSWER: {j}"
    );
    // An agency that keeps surnames short: a pupil stored whole before that, and one stored short, are both found.
    let short = "person.surname_short_modes";
    w.set(a, short, json!(["in_person"])).await;
    let near = |first: &str, last: &str| {
        let mut p = pupil(first);
        p["fields"]["last_name"] = json!(last);
        p["fields"]["modes"] = json!(["in_person"]);
        p
    };
    let (st, j) = w.roster(&tok, &o, "pupils", near("Zed", "Stone")).await;
    assert_eq!(
        (st, &j["code"]),
        (409, &json!("identity.same_name_here")),
        "A NAME STORED WHOLE IS NOT FOUND BY ITS SHORT ONE: {j}"
    );
    let (st, j) = w.roster(&tok, &o, "pupils", near("Nia", "Stone")).await;
    assert_eq!(st, 201, "A NEW NAME KEPT SHORT: {j}");
    let (st, j) = w.roster(&tok, &o, "pupils", near("Nia", "Stone")).await;
    assert_eq!(
        (st, &j["code"]),
        (409, &json!("identity.same_name_here")),
        "A NAME STORED SHORT IS NOT FOUND BY ITS WHOLE ONE: {j}"
    );
    w.db.exec(&format!("DELETE FROM config_values WHERE key = '{short}'"))
        .await;
    // Where the agency asks it, whoever is brought in takes part in the session's mode.
    w.set(a, "occurrence.needs_person_mode", json!(["tutorial"]))
        .await;
    let mut p = pupil("Uma");
    p["fields"]["modes"] = json!(["remote"]);
    let (st, j) = w.roster(&tok, &o, "pupils", p.clone()).await;
    assert_eq!(
        (st, &j["code"]),
        (409, &json!("occurrence.person_mode")),
        "A PUPIL OF THE OTHER MODE IS BROUGHT IN: {j}"
    );
    p["fields"]["modes"] = json!(["remote", "in_person"]);
    let (st, j) = w.roster(&tok, &o, "pupils", p).await;
    assert_eq!(st, 201, "a pupil of both modes: {j}");
    // No chosen id: one would tell a record they do not see from none (GA17); both answer as the generic create.
    for chosen in [rows[0]["id"].clone(), json!(Uuid::new_v4())] {
        let mut p = pupil("Ida");
        p["fields"]["id"] = chosen;
        let (st, j) = w.roster(&tok, &o, "pupils", p).await;
        assert_eq!(
            (st, &j["code"], &j["params"]["field"]),
            (422, &json!("field.not_creatable"), &json!("id")),
            "A PUPIL IS BROUGHT IN WITH AN ID THE TUTOR CHOSE: {j}"
        );
    }
    // Only on their own session, in person, and only in a seated role.
    let (st, j) = w
        .roster(&tok, &o, "pupils", {
            let mut p = pupil("Una");
            p["role"] = json!("organiser");
            p
        })
        .await;
    assert_eq!(st, 403, "A PUPIL IS BROUGHT IN AS AN ORGANISER: {j}");
    // Another tutor's session for their own child: they see it as a parent, it is not theirs.
    let mut theirs = w.body(a, "2027-01-05T16:00:00Z", json!({})).await;
    theirs["beneficiary_id"] = json!(w.child_of(a, tutor).await);
    let (st, theirs) = w.create(a, theirs).await;
    assert_eq!(st, 201, "{theirs}");
    let (st, j) = w.roster(&tok, &theirs["id"], "pupils", pupil("Una")).await;
    assert_eq!(
        st, 403,
        "A PUPIL IS BROUGHT IN ON ANOTHER TUTOR'S SESSION: {j}"
    );
    // A cancelled session of theirs takes no one.
    let mut gone = w.body(a, "2027-01-07T16:00:00Z", json!({})).await;
    gone["provider_id"] = json!(tutor);
    let (_, gone) = w.create(a, gone).await;
    let cancel = format!(
        "/v1/commands/occurrences/{}/cancel",
        gone["id"].as_str().unwrap()
    );
    w.ok(
        a,
        "POST",
        &cancel,
        Some(json!({ "inputs": { "reason": "site_closed" } })),
    )
    .await;
    let (st, j) = w.roster(&tok, &gone["id"], "pupils", pupil("Una")).await;
    assert_eq!(
        (st, &j["code"]),
        (409, &json!("occurrence.not_open")),
        "A PUPIL IS BROUGHT IN ON A CANCELLED SESSION: {j}"
    );
    // A preview writes nothing.
    let before = w.on(a, &o).await.len();
    let path = format!(
        "/v1/occurrences/{}/pupils?dry_run=true",
        o.as_str().unwrap()
    );
    let (st, j) = send(&w.s, "POST", &path, &tok, Some(pupil("Pia"))).await;
    assert_eq!((st, &j["dry_run"]), (200, &json!(true)), "{j}");
    assert_eq!(
        w.on(a, &o).await.len(),
        before,
        "A PREVIEW BRINGS A PUPIL IN"
    );
    // Someone of that name and kind they do see, as a guardian of a learner of the school, refuses it.
    let child = w.child_of(a, tutor).await;
    let lea = json!({ "site_id": a.site, "first_name": "Lea", "last_name": "Visible", "kind": "learner", "actor_id": child });
    w.ok(a, "POST", "/v1/records/individual", Some(lea)).await;
    let mut same = pupil(" LEA ");
    same["fields"]["last_name"] = json!("visible");
    let (st, j) = w.roster(&tok, &o, "pupils", same).await;
    assert_eq!(
        (st, &j["code"]),
        (409, &json!("identity.same_person")),
        "A PERSON OF THE SAME NAME THE TUTOR SEES IS BROUGHT IN: {j}"
    );
    // Staff of the site, who may add anyone to any session, are not its provider: the route is the provider's.
    let lead = Uuid::new_v4();
    w.db.bootstrap_member(a.tenant, ActorId(lead), a.site, "coordinator", &[a.site])
        .await;
    let (st, j) = w
        .roster(&w.token(a, lead), &o, "pupils", pupil("Ula"))
        .await;
    assert_eq!(
        st, 403,
        "A PUPIL IS BROUGHT IN BY SOMEONE NOT THE SESSION'S PROVIDER: {j}"
    );
    let remote = w
        .body(
            a,
            "2027-01-06T16:00:00Z",
            json!({ "delivery_mode": "remote" }),
        )
        .await;
    let mut remote = remote;
    remote["provider_id"] = json!(tutor);
    let (st, r) = w.create(a, remote).await;
    assert_eq!(st, 201, "{r}");
    let (st, j) = w.roster(&tok, &r["id"], "pupils", pupil("Una")).await;
    assert_eq!(st, 403, "A PUPIL IS BROUGHT IN ON A REMOTE SESSION: {j}");
    // Acting for their own child, they bring no one in.
    let own_child = w.child_of(a, tutor).await;
    let path = format!("/v1/occurrences/{}/pupils", o.as_str().unwrap());
    let sent = send_for(
        &w.s,
        "POST",
        &path,
        &tok,
        Some(own_child),
        Some(pupil("Ivy")),
    );
    let (st, j) = sent.await;
    assert_eq!(
        st, 403,
        "A PUPIL IS BROUGHT IN BY SOMEONE ACTING FOR ANOTHER: {j}"
    );
    // The site setting is still off: adding someone who exists stays refused.
    let other = w.pupil_of(a, tutor).await;
    assert_eq!(
        w.add(&tok, &o, other, "beneficiary").await.0,
        403,
        "THE RIGHT OPENS THE ADD OF SOMEONE WHO EXISTS"
    );
    // A plain create's rules, for a provider who reads all of the record (a coordinator): an empty optional text
    // from a form is no value, and the agency's own required field is asked.
    let mut mine = w.body(a, "2027-01-07T16:00:00Z", json!({})).await;
    mine["provider_id"] = json!(lead);
    let (st, mine) = w.create(a, mine).await;
    assert_eq!(st, 201, "{mine}");
    let lt = w.token(a, lead);
    let mut blank = pupil("Eda");
    blank["fields"]["email"] = json!("");
    blank["fields"]["city"] = json!("");
    let (st, j) = w.roster(&lt, &mine["id"], "pupils", blank).await;
    assert_eq!(
        st, 201,
        "AN EMPTY OPTIONAL TEXT FROM A FORM IS REFUSED: {j}"
    );
    let path = format!(
        "/v1/records/individual?f.actor_id={}&limit=5",
        id(&j["record"]["party_id"])
    );
    let eda = w.ok(a, "GET", &path, None).await;
    assert_eq!(
        (&eda["items"][0]["email"], &eda["items"][0]["city"]),
        (&J::Null, &J::Null),
        "AN EMPTY OPTIONAL TEXT FROM A FORM IS STORED: {eda}"
    );
    let card = json!({ "entity": "individual", "code": "card", "type": "text", "label": "card", "required": true });
    let boss = Uuid::new_v4();
    w.db.bootstrap_member(a.tenant, ActorId(boss), a.site, "manager", &[a.site])
        .await;
    let path = "/v1/records/tenant_field";
    let (st, j) = send(&w.s, "POST", path, &w.token(a, boss), Some(card)).await;
    assert_eq!(st, 201, "{j}");
    let (st, j) = w.roster(&lt, &mine["id"], "pupils", pupil("Fay")).await;
    assert_eq!(
        (st, &j["code"], &j["params"]["field"]),
        (422, &json!("field.missing"), &json!("x.card")),
        "A PUPIL IS BROUGHT IN WITHOUT THE AGENCY'S REQUIRED FIELD: {j}"
    );
    w.done().await;
}

/// `Write::Person` (k-tutor-creates-pupil), as the kernel judges it for any caller: acting as themself, at a unit where
/// they hold a role, a record of a person of a kind with one role, its site and person the kernel's. A person of the same
/// name and kind the caller sees refuses it; the person's id is the one the kernel mints, never the batch's name for it.
/// Acting for another is held over HTTP (`a_tutor_brings_in_a_pupil_met_at_their_session`).
#[tokio::test]
async fn bringing_in_a_person_is_the_kernels_write() {
    use kernel_api::{Records, RequestCtx, Value, Write};
    let Some(w) = world().await else { return };
    let a = &w.a;
    w.set(
        a,
        "people.create_pupil_roles",
        json!(["manager", "coordinator"]),
    )
    .await;
    // A coordinator of the site itself: a person is brought in where the caller holds a role.
    w.db.bootstrap_member(
        a.tenant,
        ActorId(a.staff_id),
        a.site,
        "coordinator",
        &[a.site],
    )
    .await;
    let me = RequestCtx::user(a.tenant, ActorId(a.staff_id));
    let fields = |first: &str, kind: &str| -> kernel_api::Record {
        [
            ("first_name", first),
            ("last_name", "Stone"),
            ("kind", kind),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), Value::Text(v.into())))
        .collect()
    };
    let person = |f: kernel_api::Record, unit: Uuid| Write::Person {
        entity: "individuals".into(),
        fields: f,
        actor: Uuid::nil(),
        unit,
    };
    let code = |r: Result<Vec<kernel_api::Record>, kernel_api::PortError>| match r {
        Ok(_) => "ok".to_string(),
        Err(e) => format!("{e:?}"),
    };
    let k = &w.s.kernel;
    let rows = k
        .batch(&me, vec![person(fields("Tia", "learner"), a.site)])
        .await
        .unwrap();
    let minted = rows[0]["actor_id"].clone();
    assert!(
        matches!(minted, Value::Uuid(u) if u != Uuid::nil()),
        "THE BATCH'S NAME FOR THE PERSON IS STORED: {minted:?}"
    );
    let again = k
        .batch(&me, vec![person(fields(" TIA ", "learner"), a.site)])
        .await;
    assert!(
        code(again).contains("identity.same_person"),
        "A PERSON OF THE SAME NAME THE CALLER SEES IS BROUGHT IN"
    );
    let other_kind = k
        .batch(&me, vec![person(fields("Tia", "tutor"), a.site)])
        .await;
    assert!(
        !code(other_kind).contains("same_person"),
        "a person of another kind is no match"
    );
    let staff = k
        .batch(&me, vec![person(fields("Ava", "staff"), a.site)])
        .await;
    assert!(
        code(staff).contains("identity.person_role"),
        "A KIND OF SEVERAL ROLES IS BROUGHT IN"
    );
    let mut nobody = person(fields("Ava", "learner"), a.site);
    if let Write::Person { entity, .. } = &mut nobody {
        *entity = "occurrences".into();
    }
    assert!(
        code(k.batch(&me, vec![nobody]).await).contains("identity.not_a_person"),
        "A RECORD THAT NAMES NO PERSON IS BROUGHT IN AS ONE"
    );
    let mut there = fields("Ava", "learner");
    there.insert("site_id".into(), Value::Uuid(Uuid::new_v4()));
    let there = k.batch(&me, vec![person(there, a.site)]).await;
    assert!(
        code(there).contains("identity.person_unit"),
        "A PERSON IS BROUGHT IN AT ANOTHER SITE THAN THE UNIT"
    );
    let mut theirs = fields("Ava", "learner");
    theirs.insert("actor_id".into(), Value::Uuid(a.staff_id));
    let theirs = k.batch(&me, vec![person(theirs, a.site)]).await;
    assert!(
        code(theirs).contains("field.not_creatable"),
        "AN ACCOUNT OF SOMEONE'S IS BROUGHT IN"
    );
    let nowhere = k
        .batch(&me, vec![person(fields("Ava", "learner"), Uuid::new_v4())])
        .await;
    assert!(
        code(nowhere).contains("Forbidden"),
        "A PERSON IS BROUGHT IN WHERE THE CALLER HOLDS NO ROLE"
    );
    w.done().await;
}
