//! The daily report of each school (`packs/tutoring/blueprints/daily_report.yaml`, `mod_reports::daily`,
//! k-daily-school-report) over HTTP on a real database with a controlled clock: one per site with a session that day, once
//! the agency's hour has come, on its days; the staff it lists are told once; staff of the site complete it, nobody else.
#![cfg(feature = "testkit")]

use std::collections::BTreeMap;
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::{ContactPoint, TestDb};
use kernel_api::{ActorId, Clock, DateTime, RequestCtx, TenantId, Utc, Uuid};
use serde_json::{Value as J, json};
use server::worker::Rounds;
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

const NONE: Vec<Uuid> = vec![];
const PATH: &str = "/v1/records/daily_report";

/// `coord_a` coordinates site A, `coord_b` site B; `admin` coordinates the whole agency; `other` manages another agency.
const PEOPLE: [&str; 8] = [
    "admin", "manager", "coord_a", "coord_b", "tutor", "parent", "child", "other",
];

struct W {
    s: Shared,
    db: TestDb,
    tenant: TenantId,
    other: (TenantId, Uuid),
    site_a: Uuid,
    site_b: Uuid,
    tok: BTreeMap<&'static str, String>,
    id: BTreeMap<&'static str, Uuid>,
}

/// Two sessions a read, so a run takes several; the agency is in Paris.
async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site_a, site_b) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let units = [(net, None), (site_a, Some(net)), (site_b, Some(net))];
    db.add_org(tenant, &units).await;
    let id: BTreeMap<&'static str, Uuid> = PEOPLE.iter().map(|k| (*k, Uuid::new_v4())).collect();
    let members: [(&str, Uuid, &str, Vec<Uuid>); 8] = [
        ("admin", net, "manager", vec![net]),
        ("admin", net, "coordinator", vec![net]),
        ("manager", net, "manager", NONE),
        ("coord_a", site_a, "coordinator", vec![site_a]),
        ("coord_b", site_b, "coordinator", vec![site_b]),
        ("tutor", site_a, "tutor", NONE),
        ("parent", site_a, "parent", NONE),
        ("child", site_a, "learner", NONE),
    ];
    for (who, unit, role, scope) in &members {
        db.bootstrap_member(tenant, ActorId(id[who]), *unit, role, scope)
            .await;
    }
    for who in ["admin", "manager", "coord_a", "coord_b"] {
        let point = ContactPoint {
            party: id[who],
            channel: "email",
            value: &format!("{who}@example.test"),
            verified: true,
            purposes: &["session_updates"],
            preferred: true,
            opted_out: false,
        };
        db.add_contact_point(tenant, point).await;
    }
    let other = (TenantId(Uuid::new_v4()), Uuid::new_v4());
    db.add_tenant(other.0, true).await;
    db.add_org(other.0, &[(other.1, None)]).await;
    db.bootstrap_member(other.0, ActorId(id["other"]), other.1, "manager", &[])
        .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let man = manifest::tutoring();
    let kernel = server::edge::widest_rates(man)
        .into_iter()
        .fold(db.kernel_on(clock.clone(), man), |k, (key, v)| {
            k.with_platform_setting(key, v).unwrap()
        })
        .with_platform_setting("report.period_batch_max", json!(2))
        .unwrap();
    let s = Arc::new(AppState {
        kernel: Arc::new(kernel),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        test_clock,
        edge: Default::default(),
    });
    let mut tok = BTreeMap::new();
    for who in PEOPLE {
        let t = if who == "other" { other.0 } else { tenant };
        tok.insert(who, s.auth.issue(t, ActorId(id[who]), 3600).unwrap());
    }
    let w = W {
        s,
        db,
        tenant,
        other,
        site_a,
        site_b,
        tok,
        id,
    };
    w.setting("tenant.time_zone", json!("Europe/Paris")).await;
    Some(w)
}

