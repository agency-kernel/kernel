//! A pair with no session for a while is paused by itself, and resumed once one is planned (k-pair-lifecycle), where the
//! agency asks for it. Real database, real HTTP router, controlled clock.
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
use server::worker::Rounds;
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

/// An agency with one school and its coordinator.
struct Agency {
    tenant: TenantId,
    site: Uuid,
    staff: String,
}

struct W {
    db: TestDb,
    s: Shared,
    a: Agency,
}

/// Two rows a read, so a sweep takes several.
async fn world() -> Option<W> {
    world_reading(2).await
}

/// A world whose sweep asks for `page` rows a read.
async fn world_reading(page: u32) -> Option<W> {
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
                })
                .with_platform_setting("occurrence.participations_read_max", json!(page))
                .unwrap(),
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
    for role in ["coordinator", "test_admin", "manager"] {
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

struct Pair {
    id: Uuid,
    tutor: Uuid,
    child: Uuid,
}

impl W {
    async fn staff(&self, method: &str, path: &str, body: Option<J>) -> J {
        let (st, j) = send(&self.s, method, path, &self.a.staff, body).await;
        assert!((200..300).contains(&st), "{method} {path}: {st} {j}");
        j
    }

    /// An active remote pair from 1 October 2026, last changed that day, with a remote session on each of `days` in
    /// `status`.
    async fn pair(&self, days: &[(&str, &str)]) -> Pair {
        let two = (Uuid::now_v7(), Uuid::now_v7());
        let p = self.pair_of(self.a.tenant.0, self.a.site, two).await;
        for (day, status) in days {
            self.session(&p, day, status, "remote").await;
        }
        p
    }

    async fn pair_of(&self, t: Uuid, site: Uuid, (tutor, child): (Uuid, Uuid)) -> Pair {
        let id = Uuid::now_v7();
        self.db
            .exec(&format!(
                "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, delivery_mode, provider_id,
                   beneficiary_id, starts_on, status, updated_at)
                 VALUES ('{t}', '{id}', '{site}', 'Pair', '{}', 'remote', '{tutor}', '{child}', '2026-10-01', 'active',
                   '2026-10-01')",
                Uuid::now_v7()
            ))
            .await;
        Pair { id, tutor, child }
    }

    /// A session of the two people, which names no pair.
    async fn session(&self, p: &Pair, day: &str, status: &str, mode: &str) {
        self.db
            .exec(&format!(
                "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, title, delivery_mode,
                   starts_at, ends_at, status)
                 VALUES ('{}', '{}', '{}', '{}', '{}', 'Maths', '{mode}', '{day}T16:00:00Z', '{day}T17:00:00Z',
                   '{status}')",
                self.a.tenant.0,
                Uuid::now_v7(),
                self.a.site,
                p.tutor,
                p.child
            ))
            .await;
    }

    /// Moves the agency's school year.
    async fn year(&self, from: &str, to: &str) {
        let t = self.a.tenant.0;
        let sql = format!(
            "UPDATE periods SET starts_on = '{from}', ends_on = '{to}' WHERE tenant_id = '{t}'"
        );
        self.db.exec(&sql).await;
    }

    async fn set(&self, p: &Pair, what: &str) {
        let sql = format!("UPDATE engagements SET {what} WHERE id = '{}'", p.id);
        self.db.exec(&sql).await;
    }

    async fn setting(&self, key: &str, v: &str) {
        self.db
            .exec(&format!(
                "INSERT INTO config_values (tenant_id, id, key, value) VALUES ('{}', '{}', '{key}', '{v}')",
                self.a.tenant.0,
                Uuid::now_v7()
            ))
            .await;
    }

    /// The pairs a sweep paused, and those it resumed, in the order they were made.
    async fn sweep(&self) -> (Vec<Uuid>, Vec<Uuid>) {
        let mut x = self.s.sweep_quiet_pairs(self.a.tenant).await.unwrap();
        x.paused.sort();
        x.resumed.sort();
        (x.paused, x.resumed)
    }

    /// The pair's state, and whether it was reached by itself.
    async fn status(&self, p: &Pair) -> (String, bool) {
        let j = self
            .staff("GET", &format!("/v1/records/engagement/{}", p.id), None)
            .await;
        (
            j["status"].as_str().unwrap().into(),
            j["auto_paused"].as_bool().unwrap(),
        )
    }

    async fn run(&self, p: &Pair, command: &str) -> (u16, J) {
        let path = format!("/v1/records/engagement/{}/{command}", p.id);
        send(
            &self.s,
            "POST",
            &path,
            &self.a.staff,
            Some(json!({ "inputs": {} })),
        )
        .await
    }

    async fn done(self) {
        let W { db, s, .. } = self;
        drop(s);
        db.drop_db().await;
    }
}

const NONE: (Vec<Uuid>, Vec<Uuid>) = (vec![], vec![]);

fn at(state: &str, by_itself: bool) -> (String, bool) {
    (state.into(), by_itself)
}

