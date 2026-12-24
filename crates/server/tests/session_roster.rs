//! Who is on a session (k-session-roster-edit): people are added while it is planned, under way or over; its tutor adds
//! them only where their agency lets them; "this and following" reaches the planned sessions after it. Real database,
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

    /// Adds someone as `tok`, with the whole body given.
    async fn roster(&self, tok: &str, session: &J, body: J) -> (u16, J) {
        let path = format!("/v1/occurrences/{}/participants", session.as_str().unwrap());
        send(&self.s, "POST", &path, tok, Some(body)).await
    }

    async fn add(&self, tok: &str, session: &J, who: Uuid, role: &str) -> (u16, J) {
        let b = json!({ "party_id": who, "role": role });
        self.roster(tok, session, b).await
    }

    /// `add`, sent acting for `subject`.
    async fn add_for(&self, tok: &str, subject: Uuid, o: &J, who: Uuid, role: &str) -> u16 {
        let path = format!("/v1/occurrences/{}/participants", o.as_str().unwrap());
        let b = json!({ "party_id": who, "role": role });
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
            "/v1/records/participation?f.occurrence_id={}&limit=100",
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

/// Staff add people while a session is planned, under way and over, never once it is cancelled.
#[tokio::test]
async fn staff_change_a_roster_until_the_session_is_cancelled() {
    let Some(w) = world().await else { return };
    let staff = w.a.staff.clone();
    let b = w.body(&w.a, "2027-01-04T16:00:00Z", json!({})).await;
    let (_, o) = w.create(&w.a, b).await;
    let o = o["id"].clone();
    let mut on = 0;
    for (clock, state) in [
        ("2027-01-04T10:00:00Z", "planned"),
        ("2027-01-04T16:10:00Z", "in_progress"),
        ("2027-01-05T10:00:00Z", "missed"),
    ] {
        w.clock(&w.a, clock).await;
        assert_eq!(w.state(&w.a, &o).await["status"], json!(state));
        let (_, pupil) = w.people(&w.a).await;
        let (st, j) = w.add(&staff, &o, pupil, "beneficiary").await;
        assert_eq!(st, 201, "a session {state} takes nobody: {j}");
        on += 1;
        let again = w.add(&staff, &o, pupil, "beneficiary").await;
        assert_eq!(code(&again), (409, "record.duplicate"), "added twice");
        let there = w.on(&w.a, &o).await;
        assert!(there.contains(&pupil) && there.len() == on, "{there:?}");
        assert_eq!(w.state(&w.a, &o).await["expected_count"], json!(2 + on));
    }
    let (_, pupil) = w.people(&w.a).await;
    // Another agency: the session does not exist.
    assert_eq!(w.add(&w.b.staff, &o, pupil, "beneficiary").await.0, 404);
    let b = w.body(&w.a, "2027-01-08T16:00:00Z", json!({})).await;
    let (_, c) = w.create(&w.a, b).await;
    let c = c["id"].clone();
    let cancel = format!("/v1/commands/occurrences/{}/cancel", c.as_str().unwrap());
    let why = json!({ "inputs": { "reason": "site_closed" } });
    w.ok(&w.a, "POST", &cancel, Some(why)).await;
    assert_eq!(
        code(&w.add(&staff, &c, pupil, "beneficiary").await),
        (409, "occurrence.not_open"),
        "a cancelled session changed its people"
    );
    w.done().await;
}

/// The tutor of an in-person session adds people only where their agency lets them, off by default: the pupils of their
/// pairs, on their own sessions.
#[tokio::test]
async fn a_tutor_changes_a_roster_only_with_each_right() {
    let Some(w) = world().await else { return };
    // One agency lets its tutors add, the other does not.
    w.set(&w.a, "occurrence.provider_adds_people", json!(true))
        .await;
    for a in [&w.b, &w.a] {
        let b = w.body(a, "2027-01-04T16:00:00Z", json!({})).await;
        let tutor = id(&b["provider_id"]);
        let tok = w.token(a, tutor);
        let (_, o) = w.create(a, b.clone()).await;
        let o = o["id"].clone();
        let pupil = w.pupil_of(a, tutor).await;
        // The tutor is a parent of the school as well: acting for their child, they are held to the same limits.
        let own_child = w.child_of(a, tutor).await;
        let added = w.add(&tok, &o, pupil, "beneficiary").await.0;
        if a.tenant == w.b.tenant {
            assert_eq!(added, 403, "a tutor adds people with the right off");
            assert_eq!(
                w.add_for(&tok, own_child, &o, pupil, "beneficiary").await,
                403,
                "a tutor acting for their own child adds people with the right off"
            );
            continue;
        }
        assert_eq!(added, 201);
        // Only pupils, and only those the tutor knows.
        let (_, stranger) = w.people(a).await;
        let second = w.pupil_of(a, tutor).await;
        assert_eq!(
            w.add(&tok, &o, second, "organiser").await.0,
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
        // Another tutor's session, and a remote one of their own.
        let theirs = w.body(a, "2027-01-05T16:00:00Z", json!({})).await;
        let (_, theirs) = w.create(a, theirs).await;
        assert_eq!(
            w.add(&tok, &theirs["id"], pupil, "beneficiary").await.0,
            404
        );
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

/// "This and following" adds someone to this session and the planned ones after it, never to those before.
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
    // Already on the last one: left as they are there.
    assert_eq!(w.add(&staff, &ids[3], pupil, "beneficiary").await.0, 201);
    let following = json!({ "party_id": pupil, "role": "beneficiary", "scope": "following" });
    let (st, j) = w.roster(&staff, &ids[1], following).await;
    assert_eq!(st, 201, "{j}");
    assert_eq!(
        on().await,
        [false, true, true, true],
        "someone added from the second session on is on the wrong ones"
    );
    assert_eq!(j["sessions"], json!(2), "{j}");
    w.done().await;
}