impl W {
    async fn call(&self, method: &str, path: &str, who: &str, body: Option<J>) -> (StatusCode, J) {
        let b = Request::builder()
            .method(method)
            .uri(path)
            .header("content-type", "application/json")
            .header("authorization", format!("Bearer {}", self.tok[who]));
        let req = b
            .body(body.map_or(Body::empty(), |j| Body::from(j.to_string())))
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    async fn setting(&self, key: &str, v: J) {
        let ctx = RequestCtx::user(self.tenant, ActorId(self.id["admin"]));
        let k = &self.s.kernel;
        k.set_tenant_setting(&ctx, key, v).await.unwrap();
    }

    async fn on(&self) {
        self.setting("daily_report.on", json!(true)).await;
    }

    /// A session of one hour at `site`, from `at`.
    async fn session(&self, (tenant, site): (TenantId, Uuid), at: &str, status: &str) {
        let sql = format!(
            "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, status, title, starts_at,
               ends_at) VALUES ('{}', '{}', '{site}', '{}', '{}', '{status}', 'Maths', '{at}',
               timestamptz '{at}' + interval '1 hour')",
            tenant.0,
            Uuid::now_v7(),
            self.id["tutor"],
            self.id["child"]
        );
        self.db.exec(&sql).await;
    }

    async fn at_a(&self, at: &str, status: &str) {
        self.session((self.tenant, self.site_a), at, status).await;
    }

    fn clock(&self, instant: &str) {
        let t: DateTime<Utc> = instant.parse().unwrap();
        self.s.test_clock.set(self.tenant, t);
        self.s.test_clock.set(self.other.0, t);
    }

    /// Runs the opening at `instant`: the sites whose report opened.
    async fn run(&self, instant: &str) -> Vec<Uuid> {
        self.clock(instant);
        let r = (self.s.open_daily_reports(self.tenant).await)
            .unwrap_or_else(|e| panic!("THE RUN FAILED: {e:?}"));
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        r.opened
    }

    async fn list(&self, who: &str) -> Vec<J> {
        let (st, j) = self
            .call("GET", &format!("{PATH}?limit=50"), who, None)
            .await;
        assert_eq!(st, StatusCode::OK, "{j}");
        j["items"].as_array().unwrap().clone()
    }

    /// Who was told of a report, sorted; every message left.
    async fn told(&self) -> Vec<Uuid> {
        self.s.drain_jobs(self.tenant).await.unwrap();
        self.s.dispatch_tenant(self.tenant).await.unwrap();
        for d in self.db.deliveries(self.tenant).await {
            assert_eq!(d.state, "sent", "{d:?}");
        }
        let all = self.s.channels.captured(self.tenant);
        let ours = all
            .iter()
            .filter(|m| m.template == "message.report.daily_available");
        let mut to: Vec<Uuid> = ours.map(|m| m.to).collect();
        to.sort();
        let mails = all
            .iter()
            .filter(|m| m.template == "message.report.daily_email" && m.channel == "email");
        let mut mailed: Vec<Uuid> = mails.map(|m| m.to).collect();
        mailed.sort();
        assert_eq!(mailed, to, "whoever is told is EMAILED too");
        to
    }

    fn people(&self, who: &[&str]) -> Vec<Uuid> {
        let mut v: Vec<Uuid> = who.iter().map(|w| self.id[w]).collect();
        v.sort();
        v
    }

    async fn write(&self, who: &str, id: &str, command: &str, remarks: &str) -> (StatusCode, J) {
        let path = format!("/v1/commands/daily_reports/{id}/{command}");
        let body = json!({ "inputs": { "remarks": remarks } });
        self.call("POST", &path, who, Some(body)).await
    }

    async fn done(self) {
        let W { db, s, .. } = self;
        drop(s);
        db.drop_db().await;
    }
}

