//! Erasing a person (ADR 048), as staff ask for it and the worker does it. Real database, real HTTP router, controlled
//! clock.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use kernel::testkit::TestDb;
use kernel::{EraseAct, KernelError, SystemClock};
use kernel_api::{ActorId, Cause, Clock, RecordId, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::worker::{Jobs, Rounds};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

struct W {
    db: TestDb,
    s: Shared,
    t: TenantId,
    net: Uuid,
    /// Two schools.
    sites: [Uuid; 2],
    /// An administrator of the whole agency.
    admin: Uuid,
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let m = manifest::tutoring();
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let s = Arc::new(AppState {
        kernel: Arc::new(db.kernel_on(clock.clone(), m)),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: m,
        occurrence_blueprint: Arc::new(m.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    let (t, net, admin) = (TenantId(Uuid::new_v4()), Uuid::new_v4(), Uuid::new_v4());
    let sites = [Uuid::new_v4(), Uuid::new_v4()];
    db.add_tenant(t, true).await;
    let units = [(net, None), (sites[0], Some(net)), (sites[1], Some(net))];
    db.add_org(t, &units).await;
    let w = W {
        db,
        s,
        t,
        net,
        sites,
        admin,
    };
    w.seat_admin(admin).await;
    Some(w)
}

impl W {
    /// An admin of the agency (a manager in the pack) who also coordinates it, as `people.erase` asks.
    async fn seat_admin(&self, who: Uuid) {
        for role in ["manager", "coordinator"] {
            self.seat(who, role, self.net, &[self.net]).await;
        }
    }

    async fn seat(&self, who: Uuid, role: &str, unit: Uuid, scope: &[Uuid]) {
        let who = ActorId(who);
        self.db
            .bootstrap_member(self.t, who, unit, role, scope)
            .await;
    }

    async fn record(&self, who: Uuid, site: Uuid) -> Uuid {
        let id = Uuid::new_v4();
        self.db
            .exec(&format!(
                "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id) \
                 VALUES ('{}', '{id}', '{site}', 'Ann', 'Example', 'tutor', '{who}')",
                self.t.0
            ))
            .await;
        id
    }

    /// A tutor of the first school: their actor and their record.
    async fn tutor(&self) -> (Uuid, Uuid) {
        let who = Uuid::new_v4();
        self.seat(who, "tutor", self.sites[0], &[]).await;
        (who, self.record(who, self.sites[0]).await)
    }

    async fn send(&self, by: Uuid, method: &str, path: &str, body: Option<J>) -> (u16, J) {
        let tok = self.s.auth.issue(self.t, ActorId(by), 3600).unwrap();
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {tok}"))
            .header("content-type", "application/json")
            .body(body.map_or(Body::empty(), |j| Body::from(j.to_string())))
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status().as_u16();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    async fn ask(&self, by: Uuid, record: Uuid) -> (u16, J) {
        self.send(by, "POST", &of(record), None).await
    }

    async fn count(&self, sql: &str) -> i64 {
        self.db.scalar(&format!("SELECT count(*) FROM {sql}")).await
    }

    async fn done(self) {
        let W { db, s, .. } = self;
        drop(s);
        db.drop_db().await;
    }
}

fn of(record: Uuid) -> String {
    format!("/v1/records/individual/{record}/erasure")
}

fn code(j: &J) -> &str {
    j["code"].as_str().unwrap_or_default()
}

#[tokio::test]
async fn staff_ask_hold_let_go_and_call_off() {
    let Some(w) = world().await else { return };
    let (_, record) = w.tutor().await;
    let hold = format!("{}/hold", of(record));
    let send = async |method: &str, path: &str, body: Option<J>| {
        let (st, j) = w.send(w.admin, method, path, body).await;
        assert_eq!(st, 200, "{method} {path}: {j}");
        j["request"].clone()
    };
    assert_eq!(send("GET", &of(record), None).await, J::Null);
    let asked = send("POST", &of(record), None).await;
    let day = |k: &str| {
        let at = asked[k].as_str().unwrap_or_default();
        chrono::DateTime::parse_from_rfc3339(at).unwrap_or_else(|e| panic!("{k}: {e}: {asked}"))
    };
    assert_eq!((day("due_at") - day("asked_at")).num_days(), 14);
    assert_eq!(asked["called_off"], false);
    assert_eq!(send("POST", &of(record), None).await, asked);
    assert_eq!(send("GET", &of(record), None).await, asked);

    let (st, j) = w
        .send(w.admin, "POST", &hold, Some(json!({ "reason": " " })))
        .await;
    assert_eq!(
        (st, code(&j)),
        (422, "field.missing"),
        "A STOP WITHOUT A REASON"
    );
    let why = json!({ "reason": "an open complaint" });
    let held = send("POST", &hold, Some(why)).await;
    assert!(
        held["held_at"].is_string() && held["due_at"] == asked["due_at"],
        "{held}"
    );
    let kept = "trail WHERE action = 'erase_hold' AND inputs->>'reason' = 'an open complaint'";
    assert_eq!(w.count(kept).await, 1, "THE REASON OF A STOP IS NOWHERE");
    assert_eq!(send("DELETE", &hold, None).await, asked);
    let off = send("DELETE", &of(record), None).await;
    assert!(
        off["called_off"] == true && off["ended_at"].is_string(),
        "{off}"
    );
    assert_eq!(send("GET", &of(record), None).await, off);
    let (st, j) = w.send(w.admin, "DELETE", &of(record), None).await;
    assert_eq!((st, code(&j)), (409, "erase.not_asked"));
    for (action, n) in [("erase_ask", 2), ("erase_let_go", 1), ("erase_call_off", 1)] {
        let told = format!("trail WHERE action = '{action}' AND record_id = '{record}'");
        assert_eq!(w.count(&told).await, n, "NO TRACE OF {action}");
    }
    w.done().await;
}

/// What the closing refuses is refused to the one who asks, and nothing is written.
#[tokio::test]
async fn a_request_that_would_be_refused_is_refused_at_once() {
    let Some(w) = world().await else { return };
    let (who, record) = w.tutor().await;
    w.db.exec(&format!(
        "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, provider_id, beneficiary_id, \
         starts_on, status) VALUES ('{}', '{}', '{}', 'pair', '{}', '{who}', '{}', DATE '2026-09-01', 'active')",
        w.t.0,
        Uuid::new_v4(),
        w.sites[0],
        Uuid::new_v4(),
        Uuid::new_v4()
    ))
    .await;
    let (_, j) = w.ask(w.admin, record).await;
    assert_eq!(
        code(&j),
        "individual.archive_open_pair",
        "ASKED FOR WHAT CANNOT BE"
    );
    assert_eq!(w.count("erasures").await, 0);
    w.db.exec("UPDATE engagements SET status = 'ended'").await;
    let (st, j) = w.ask(w.admin, record).await;
    assert_eq!(st, 200, "{j}");
    // It was only tried: they work on until it is due.
    let open = format!("memberships WHERE actor_id = '{who}' AND ends_at IS NULL");
    assert_eq!(w.count(&open).await, 1, "ASKING CLOSED THE PERSON");
    w.done().await;
}

/// Only who may erase, all of the person, as themself and not about themself.
#[tokio::test]
async fn who_may_not_erase_the_whole_person_may_ask_nothing() {
    let Some(w) = world().await else { return };
    let (who, record) = w.tutor().await;
    // An administrator of the first school only.
    let local = Uuid::new_v4();
    w.seat(local, "coordinator", w.sites[0], &[w.sites[0]])
        .await;
    let manager = Uuid::new_v4();
    w.seat(manager, "manager", w.net, &[w.net]).await;
    for (by, what) in [(who, "a tutor"), (manager, "a manager")] {
        for method in ["GET", "POST", "DELETE"] {
            let (st, j) = w.send(by, method, &of(record), None).await;
            assert_eq!(st, 404, "{what} MAY {method} AN ERASE: {j}");
        }
    }
    let (st, j) = w.ask(local, record).await;
    assert_eq!(st, 200, "REFUSED TO WHO MAY ERASE: {j}");
    let (st, _) = w.send(local, "DELETE", &of(record), None).await;
    assert_eq!(st, 200);

    // Someone with no role, and a record at each school.
    let plain = Uuid::new_v4();
    let here = w.record(plain, w.sites[0]).await;
    w.record(plain, w.sites[1]).await;
    let (_, j) = w.ask(local, here).await;
    assert_eq!(
        code(&j),
        "membership.beyond_reach",
        "NO ROLE, AND A RECORD OUT OF REACH"
    );

    // A second record at the other school.
    let there = w.record(who, w.sites[1]).await;
    for method in ["GET", "POST"] {
        let (st, j) = w.send(local, method, &of(record), None).await;
        let got = (st, code(&j));
        assert_eq!(
            got,
            (403, "membership.beyond_reach"),
            "A RECORD OUT OF REACH: {method}"
        );
    }
    let gone = format!("DELETE FROM individuals WHERE id = '{there}'");
    w.db.exec(&gone).await;
    // A role there.
    w.seat(who, "tutor", w.sites[1], &[]).await;
    let (_, j) = w.ask(local, record).await;
    assert_eq!(code(&j), "membership.beyond_reach", "A ROLE OUT OF REACH");
    let (st, j) = w.ask(w.admin, record).await;
    assert_eq!(st, 200, "{j}");

    let own = w.record(w.admin, w.sites[0]).await;
    let (st, j) = w.ask(w.admin, own).await;
    assert_eq!(
        (st, code(&j)),
        (403, "erase.not_yourself"),
        "STAFF ERASE THEMSELF"
    );
    let for_other = RequestCtx::on_behalf(w.t, ActorId(w.admin), ActorId(local));
    let kernel = &w.s.kernel;
    for act in [EraseAct::Ask, EraseAct::CallOff] {
        let r = kernel.erase_act(&for_other, "individuals", RecordId(record), &act);
        let r = r.await;
        assert!(
            matches!(&r, Err(KernelError::Refused(r)) if r.code == "erase.as_yourself"),
            "ERASED IN SOMEONE'S NAME: {r:?}"
        );
    }
    // A job that carries the name of an administrator.
    let mut job = RequestCtx::user(w.t, ActorId(w.admin));
    job.cause = Cause::Timer;
    let r = kernel.erase_act(&job, "individuals", RecordId(record), &EraseAct::Ask);
    let r = r.await;
    assert!(
        matches!(&r, Err(KernelError::Refused(r)) if r.code == "erase.as_yourself"),
        "ERASED BY NOBODY: {r:?}"
    );
    w.done().await;
}

#[tokio::test]
async fn the_worker_erases_who_is_due() {
    let Some(w) = world().await else { return };
    let (_, record) = w.tutor().await;
    let (st, j) = w.ask(w.admin, record).await;
    assert_eq!(st, 200, "{j}");
    w.db.exec("UPDATE erasures SET asked_at = asked_at - interval '15 days', due_at = due_at - interval '15 days'")
        .await;

    let jobs = Jobs::new(&w.s).unwrap();
    assert_eq!(jobs.round().await, Vec::<String>::new());
    let left = "individuals WHERE first_name = 'Ann'";
    assert_eq!(w.count(left).await, 0, "THE WORKER ERASES NOBODY");
    // The last look comes an hour after the start.
    let over = "erasures WHERE ended_at IS NOT NULL";
    assert_eq!(w.count(over).await, 0);
    w.db.exec("UPDATE erasures SET started_at = started_at - interval '1 hour', next_at = NULL")
        .await;
    assert_eq!(jobs.round().await, Vec::<String>::new());
    let (st, j) = w.send(w.admin, "GET", &of(record), None).await;
    let e = &j["request"];
    assert!(
        st == 200 && e["ended_at"].is_string() && e["called_off"] == false,
        "{j}"
    );
    let ended = j;
    let (_, j) = w.send(w.admin, "DELETE", &of(record), None).await;
    assert_eq!(code(&j), "erase.not_asked");
    let hold = format!("{}/hold", of(record));
    let why = Some(json!({ "reason": "Ann wrote again" }));
    for (path, body) in [(of(record), None), (hold, why)] {
        let (st, j) = w.send(w.admin, "POST", &path, body).await;
        let got = (st, code(&j));
        assert_eq!(
            got,
            (409, "record.forgotten"),
            "ASKED OF SOMEONE WHO IS GONE"
        );
    }
    let (_, j) = w.send(w.admin, "GET", &of(record), None).await;
    assert_eq!(j, ended);
    drop(jobs);
    w.done().await;
}

/// Every membership of the person counts, ended ones too, and only the reach of a role that may erase.
#[tokio::test]
async fn the_reach_of_another_role_lends_nothing() {
    let Some(w) = world().await else { return };
    let (who, record) = w.tutor().await;
    let local = Uuid::new_v4();
    w.seat(local, "coordinator", w.sites[0], &[w.sites[0]])
        .await;
    w.seat(who, "tutor", w.sites[1], &[]).await;
    w.seat(local, "manager", w.net, &[w.net]).await;
    let (_, j) = w.ask(local, record).await;
    let beyond = "membership.beyond_reach";
    assert_eq!(code(&j), beyond, "THE REACH OF A ROLE THAT MAY NOT ERASE");
    w.db.exec(&format!(
        "UPDATE memberships SET ends_at = now() - interval '1 day' WHERE actor_id = '{who}'"
    ))
    .await;
    let (_, j) = w.ask(local, record).await;
    assert_eq!(code(&j), beyond, "A ROLE THAT ENDED ELSEWHERE");
    let (st, j) = w.ask(w.admin, record).await;
    assert_eq!(st, 200, "{j}");

    // A second record that the local administrator sees as a manager, and may not erase.
    let plain = Uuid::new_v4();
    let here = w.record(plain, w.sites[0]).await;
    let (st, j) = w.ask(local, here).await;
    assert_eq!(st, 200, "NO ROLE AT ALL: {j}");
    w.record(plain, w.sites[1]).await;
    let (_, j) = w.ask(local, here).await;
    assert_eq!(code(&j), beyond, "A RECORD THEY ONLY SEE");
    w.done().await;
}

/// A request made before the record was linked to an account is the person's all the same.
#[tokio::test]
async fn a_request_is_found_after_the_record_was_linked() {
    let Some(w) = world().await else { return };
    let (who, record) = w.tutor().await;
    let link = async |to: &str| {
        let sql = format!("UPDATE individuals SET actor_id = {to} WHERE id = '{record}'");
        w.db.exec(&sql).await;
    };
    link("NULL").await;
    let (st, asked) = w.ask(w.admin, record).await;
    assert_eq!(st, 200, "{asked}");
    link(&format!("'{who}'")).await;
    let (_, j) = w.send(w.admin, "GET", &of(record), None).await;
    assert_eq!(j, asked, "AN ERASE THAT RUNS UNSEEN");
    let (st, j) = w.ask(w.admin, record).await;
    assert_eq!((st, &j), (200, &asked));
    assert_eq!(w.count("erasures").await, 1, "TWO REQUESTS FOR ONE PERSON");
    let (st, j) = w.send(w.admin, "DELETE", &of(record), None).await;
    assert_eq!((st, &j["request"]["called_off"]), (200, &json!(true)));
    w.done().await;
}

/// That an erase is on hold, and why, is for who may erase: not for the person, nor for who only sees the record.
#[tokio::test]
async fn the_history_tells_of_an_erase_only_who_may_ask_for_it() {
    let Some(w) = world().await else { return };
    let (who, record) = w.tutor().await;
    let manager = Uuid::new_v4();
    w.seat(manager, "manager", w.net, &[w.net]).await;
    let hold = format!("{}/hold", of(record));
    let long = json!({ "reason": "x".repeat(501) });
    let (st, j) = w.send(w.admin, "POST", &hold, Some(long)).await;
    assert_eq!(
        (st, code(&j)),
        (422, "field.too_long"),
        "A REASON OF ANY LENGTH"
    );
    let why = json!({ "reason": "an open complaint" });
    let (st, _) = w.send(w.admin, "POST", &hold, Some(why)).await;
    assert_eq!(st, 200);
    let path = format!("/v1/history/individual/{record}");
    let (st, j) = w.send(w.admin, "GET", &path, None).await;
    assert!(
        st == 200 && j.to_string().contains("an open complaint"),
        "{j}"
    );
    for (by, what) in [(who, "the person"), (manager, "a manager")] {
        let (st, j) = w.send(by, "GET", &path, None).await;
        assert_eq!(st, 200, "{what}: {j}");
        assert!(
            !j.to_string().contains("erase_"),
            "{what} READS OF THE HOLD: {j}"
        );
    }
    // Asking after a hold is a first request, and refused for what the erase would be.
    w.db.exec(&format!(
        "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, provider_id, beneficiary_id, \
         starts_on, status) VALUES ('{}', '{}', '{}', 'pair', '{}', '{who}', '{}', DATE '2026-09-01', 'active')",
        w.t.0,
        Uuid::new_v4(),
        w.sites[0],
        Uuid::new_v4(),
        Uuid::new_v4()
    ))
    .await;
    let (_, j) = w.ask(w.admin, record).await;
    let open = "individual.archive_open_pair";
    assert_eq!(code(&j), open, "ASKED ON A HOLD WITHOUT A LOOK");
    w.db.exec("UPDATE engagements SET status = 'ended'").await;
    let (st, asked) = w.ask(w.admin, record).await;
    assert_eq!(st, 200, "{asked}");
    // Asked already: the same answer, whatever has opened since.
    w.db.exec("UPDATE engagements SET status = 'active'").await;
    let (st, j) = w.ask(w.admin, record).await;
    assert_eq!((st, &j), (200, &asked), "ASKED AGAIN, ANOTHER ANSWER");
    // What refused it when it was due is told.
    w.db.exec(
        "UPDATE erasures SET held_at = NULL, held_by = NULL, due_at = now() - interval '1 hour'",
    )
    .await;
    let jobs = Jobs::new(&w.s).unwrap();
    jobs.round().await;
    let (_, j) = w.send(w.admin, "GET", &of(record), None).await;
    assert_eq!(j["request"]["refused"], open, "NOBODY IS TOLD WHY IT WAITS");
    drop(jobs);
    w.done().await;
}

/// What the history tells of a hold is asked as the request is: of the whole person, and not by themself.
#[tokio::test]
async fn the_history_tells_nobody_of_their_own_hold_nor_of_one_beyond_their_reach() {
    let Some(w) = world().await else { return };
    let local = Uuid::new_v4();
    w.seat(local, "coordinator", w.sites[0], &[w.sites[0]])
        .await;
    let own = w.record(local, w.sites[0]).await;
    let (who, record) = w.tutor().await;
    let read = async |record: Uuid| {
        let path = format!("/v1/history/individual/{record}");
        let (st, j) = w.send(local, "GET", &path, None).await;
        assert_eq!(st, 200, "{j}");
        j.to_string()
    };
    for r in [own, record] {
        let why = json!({ "reason": "an open complaint" });
        let hold = format!("{}/hold", of(r));
        let (st, j) = w.send(w.admin, "POST", &hold, Some(why)).await;
        assert_eq!(st, 200, "{j}");
    }
    assert!(
        !read(own).await.contains("erase_"),
        "TOLD THAT THEIR OWN ERASE IS ON HOLD"
    );
    let told = read(record).await;
    assert!(told.contains("an open complaint"), "{told}");
    w.seat(who, "tutor", w.sites[1], &[]).await;
    assert!(
        !read(record).await.contains("erase_"),
        "TOLD OF A PERSON BEYOND THEIR REACH"
    );
    w.done().await;
}

/// The right to erase the whole person is asked again on the day, of whoever asked.
#[tokio::test]
async fn an_erase_goes_no_further_than_whoever_asked_may() {
    let Some(w) = world().await else { return };
    let local = Uuid::new_v4();
    w.seat(local, "coordinator", w.sites[0], &[w.sites[0]])
        .await;
    let jobs = Jobs::new(&w.s).unwrap();
    let now_due = "UPDATE erasures SET due_at = now() - interval '1 hour' WHERE ended_at IS NULL";
    let seen =
        async |record: Uuid| w.send(w.admin, "GET", &of(record), None).await.1["request"].clone();
    let (who, record) = w.tutor().await;
    let (st, asked) = w.ask(local, record).await;
    assert_eq!(st, 200, "{asked}");
    w.seat(who, "tutor", w.sites[1], &[]).await;
    w.db.exec(now_due).await;
    let due = seen(record).await["due_at"].clone();
    jobs.round().await;
    let j = seen(record).await;
    let why = (&j["refused"], &j["started_at"]);
    assert_eq!(
        why,
        (&json!("erase.asked_beyond"), &J::Null),
        "ERASED WHERE WHOEVER ASKED HAS NO SAY"
    );
    let mine = format!("memberships WHERE actor_id = '{who}' AND ends_at IS NULL");
    assert_eq!(w.count(&mine).await, 2, "REFUSED, AND SOMETHING CLOSED");
    // Whoever may asks again: their request now, its date unchanged, at the next round.
    let (st, j) = w.ask(w.admin, record).await;
    assert_eq!(
        (st, &j["request"]["due_at"], &j["request"]["refused"]),
        (200, &due, &J::Null),
        "ASKED AGAIN, ANOTHER WAIT"
    );
    jobs.round().await;
    assert!(
        seen(record).await["started_at"].is_string(),
        "NOBODY CAN TAKE IT OVER"
    );
    // Whoever asked has left: their right went with them.
    let (_, other) = w.tutor().await;
    let (st, j) = w.ask(local, other).await;
    assert_eq!(st, 200, "{j}");
    let left = format!(
        "UPDATE memberships SET ends_at = now() - interval '1 minute' WHERE actor_id = '{local}'"
    );
    w.db.exec(&left).await;
    w.db.exec(now_due).await;
    jobs.round().await;
    let j = seen(other).await;
    assert_eq!(j["refused"], "erase.asked_beyond", "ASKED BY NOBODY: {j}");
    drop(jobs);
    w.done().await;
}

/// A hold on somebody else, whose record is this person's now, holds nothing here and is not theirs to let go.
#[tokio::test]
async fn a_hold_on_somebody_else_stays_theirs() {
    let Some(w) = world().await else { return };
    let (held, first) = w.tutor().await;
    let moved = w.record(held, w.sites[0]).await;
    let (other, theirs) = w.tutor().await;
    let hold = |r: Uuid| format!("{}/hold", of(r));
    let why = json!({ "reason": "an open complaint" });
    let (st, stop) = w.send(w.admin, "POST", &hold(first), Some(why)).await;
    assert_eq!(st, 200, "{stop}");
    let sql = format!("UPDATE individuals SET actor_id = '{other}' WHERE id = '{moved}'");
    w.db.exec(&sql).await;
    let (st, asked) = w.ask(w.admin, theirs).await;
    assert_eq!(st, 200, "{asked}");
    let (st, j) = w.send(w.admin, "DELETE", &hold(theirs), None).await;
    let (_, now) = w.send(w.admin, "GET", &of(first), None).await;
    assert_eq!(now, stop, "A HOLD ENDED THROUGH SOMEBODY ELSE");
    assert_eq!((st, code(&j)), (409, "erase.not_held"));
    let (_, j) = w.send(w.admin, "GET", &of(theirs), None).await;
    assert_eq!(
        j["request"]["held_at"],
        J::Null,
        "TOLD OF THE HOLD ON SOMEBODY ELSE"
    );
    w.done().await;
}

/// A hold put on a record before it was linked keeps a request under the account waiting: it is shown, and let go.
#[tokio::test]
async fn a_hold_from_before_the_link_is_shown_and_let_go() {
    let Some(w) = world().await else { return };
    let (who, record) = w.tutor().await;
    let second = w.record(who, w.sites[0]).await;
    let link = async |to: &str| {
        let sql = format!("UPDATE individuals SET actor_id = {to} WHERE id = '{second}'");
        w.db.exec(&sql).await;
    };
    link("NULL").await;
    let hold = |r: Uuid| format!("{}/hold", of(r));
    let why = json!({ "reason": "an open complaint" });
    let (st, _) = w.send(w.admin, "POST", &hold(second), Some(why)).await;
    assert_eq!(st, 200);
    let (st, asked) = w.ask(w.admin, record).await;
    assert_eq!(
        (st, &asked["request"]["held_at"]),
        (200, &J::Null),
        "THE HOLD OF SOMEBODY ELSE"
    );
    link(&format!("'{who}'")).await;
    for by in ["GET", "POST"] {
        let (_, j) = w.send(w.admin, by, &of(record), None).await;
        let j = &j["request"];
        assert!(
            j["held_at"].is_string() && j["due_at"] == asked["request"]["due_at"],
            "A HOLD NOBODY IS SHOWN: {j}"
        );
    }
    let (st, j) = w.send(w.admin, "DELETE", &hold(record), None).await;
    assert_eq!((st, &j), (200, &asked), "A HOLD NOBODY CAN LET GO");
    let (_, j) = w.send(w.admin, "GET", &of(record), None).await;
    assert_eq!(j, asked);
    w.done().await;
}

/// Told once for each request, in the app and by email, with the day it begins.
#[tokio::test]
async fn the_person_is_told_the_day_unless_it_was_called_off() {
    let Some(w) = world().await else { return };
    let (who, record) = w.tutor().await;
    let jobs = Jobs::new(&w.s).unwrap();
    let told = format!("deliveries WHERE recipient_id = '{who}'");

    // Called off before a worker came.
    for method in ["POST", "DELETE"] {
        let (st, j) = w.send(w.admin, method, &of(record), None).await;
        assert_eq!(st, 200, "{j}");
    }
    assert_eq!(jobs.round().await, Vec::<String>::new());
    assert_eq!(w.count(&told).await, 0, "TOLD OF WHAT WAS CALLED OFF");

    let (_, asked) = w.ask(w.admin, record).await;
    let day = asked["request"]["due_at"].as_str().unwrap_or_default();
    let day = chrono::DateTime::parse_from_rfc3339(day).unwrap();
    assert_eq!(jobs.round().await, Vec::<String>::new());
    let right = format!(
        "{told} AND template = 'message.account.erase_asked' \
         AND (params->>'due_at')::timestamptz = '{}'",
        day.to_rfc3339()
    );
    for channel in ["in_app", "email"] {
        let by = format!("{right} AND channel = '{channel}'");
        assert_eq!(w.count(&by).await, 1, "NOT TOLD THE DAY, {channel}");
    }

    // Asked again, the request and its day are the same.
    let (st, _) = w.ask(w.admin, record).await;
    assert_eq!(st, 200);
    assert_eq!(jobs.round().await, Vec::<String>::new());
    assert_eq!(w.count(&told).await, 2, "TOLD TWICE OF ONE REQUEST");
    drop(jobs);
    w.done().await;
}

const MINE: &str = "/v1/me/erasure";

/// What staff see of a request, as the person sees it.
fn theirs_of(staff: &J) -> J {
    let mut r = staff["request"].clone();
    let shown = r.as_object_mut().expect("a request");
    shown.remove("held_at");
    shown.remove("refused");
    r
}

/// One's own erase: only with a role the agency lists; what staff asked is seen and called off all the same.
#[tokio::test]
async fn a_person_asks_for_themself_where_the_agency_lets_them() {
    let Some(w) = world().await else { return };
    let (who, record) = w.tutor().await;
    let (other, _) = w.tutor().await;
    let mine = async |method: &str| w.send(who, method, MINE, None).await;
    let nothing = json!({ "request": null, "may_ask": false });
    assert_eq!(mine("GET").await, (200, nothing.clone()));
    let (st, j) = mine("POST").await;
    assert_eq!(
        (st, code(&j)),
        (403, "erase.not_offered"),
        "ASKED WHERE NOBODY MAY"
    );
    assert_eq!(w.count("erasures").await, 0);

    // A stop staff put on a person is not theirs to read.
    let hold = format!("{}/hold", of(record));
    let why = json!({ "reason": "an open complaint" });
    let (st, _) = w.send(w.admin, "POST", &hold, Some(why)).await;
    assert_eq!(st, 200);
    assert_eq!(mine("GET").await, (200, nothing), "TOLD OF A STOP");
    let (st, _) = w.send(w.admin, "DELETE", &hold, None).await;
    assert_eq!(st, 200);

    // What staff asked is theirs to see and to call off.
    let (_, asked) = w.ask(w.admin, record).await;
    let (_, seen) = mine("GET").await;
    assert_eq!(
        seen["request"],
        theirs_of(&asked),
        "A REQUEST NOT SHOWN TO WHOM IT IS ABOUT"
    );
    let why = json!({ "reason": "an open complaint" });
    let (_, held) = w.send(w.admin, "POST", &hold, Some(why)).await;
    assert!(held["request"]["held_at"].is_string(), "{held}");
    let (_, seen) = mine("GET").await;
    assert_eq!(
        seen["request"],
        theirs_of(&asked),
        "TOLD THAT IT IS ON HOLD"
    );
    let (st, _) = w.send(w.admin, "DELETE", &hold, None).await;
    assert_eq!(st, 200);
    let (_, theirs) = w.send(other, "GET", MINE, None).await;
    assert_eq!(theirs["request"], J::Null, "SOMEONE ELSE'S REQUEST");
    let (st, j) = w.send(other, "DELETE", MINE, None).await;
    assert_eq!((st, code(&j)), (409, "erase.not_asked"));
    let (st, off) = mine("DELETE").await;
    assert!(st == 200 && off["request"]["called_off"] == true, "{off}");
    let kept = format!(
        "trail WHERE action = 'erase_call_off' AND record_id = '{record}' AND actor_id = '{who}'"
    );
    assert_eq!(w.count(&kept).await, 1, "CALLED OFF WITHOUT A TRACE");

    let set = RequestCtx::user(w.t, ActorId(w.admin));
    let kernel = &w.s.kernel;
    kernel
        .set_tenant_setting(&set, "people.erase_self_roles", json!(["parent"]))
        .await
        .unwrap();
    let (_, j) = mine("POST").await;
    assert_eq!(code(&j), "erase.not_offered", "ANOTHER ROLE IS LISTED");
    let roles = json!(["parent", "tutor"]);
    kernel
        .set_tenant_setting(&set, "people.erase_self_roles", roles)
        .await
        .unwrap();
    assert_eq!(mine("GET").await.1["may_ask"], true);

    // Acting for them is not being them.
    let for_them = RequestCtx::on_behalf(w.t, ActorId(other), ActorId(who));
    let oneself = |r: Result<(), KernelError>| matches!(&r, Err(KernelError::Refused(r)) if r.code == "erase.as_yourself");
    for (how, ctx) in [
        ("IN SOMEONE'S NAME", &for_them),
        ("BY A TIMER", &RequestCtx::system(w.t, Cause::Timer)),
    ] {
        let seen = kernel.own_erase(ctx).await.map(|_| ());
        assert!(oneself(seen), "SEEN {how}");
        let asked = kernel.own_erase_ask(ctx).await.map(|_| ());
        assert!(oneself(asked), "ASKED {how}");
        let off = kernel.own_erase_call_off(ctx).await.map(|_| ());
        assert!(oneself(off), "CALLED OFF {how}");
    }
    let nobody = RequestCtx::user(w.t, ActorId(Uuid::new_v4()));
    let r = kernel.own_erase(&nobody).await;
    assert!(
        matches!(r, Err(KernelError::Forbidden)),
        "A STRANGER'S ACCOUNT: {r:?}"
    );
    // An agency's own policy can close it.
    let policies = &w.s.manifest.policies;
    let closed =
        "@id(\"closed\")\nforbid (principal in Role::\"tutor\", action, resource is Account);";
    let set_to = async |p: &str| kernel.publish_policies(&set, p).await.unwrap();
    set_to(&format!("{policies}\n{closed}\n")).await;
    for method in ["GET", "POST", "DELETE"] {
        assert_eq!(
            mine(method).await.0,
            403,
            "CLOSED BY A POLICY, NOT TO {method}"
        );
    }
    set_to(policies).await;

    let (st, j) = mine("POST").await;
    assert_eq!(st, 200, "{j}");
    assert_eq!(mine("POST").await.1, j, "ASKED TWICE");
    let by =
        format!("erasures WHERE person_id = '{who}' AND asked_by = '{who}' AND ended_at IS NULL");
    assert_eq!(w.count(&by).await, 1);
    let kept = format!(
        "trail WHERE action = 'erase_ask' AND record_id = '{record}' AND actor_id = '{who}'"
    );
    assert!(w.count(&kept).await > 0, "THEIR OWN REQUEST LEFT NO TRACE");
    let jobs = Jobs::new(&w.s).unwrap();
    assert_eq!(jobs.round().await, Vec::<String>::new());
    let told = format!(
        "deliveries WHERE recipient_id = '{who}' AND template = 'message.account.erase_asked'"
    );
    assert_eq!(
        w.count(&told).await,
        2,
        "NOBODY TOLD WHO ASKED FOR THEMSELF"
    );
    drop(jobs);
    w.done().await;
}

/// Asked before the record was linked to their account, it is theirs to see and call off all the same.
#[tokio::test]
async fn ones_own_erase_is_found_after_the_record_was_linked() {
    let Some(w) = world().await else { return };
    let (who, record) = w.tutor().await;
    let link = async |to: &str| {
        let sql = format!("UPDATE individuals SET actor_id = {to} WHERE id = '{record}'");
        w.db.exec(&sql).await;
    };
    link("NULL").await;
    let (_, asked) = w.ask(w.admin, record).await;
    link(&format!("'{who}'")).await;
    let (_, seen) = w.send(who, "GET", MINE, None).await;
    assert_eq!(
        seen["request"],
        theirs_of(&asked),
        "THEIR ERASE RUNS UNSEEN"
    );
    let (st, off) = w.send(who, "DELETE", MINE, None).await;
    assert_eq!(
        (st, &off["request"]["called_off"]),
        (200, &json!(true)),
        "THEIRS, AND THEY CANNOT CALL IT OFF"
    );
    w.done().await;
}

/// A stop from before the record was linked keeps its row under the record: what they ask for themself lands in it, and
/// starts on the day without anybody's right to erase them.
#[tokio::test]
async fn ones_own_request_starts_in_a_row_from_before_the_link() {
    let Some(w) = world().await else { return };
    let set = RequestCtx::user(w.t, ActorId(w.admin));
    let roles = json!(["tutor"]);
    w.s.kernel
        .set_tenant_setting(&set, "people.erase_self_roles", roles)
        .await
        .unwrap();
    let (who, record) = w.tutor().await;
    let link = async |to: &str| {
        let sql = format!("UPDATE individuals SET actor_id = {to} WHERE id = '{record}'");
        w.db.exec(&sql).await;
    };
    link("NULL").await;
    let hold = format!("{}/hold", of(record));
    let why = json!({ "reason": "an open complaint" });
    assert_eq!(w.send(w.admin, "POST", &hold, Some(why)).await.0, 200);
    link(&format!("'{who}'")).await;
    let (st, j) = w.send(who, "POST", MINE, None).await;
    assert_eq!(st, 200, "{j}");
    let under = format!("erasures WHERE person_id = '{record}' AND asked_by = '{who}'");
    assert_eq!(w.count(&under).await, 1);
    assert_eq!(w.send(w.admin, "DELETE", &hold, None).await.0, 200);
    w.db.exec("UPDATE erasures SET asked_at = asked_at - interval '15 days', due_at = due_at - interval '15 days'")
        .await;
    let jobs = Jobs::new(&w.s).unwrap();
    jobs.round().await;
    let (_, j) = w.send(w.admin, "GET", &of(record), None).await;
    assert!(
        j["request"]["started_at"].is_string(),
        "THEIR OWN REQUEST NEVER STARTS: {j}"
    );
    drop(jobs);
    w.done().await;
}

/// Whatever staff do with a hold, before, during and after a request, the person reads the same.
#[tokio::test]
async fn a_hold_changes_nothing_the_person_reads() {
    let Some(w) = world().await else { return };
    let ((held, held_record), (free, free_record)) = (w.tutor().await, w.tutor().await);
    let hold = format!("{}/hold", of(held_record));
    let stop = async || {
        let why = json!({ "reason": "an open complaint" });
        assert_eq!(w.send(w.admin, "POST", &hold, Some(why)).await.0, 200);
    };
    let let_go = async || assert_eq!(w.send(w.admin, "DELETE", &hold, None).await.0, 200);
    // The times differ between the two, so only which of them are there is compared.
    let same = async |step: &str, method: &str| {
        let mut seen = vec![];
        for who in [held, free] {
            let (st, mut j) = w.send(who, method, MINE, None).await;
            if let Some(r) = j["request"].as_object_mut() {
                r.retain(|_, v| !v.is_null());
                r.values_mut()
                    .filter(|v| v.is_string())
                    .for_each(|v| *v = json!("a time"));
            }
            seen.push((st, j));
        }
        assert_eq!(seen[0], seen[1], "THE PERSON CAN TELL OF A HOLD, {step}");
    };
    stop().await;
    same("before a request", "GET").await;
    for record in [held_record, free_record] {
        assert_eq!(w.ask(w.admin, record).await.0, 200);
    }
    same("waiting", "GET").await;
    w.db.exec("UPDATE erasures SET refused = 'erase.asked_twice', refused_at = now() WHERE held_at IS NOT NULL")
        .await;
    same("refused when due", "GET").await;
    same("calling off", "DELETE").await;
    same("called off", "GET").await;
    let_go().await;
    same("let go", "GET").await;
    stop().await;
    same("held after", "GET").await;
    w.done().await;
}

/// What would refuse the erase refuses one's own request too.
#[tokio::test]
async fn the_last_administrator_does_not_erase_themself() {
    let Some(w) = world().await else { return };
    let set = RequestCtx::user(w.t, ActorId(w.admin));
    let roles = json!(["coordinator", "manager"]);
    w.s.kernel
        .set_tenant_setting(&set, "people.erase_self_roles", roles)
        .await
        .unwrap();
    let (st, j) = w.send(w.admin, "POST", MINE, None).await;
    assert!(st == 409, "THE LAST ADMINISTRATOR LEFT: {st} {j}");
    assert_eq!(w.count("erasures").await, 0);
    let second = Uuid::new_v4();
    w.seat_admin(second).await;
    let (st, j) = w.send(w.admin, "POST", MINE, None).await;
    assert_eq!(st, 200, "{j}");
    // Called off, and alone again: asked anew, it is looked at anew. A stop staff put meanwhile changes nothing.
    assert_eq!(w.send(w.admin, "DELETE", MINE, None).await.0, 200);
    w.db.exec(&format!(
        "UPDATE memberships SET ends_at = now() WHERE actor_id = '{second}'"
    ))
    .await;
    let (st, j) = w.send(w.admin, "POST", MINE, None).await;
    assert!(st == 409, "NOT LOOKED AT AGAIN: {st} {j}");
    w.db.exec(&format!(
        "INSERT INTO erasures (tenant_id, id, person_id, held_by, held_at) \
         VALUES ('{}', gen_random_uuid(), '{}', '{second}', now())",
        w.t.0, w.admin
    ))
    .await;
    let (st, j) = w.send(w.admin, "POST", MINE, None).await;
    assert!(st == 409, "A STOP TAKEN FOR A REQUEST: {st} {j}");
    // With no record of theirs, the trail of the request tells.
    let kept = "trail WHERE action = 'erase_ask' AND entity = 'erasures'";
    assert_eq!(w.count(kept).await, 1, "NO TRACE WITHOUT A RECORD");
    w.done().await;
}

/// The run that told them and a message that did not leave say what the history hides: only who may erase reads them.
#[tokio::test]
async fn what_told_the_person_is_read_by_who_may_erase_them() {
    let Some(w) = world().await else { return };
    let (_, record) = w.tutor().await;
    let manager = Uuid::new_v4();
    w.seat(manager, "manager", w.net, &[w.net]).await;
    let (st, j) = w.ask(w.admin, record).await;
    assert_eq!(st, 200, "{j}");
    let planned = format!("jobs WHERE record_id = '{record}'");
    assert_eq!(
        w.count(&planned).await,
        1,
        "AN ERASE STARTS OTHER AUTOMATIONS"
    );
    let by = format!("{planned} AND event->>'actor' = '{}'", w.admin);
    assert_eq!(w.count(&by).await, 1, "NOBODY KNOWS WHO ASKED");
    let jobs = Jobs::new(&w.s).unwrap();
    assert_eq!(jobs.round().await, Vec::<String>::new());
    // They have no address, so the email did not leave.
    let history = format!("/v1/history/individual/{record}");
    // The history names the automation, the message its template.
    let names = ["tell_of_erase", "erase_asked"];
    for (path, name) in [
        (history.as_str(), names[0]),
        ("/v1/messages/failed", names[1]),
    ] {
        let (st, j) = w.send(w.admin, "GET", path, None).await;
        assert!(st == 200 && j.to_string().contains(name), "{path}: {j}");
        let (st, j) = w.send(manager, "GET", path, None).await;
        assert_eq!(st, 200, "{path}: {j}");
        assert!(
            !names.iter().any(|n| j.to_string().contains(n)),
            "A MANAGER READS OF AN ERASE, {path}: {j}"
        );
    }
    drop(jobs);
    w.done().await;
}

/// Asked while the record had no account: they are told as soon as it has one, whether the job ran before or not.
#[tokio::test]
async fn who_gets_an_account_later_is_told_then() {
    let Some(w) = world().await else { return };
    let jobs = Jobs::new(&w.s).unwrap();
    for ran in [false, true] {
        let (who, record) = w.tutor().await;
        w.db.exec(&format!(
            "UPDATE individuals SET actor_id = NULL WHERE id = '{record}'"
        ))
        .await;
        let (st, j) = w.ask(w.admin, record).await;
        assert_eq!(st, 200, "{j}");
        if ran {
            assert_eq!(jobs.round().await, Vec::<String>::new());
        }
        let path = format!("/v1/records/individual/{record}");
        let (_, cur) = w.send(w.admin, "GET", &path, None).await;
        let set = json!({ "actor_id": who, "version": cur["version"] });
        let (st, j) = w.send(w.admin, "PATCH", &path, Some(set)).await;
        assert_eq!(st, 200, "{j}");
        assert_eq!(jobs.round().await, Vec::<String>::new());
        let told = format!("deliveries WHERE recipient_id = '{who}' AND channel = 'in_app'");
        let got = w.count(&told).await;
        assert!(got > 0, "ERASED WITHOUT A WORD, the job ran before: {ran}");
        assert_eq!(got, 1, "TOLD ONCE MORE FOR THE ACCOUNT");
    }
    drop(jobs);
    w.done().await;
}

/// The request is called off while the job that tells of it is writing: the call waits, then takes the messages back.
#[tokio::test]
async fn a_request_called_off_during_the_job_tells_nobody() {
    let Some(w) = world().await else { return };
    let (who, record) = w.tutor().await;
    w.ask(w.admin, record).await;
    w.db.exec(
        "CREATE FUNCTION slow_write() RETURNS trigger LANGUAGE plpgsql AS \
         $$ BEGIN PERFORM pg_sleep(2); RETURN NEW; END $$",
    )
    .await;
    w.db.exec(
        "CREATE TRIGGER slow_write BEFORE INSERT ON deliveries \
         FOR EACH STATEMENT EXECUTE FUNCTION slow_write()",
    )
    .await;
    let runner = w.s.runner().unwrap();
    let path = of(record);
    let ((st, j), ()) = tokio::join!(
        async {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            w.send(w.admin, "DELETE", &path, None).await
        },
        async { drop(runner.run_all().await) }
    );
    assert_eq!(
        (st, &j["request"]["called_off"]),
        (200, &json!(true)),
        "{j}"
    );
    let told = format!("deliveries WHERE recipient_id = '{who}'");
    assert_eq!(
        w.count(&told).await,
        0,
        "TOLD OF WHAT WAS CALLED OFF MEANWHILE"
    );
    w.done().await;
}

/// A message that waits is taken back with the request.
#[tokio::test]
async fn a_request_called_off_takes_its_messages_back() {
    let Some(w) = world().await else { return };
    let (who, record) = w.tutor().await;
    w.ask(w.admin, record).await;
    w.s.runner().unwrap().run_all().await;
    let waits = format!("deliveries WHERE recipient_id = '{who}'");
    assert_eq!(w.count(&waits).await, 2);
    // Another message about them stays, and one that has left does too.
    w.db.exec(&format!(
        "UPDATE deliveries SET flow = 'other' WHERE recipient_id = '{who}' AND channel = 'email'"
    ))
    .await;
    let (st, _) = w.send(w.admin, "DELETE", &of(record), None).await;
    assert_eq!(st, 200);
    let left = format!("{waits} AND flow <> 'other'");
    assert_eq!(
        w.count(&left).await,
        0,
        "TOLD OF WHAT IS CALLED OFF ALREADY"
    );
    assert_eq!(w.count(&waits).await, 1, "ANOTHER MESSAGE WENT WITH IT");
    let (sent, theirs) = w.tutor().await;
    w.ask(w.admin, theirs).await;
    w.s.runner().unwrap().run_all().await;
    w.db.exec(&format!(
        "UPDATE deliveries SET state = 'sent', sent_at = now() WHERE recipient_id = '{sent}' AND channel = 'in_app'"
    ))
    .await;
    w.send(w.admin, "DELETE", &of(theirs), None).await;
    let theirs = format!("deliveries WHERE recipient_id = '{sent}'");
    assert_eq!(w.count(&theirs).await, 1, "WHAT WAS SENT IS TAKEN BACK");
    // Asked anew and started before the worker came: too late to tell.
    w.ask(w.admin, record).await;
    w.db.exec("UPDATE erasures SET started_at = due_at WHERE ended_at IS NULL")
        .await;
    w.s.runner().unwrap().run_all().await;
    assert_eq!(w.count(&left).await, 0, "TOLD OF THE DAY AFTER IT CAME");
    w.done().await;
}