/// On 2 January, after 30 days: the remote pairs whose two people had no remote session since 3 December, held or to
/// come, are paused; the others are not, nor is one that starts later, that someone changed or that is held at the
/// school. Off, nothing is.
#[tokio::test]
async fn a_pair_with_no_session_for_the_days_set_is_paused() {
    let Some(w) = world().await else { return };
    let (never, long_ago) = (w.pair(&[]).await, w.pair(&[("2026-12-02", "done")]).await);
    let off = w
        .pair(&[("2026-12-20", "cancelled"), ("2027-02-01", "cancelled")])
        .await;
    let at_school = w.pair(&[]).await;
    w.session(&at_school, "2026-12-20", "done", "in_person")
        .await;
    let kept = [
        (
            "a session within the days",
            w.pair(&[("2026-12-04", "done")]).await,
        ),
        (
            "a missed session",
            w.pair(&[("2026-12-20", "missed")]).await,
        ),
        (
            "an archived session",
            w.pair(&[("2026-12-20", "archived")]).await,
        ),
        (
            "a session planned months ahead",
            w.pair(&[("2027-05-01", "planned")]).await,
        ),
        ("a pair that starts later", w.pair(&[]).await),
        ("a pair changed within the days", w.pair(&[]).await),
        ("a pair held at the school", w.pair(&[]).await),
        ("a pair of an earlier year", w.pair(&[]).await),
    ];
    w.set(&kept[4].1, "starts_on = '2026-12-10'").await;
    w.set(&kept[5].1, "updated_at = '2026-12-10'").await;
    w.set(&kept[6].1, "delivery_mode = 'in_person'").await;
    w.set(&kept[7].1, "commitment_ends_on = '2026-08-31'").await;

    w.setting("engagement.quiet_days", "30").await;
    assert_eq!(w.sweep().await, NONE, "off by default, pairs are paused");

    w.setting("engagement.pause_quiet", "true").await;
    let (paused, _) = w.sweep().await;
    for (why, p) in &kept {
        assert!(!paused.contains(&p.id), "PAUSED ALL THE SAME: {why}");
        assert_eq!(w.status(p).await, at("active", false), "{why}");
    }
    let want = vec![never.id, long_ago.id, off.id, at_school.id];
    assert_eq!(paused, want, "the quiet pairs");
    assert_eq!(w.status(&never).await, at("paused", true));
    assert_eq!(w.sweep().await, NONE, "paused twice");

    // Staff resume it: it has as many days again.
    assert_eq!(w.run(&never, "resume").await.0, 200);
    assert_eq!(w.status(&never).await, at("active", false));
    assert_eq!(w.sweep().await, NONE, "a pair just resumed is paused again");
    w.done().await;
}

/// A pair paused by itself resumes once a session of its two people is planned, unless they have another active pair.
/// One staff paused, or paused again after it had paused itself, stays so; nobody runs the automatic commands.
#[tokio::test]
async fn a_pair_paused_by_itself_resumes_with_a_session_and_one_staff_paused_does_not() {
    let Some(w) = world().await else { return };
    let (back, held, still) = (w.pair(&[]).await, w.pair(&[]).await, w.pair(&[]).await);
    let (twin, by_staff) = (w.pair(&[]).await, w.pair(&[]).await);
    w.setting("engagement.pause_quiet", "true").await;
    assert_eq!(w.run(&by_staff, "pause").await.0, 200);
    let (paused, _) = w.sweep().await;
    assert_eq!(paused, vec![back.id, held.id, still.id, twin.id]);
    assert_eq!(w.run(&held, "pause").await.0, 200, "staff keep it paused");
    assert_eq!(
        w.status(&held).await,
        at("paused", false),
        "a manual pause keeps the mark"
    );
    let (st, j) = w.run(&held, "pause").await;
    assert_eq!(
        (st, &j["code"]),
        (409, &json!("engagement.already_paused")),
        "{j}"
    );
    let other = w
        .pair_of(w.a.tenant.0, w.a.site, (twin.tutor, twin.child))
        .await;

    for p in [&back, &held, &twin, &by_staff] {
        w.session(p, "2027-01-20", "planned", "remote").await;
    }
    w.session(&still, "2027-01-01", "done", "remote").await;
    let (_, resumed) = w.sweep().await;
    assert!(
        !resumed.contains(&twin.id),
        "RESUMED ALL THE SAME: a second pair of the same two"
    );
    assert!(
        !resumed.contains(&still.id),
        "RESUMED ALL THE SAME: a pair with nothing planned"
    );
    assert!(
        !resumed.contains(&held.id),
        "RESUMED ALL THE SAME: a pair staff paused"
    );
    assert_eq!(resumed, vec![back.id], "the pairs with a session again");
    assert_eq!(w.status(&back).await, at("active", false));
    assert_eq!(w.status(&by_staff).await, at("paused", false));

    for (p, command) in [(&other, "pause_quiet"), (&twin, "resume_quiet")] {
        let (st, j) = w.run(p, command).await;
        assert!((400..500).contains(&st), "a person runs {command}: {j}");
    }
    w.done().await;
}