/// Off until the agency turns it on. Then one per site that has a session that local day, from the hour on, once.
#[tokio::test]
async fn one_for_each_school_with_a_session() {
    let Some(w) = world().await else { return };
    // Monday 5 October in Paris: from 22:00 UTC the day before to 22:00 UTC.
    for at in [
        "2026-10-05T07:00:00Z",
        "2026-10-05T08:00:00Z",
        "2026-10-05T09:00:00Z",
    ] {
        w.at_a(at, "done").await;
    }
    w.session((w.tenant, w.site_b), "2026-10-05T21:30:00Z", "planned")
        .await;
    w.session(w.other, "2026-10-05T08:00:00Z", "done").await;
    let six = "2026-10-05T16:00:00Z";
    assert_eq!(w.run(six).await, NONE, "OPENED WHILE OFF");
    w.on().await;
    assert_eq!(w.run("2026-10-05T15:59:00Z").await, NONE, "BEFORE ITS HOUR");
    let mut both = w.run(six).await;
    both.sort();
    let mut sites = vec![w.site_a, w.site_b];
    sites.sort();
    assert_eq!(both, sites, "ONE FOR EACH SCHOOL");
    assert_eq!(
        w.run("2026-10-05T16:05:00Z").await,
        NONE,
        "OPENED A SECOND TIME"
    );
    let rows = w.list("manager").await;
    assert_eq!(rows.len(), 2, "{rows:?}");
    for r in &rows {
        assert_eq!(
            (&r["day"], &r["status"]),
            (&json!("2026-10-05"), &json!("to_complete"))
        );
    }
    assert_eq!(w.list("other").await, Vec::<J>::new());
    w.done().await;
}

/// A day without a session makes none, nor one whose sessions were all called off, nor one the agency does not list.
#[tokio::test]
async fn a_day_with_no_session_makes_none() {
    let Some(w) = world().await else { return };
    w.on().await;
    // The evening before, then the morning after, where the agency is.
    let monday = "2026-10-05T17:00:00Z";
    w.at_a("2026-10-04T21:59:00Z", "done").await;
    assert_eq!(w.run(monday).await, NONE, "COUNTS THE EVENING BEFORE");
    w.at_a("2026-10-05T22:00:00Z", "planned").await;
    assert_eq!(w.run(monday).await, NONE, "COUNTS THE MORNING AFTER");
    w.at_a("2026-10-05T08:00:00Z", "cancelled").await;
    assert_eq!(w.run("2026-10-05T17:00:00Z").await, NONE, "ALL CALLED OFF");
    // One put away since is not seen by its readers any more.
    w.at_a("2026-10-05T09:00:00Z", "archived").await;
    assert_eq!(w.run(monday).await, NONE, "ONE ARCHIVED COUNTS");
    // One session planned that evening is enough.
    w.at_a("2026-10-05T18:00:00Z", "planned").await;
    assert_eq!(w.run("2026-10-05T17:05:00Z").await, vec![w.site_a]);
    // Saturday 10 October, then listed.
    w.at_a("2026-10-10T08:00:00Z", "done").await;
    let saturday = "2026-10-10T17:00:00Z";
    assert_eq!(w.run(saturday).await, NONE, "A DAY NOT LISTED");
    w.setting("daily_report.days", json!(["saturday"])).await;
    assert_eq!(w.run(saturday).await, vec![w.site_a]);
    // A day gone by is not made up for.
    w.at_a("2026-10-17T08:00:00Z", "done").await;
    assert_eq!(w.run("2026-10-17T22:30:00Z").await, NONE, "THE DAY AFTER");
    w.done().await;
}

/// The hour is the agency's; moved earlier in the day, it opens then. A module turned off opens none.
#[tokio::test]
async fn at_the_hour_the_agency_sets() {
    let Some(w) = world().await else { return };
    w.on().await;
    w.at_a("2026-10-05T07:00:00Z", "done").await;
    let ten = "2026-10-05T08:30:00Z";
    assert_eq!(w.run(ten).await, NONE);
    w.setting("daily_report.at", json!("10:30")).await;
    w.setting("modules.enabled", json!(["scheduling", "roster"]))
        .await;
    assert_eq!(w.run(ten).await, NONE, "THE MODULE IS OFF");
    let all: Vec<&str> = (w.s.manifest.modules.iter())
        .map(|m| m.id.as_str())
        .collect();
    w.setting("modules.enabled", json!(all)).await;
    assert_eq!(w.run(ten).await, vec![w.site_a], "THE HOUR IT SETS");
    w.done().await;
}

/// The staff of the school whose roles the agency lists are told, once, when it opens; nobody of another school.
#[tokio::test]
async fn the_staff_the_agency_lists_are_told_once() {
    let Some(w) = world().await else { return };
    w.on().await;
    for day in ["05", "06", "07"] {
        w.at_a(&format!("2026-10-{day}T07:00:00Z"), "done").await;
    }
    assert_eq!(w.run("2026-10-05T16:00:00Z").await.len(), 1);
    let first = w.people(&["admin", "coord_a", "manager"]);
    assert_eq!(w.told().await, first, "THE STAFF OF THE SCHOOL");
    let id = w.list("coord_a").await[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (st, j) = w.write("coord_a", &id, "complete", "Quiet").await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(w.run("2026-10-05T17:00:00Z").await, NONE);
    assert_eq!(w.told().await, first, "TOLD AGAIN");
    let sent = w.s.channels.captured(w.tenant);
    assert_eq!(sent[0].params["day"], "2026-10-05", "{:?}", sent[0].params);
    // Only managers, then nobody: it opens all the same.
    w.setting("daily_report.told", json!(["manager"])).await;
    assert_eq!(w.run("2026-10-06T16:00:00Z").await.len(), 1);
    // The admin is a manager too (`admin.roles`), so told again with the managers.
    let mut second = [first, w.people(&["admin", "manager"])].concat();
    second.sort();
    assert_eq!(w.told().await, second, "ROLES THE AGENCY DOES NOT LIST");
    w.setting("daily_report.told", json!([])).await;
    assert_eq!(w.run("2026-10-07T16:00:00Z").await.len(), 1);
    assert_eq!(w.told().await, second, "NOBODY IS LISTED");
    w.done().await;
}

/// Staff of the school read and complete it, then correct it, which keeps who completed it and when. Nobody else sees
/// one, and nobody creates one or changes it any other way.
#[tokio::test]
async fn staff_of_the_school_complete_it() {
    let Some(w) = world().await else { return };
    w.on().await;
    w.at_a("2026-10-05T07:00:00Z", "done").await;
    w.run("2026-10-05T16:00:00Z").await;
    let id = w.list("manager").await[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    for who in ["coord_b", "tutor", "parent", "child", "other"] {
        assert_eq!(w.list(who).await, Vec::<J>::new(), "{who} LISTS ONE");
        let (st, j) = w.call("GET", &format!("{PATH}/{id}"), who, None).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{who} READS ONE: {j}");
        let (st, j) = w.write(who, &id, "complete", "x").await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{who} COMPLETES ONE: {j}");
    }
    let (st, j) = w.write("coord_a", &id, "correct", "x").await;
    assert_eq!(st, StatusCode::CONFLICT, "CORRECTED FIRST: {j}");
    let (st, j) = w.write("coord_a", &id, "complete", "  ").await;
    assert!(st.is_client_error(), "COMPLETED BLANK: {j}");
    let (st, j) = w.write("coord_a", &id, "complete", &"x".repeat(4001)).await;
    assert!(st.is_client_error(), "TOO LONG: {j}");
    let (st, j) = w.write("coord_a", &id, "complete", "Two were late").await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = w.write("manager", &id, "complete", "x").await;
    assert_eq!(st, StatusCode::CONFLICT, "COMPLETED TWICE: {j}");
    w.clock("2026-10-06T08:00:00Z");
    let (st, j) = w.write("manager", &id, "correct", "One was late").await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (_, j) = w
        .call("GET", &format!("{PATH}/{id}"), "coord_a", None)
        .await;
    assert_eq!(j["remarks"], "One was late", "{j}");
    assert_eq!(
        j["completed_by"],
        json!(w.id["coord_a"]),
        "WHO COMPLETED IT IS LOST: {j}"
    );
    let at = j["completed_at"].as_str().unwrap();
    assert!(at.starts_with("2026-10-05"), "{at}");
    let body = json!({ "site_id": w.site_a, "day": "2026-10-06" });
    for who in ["manager", "coord_a", "tutor"] {
        let (st, j) = w.call("POST", PATH, who, Some(body.clone())).await;
        assert_eq!(st, StatusCode::FORBIDDEN, "{who} CREATES ONE: {j}");
    }
    let edit = json!({ "remarks": "y", "version": j["version"] });
    let (st, j) = w
        .call("PATCH", &format!("{PATH}/{id}"), "manager", Some(edit))
        .await;
    assert!(st.is_client_error(), "EDITED: {j}");
    w.done().await;
}

/// The worker opens every school's, whatever fails, says what failed, and does not look again at every round.
#[tokio::test]
async fn the_worker_opens_them_and_says_what_failed() {
    let Some(w) = world().await else { return };
    w.on().await;
    w.clock("2026-10-05T16:00:00Z");
    // The database refuses the school the run comes to first.
    let (bad, good) = (w.site_a.min(w.site_b), w.site_a.max(w.site_b));
    let refuses = format!(
        "CREATE FUNCTION test_refuses() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
           IF NEW.site_id = '{bad}' THEN RAISE EXCEPTION 'refused by the test'; END IF; RETURN NEW; END $$;
         CREATE TRIGGER test_refuses BEFORE INSERT ON daily_reports FOR EACH ROW EXECUTE FUNCTION test_refuses()"
    );
    w.db.exec(&refuses).await;
    for site in [bad, bad, good] {
        w.session((w.tenant, site), "2026-10-05T07:00:00Z", "done")
            .await;
    }
    let jobs = server::worker::Jobs::new(&w.s).unwrap();
    let said = jobs.round().await;
    let count = async || {
        let sql = "SELECT count(*) FROM daily_reports";
        w.db.scalar(sql).await
    };
    assert_eq!(
        count().await,
        1,
        "A SCHOOL THAT FAILED STOPPED THE OTHERS: {said:?}"
    );
    assert!(
        said.len() == 1 && said[0].contains(&bad.to_string()),
        "THE WORKER SAYS OTHERWISE: {said:?}"
    );
    w.db.exec("DROP TRIGGER test_refuses ON daily_reports")
        .await;
    assert_eq!(jobs.round().await, Vec::<String>::new());
    assert_eq!(count().await, 1, "THE WORKER LOOKS AT EVERY ROUND");
    drop(jobs);
    w.done().await;
}

/// What another run opened between this one's look and its write is no failure, and is not opened twice.
#[tokio::test]
async fn two_runs_at_once_open_one() {
    let Some(w) = world().await else { return };
    w.on().await;
    w.at_a("2026-10-05T07:00:00Z", "done").await;
    w.clock("2026-10-05T16:00:00Z");
    // The other run has written it and not finished: this one does not see it, and its own write waits.
    let sql = format!(
        "INSERT INTO daily_reports (tenant_id, id, site_id, day, status)
         VALUES ('{}', '{}', '{}', '2026-10-05', 'to_complete')",
        w.tenant.0,
        Uuid::now_v7(),
        w.site_a
    );
    let held = w.db.hold(&sql).await;
    let s = w.s.clone();
    let t = w.tenant;
    let run = tokio::spawn(async move { s.open_daily_reports(t).await.unwrap() });
    let waits = "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() AND wait_event_type = 'Lock'";
    for _ in 0..200 {
        if w.db.scalar(waits).await > 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    assert!(w.db.scalar(waits).await > 0, "the run never waited");
    held.release().await;
    let r = run.await.unwrap();
    assert_eq!((r.opened, r.failed), (NONE, vec![]), "TWO RUNS AT ONCE");
    w.done().await;
}