/// Between two school years no pair is paused.
#[tokio::test]
async fn between_two_school_years_no_pair_is_paused() {
    let Some(w) = world().await else { return };
    w.setting("engagement.pause_quiet", "true").await;
    let p = w.pair(&[]).await;
    w.year("2025-09-01", "2026-12-31").await;
    assert_eq!(w.sweep().await, NONE, "a pair is paused between two years");
    w.year("2026-09-01", "2027-07-05").await;
    assert_eq!(
        w.sweep().await.0,
        vec![p.id],
        "a pair is left during the year"
    );
    w.done().await;
}

/// The days count from the start of the year: on 2 January, after 30 days, a year that began on 4 December has had no
/// time to be quiet, whatever came before it; one that began on 3 December has.
#[tokio::test]
async fn a_year_that_has_just_begun_pauses_no_pair() {
    let Some(w) = world().await else { return };
    w.setting("engagement.pause_quiet", "true").await;
    w.setting("engagement.quiet_days", "30").await;
    let p = w.pair(&[("2026-11-20", "done")]).await;
    w.year("2026-12-04", "2027-07-05").await;
    assert_eq!(w.sweep().await, NONE, "THE BREAK BEFORE THE YEAR COUNTS");
    w.year("2026-12-03", "2027-07-05").await;
    assert_eq!(w.sweep().await.0, vec![p.id], "a pair quiet for the days");
    w.done().await;
}

/// The sweep asks for 1000 rows and a read gives 500 at most (`kernel.list_limit_max`): the pair after them is paused too.
#[tokio::test]
async fn a_read_cut_short_leaves_no_pair_out() {
    let Some(w) = world_reading(1000).await else {
        return;
    };
    w.setting("engagement.pause_quiet", "true").await;
    let sql = format!(
        "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, delivery_mode, provider_id,
           beneficiary_id, starts_on, status, updated_at)
         SELECT '{}', gen_random_uuid(), '{}', 'Pair', gen_random_uuid(), 'remote', gen_random_uuid(),
           gen_random_uuid(), '2026-10-01', 'active', '2026-10-01' FROM generate_series(1, 501)",
        w.a.tenant.0, w.a.site
    );
    w.db.exec(&sql).await;
    let paused = w.sweep().await.0.len();
    assert_eq!(paused, 501, "A READ CUT SHORT ENDS THE SWEEP");
    w.done().await;
}

/// A pair that cannot be written is reported and the next ones are paused all the same.
#[tokio::test]
async fn a_pair_that_fails_stops_no_other() {
    let Some(w) = world().await else { return };
    w.setting("engagement.pause_quiet", "true").await;
    let (broken, next) = (w.pair(&[]).await, w.pair(&[]).await);
    let sql = format!(
        "CREATE FUNCTION broken_pair() RETURNS trigger LANGUAGE plpgsql AS $f$ BEGIN RAISE EXCEPTION 'broken'; END $f$;
         CREATE TRIGGER broken_pair BEFORE UPDATE ON engagements FOR EACH ROW WHEN (OLD.id = '{}')
           EXECUTE FUNCTION broken_pair()",
        broken.id
    );
    w.db.exec(&sql).await;
    let x = w.s.sweep_quiet_pairs(w.a.tenant).await;
    let x = x.expect("ONE PAIR ENDS THE SWEEP");
    assert_eq!(x.paused, vec![next.id]);
    let failed: Vec<Uuid> = x.failed.iter().map(|(id, _)| *id).collect();
    assert_eq!(failed, vec![broken.id], "the pair is not reported");

    let jobs = server::worker::Jobs::new(&w.s).unwrap();
    let said = jobs.round().await;
    assert!(
        said.len() == 1 && said[0].contains(&broken.id.to_string()),
        "THE WORKER SAYS NOTHING OF IT: {said:?}"
    );
    w.done().await;
}

/// More quiet pairs than one read takes are all paused, and another agency's stay. The worker does it once a day.
#[tokio::test]
async fn every_quiet_pair_of_the_agency_is_paused_and_no_other_agencys() {
    let Some(w) = world().await else { return };
    let other = agency(&w.db, &w.s).await;
    w.setting("engagement.pause_quiet", "true").await;
    let mut all = vec![];
    for _ in 0..5 {
        all.push(w.pair(&[]).await.id);
    }
    let two = (Uuid::now_v7(), Uuid::now_v7());
    let theirs = w.pair_of(other.tenant.0, other.site, two).await;
    assert_eq!(w.sweep().await.0, all, "each quiet pair, page after page");

    let jobs = server::worker::Jobs::new(&w.s).unwrap();
    let late = w.pair(&[]).await;
    assert_eq!(jobs.round().await, Vec::<String>::new());
    assert_eq!(
        w.status(&late).await,
        at("paused", true),
        "the worker pauses no pair"
    );
    let later = w.pair(&[]).await;
    assert_eq!(jobs.round().await, Vec::<String>::new());
    assert_eq!(
        w.status(&later).await,
        at("active", false),
        "the worker looks at every round"
    );
    let left = format!(
        "SELECT count(*) FROM engagements WHERE id = '{}' AND status = 'active'",
        theirs.id
    );
    assert_eq!(
        w.db.scalar(&left).await,
        1,
        "another agency's pair is paused"
    );
    w.done().await;
}
