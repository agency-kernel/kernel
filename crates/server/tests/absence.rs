//! Absence justification on a remote tutorial (f-absence-justify): the provider answers "did the session take
//! place", once and within the window; staff answer or correct at any time, or let the provider answer again. Who may
//! run the commands is Cedar's (the session's provider and the coordinators of its site, as for any session edit).

#![cfg(feature = "testkit")]

use std::collections::BTreeMap;
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use chrono::{DateTime, TimeDelta, Utc};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{
    ActorId, Clock, ListQuery, Op, Record, RecordId, Records, RequestCtx, TenantId, Uuid, Value,
};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

/// The states an answer settles or reopens.
const STATES: [&str; 4] = ["beneficiary_absent", "provider_absent", "missed", "done"];

/// `tutor`, `coord_a`, `parent` and `child` are at site A; `parent` has legal authority for `child`; `admin`
/// is over the whole agency.
const PEOPLE: [&str; 5] = ["tutor", "coord_a", "parent", "child", "admin"];

struct W {
    s: Shared,
    db: Arc<TestDb>,
    tenant: TenantId,
    site: Uuid,
    tok: BTreeMap<&'static str, String>,
    id: BTreeMap<&'static str, Uuid>,
}

async fn world() -> Option<W> {
    Some(agency(Arc::new(TestDb::new().await?)).await)
}

/// One agency with its people in `db`.
async fn agency(db: Arc<TestDb>) -> W {
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org_named(
        tenant,
        &[(net, None, "Network"), (site, Some(net), "North site")],
    )
    .await;
    let id: BTreeMap<&'static str, Uuid> = PEOPLE.iter().map(|k| (*k, Uuid::new_v4())).collect();
    for (who, role, scope) in [
        ("tutor", "tutor", vec![]),
        ("coord_a", "coordinator", vec![site]),
        ("parent", "parent", vec![]),
        ("child", "learner", vec![]),
        ("admin", "coordinator", vec![net]),
        ("admin", "manager", vec![net]),
    ] {
        db.bootstrap_member(tenant, ActorId(id[who]), site, role, &scope)
            .await;
    }
    db.exec(&format!(
        "UPDATE memberships SET children = '[\"{}\"]' WHERE tenant_id = '{}' AND actor_id = '{}'",
        id["child"], tenant.0, id["parent"]
    ))
    .await;
    let man = manifest::tutoring();
    // Runs the timers that are due (`/test/timers/run`).
    db.bootstrap_member(tenant, ActorId(id["coord_a"]), net, "test_admin", &[net])
        .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let s = Arc::new(AppState {
        kernel: Arc::new(db.kernel_on(clock.clone(), man)),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        test_clock,
        edge: Default::default(),
    });
    let tok = PEOPLE
        .iter()
        .map(|w| (*w, s.auth.issue(tenant, ActorId(id[w]), 3600).unwrap()))
        .collect();
    W {
        s,
        db,
        tenant,
        site,
        tok,
        id,
    }
}

impl W {
    async fn call(&self, path: &str, who: &str, body: J) -> (StatusCode, J) {
        let req = Request::builder()
            .method("POST")
            .uri(path)
            .header("authorization", format!("Bearer {}", self.tok[who]))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    /// Runs `command` on `occ` as `who`: the status, and the record when it ran or the refusal's code.
    async fn run(&self, occ: Uuid, command: &str, who: &str, inputs: J) -> (u16, J) {
        let path = format!("/v1/commands/occurrences/{occ}/{command}");
        let (s, j) = self.call(&path, who, json!({ "inputs": inputs })).await;
        let out = if s.is_success() {
            j["record"].clone()
        } else {
            j["code"].clone()
        };
        (s.as_u16(), out)
    }

    /// A tutorial of `tutor` for `child` at the site, ended `ago` before now, in `mode`, put in `status` directly
    /// (what its end-of-session timer does; not under test here).
    async fn session(&self, mode: &str, ago: TimeDelta, status: &str) -> Uuid {
        let ends: DateTime<Utc> = Utc::now() - ago;
        let occ = self
            .s
            .kernel
            .create(
                &RequestCtx::user(self.tenant, ActorId(self.id["coord_a"])),
                "occurrences",
                Record::from([
                    ("site_id".into(), Value::Uuid(self.site)),
                    ("provider_id".into(), Value::Uuid(self.id["tutor"])),
                    ("beneficiary_id".into(), Value::Uuid(self.id["child"])),
                    ("title".into(), Value::Text("Maths".into())),
                    ("delivery_mode".into(), Value::Text(mode.into())),
                    ("starts_at".into(), Value::Time(ends - TimeDelta::hours(1))),
                    ("ends_at".into(), Value::Time(ends)),
                    ("time_zone".into(), Value::Text("Europe/Paris".into())),
                ]),
            )
            .await
            .expect("occurrence");
        let Value::Uuid(id) = occ["id"] else {
            unreachable!()
        };
        self.put(id, status).await;
        id
    }

    async fn put(&self, occ: Uuid, status: &str) {
        self.db
            .exec(&format!(
                "UPDATE occurrences SET status = '{status}' WHERE tenant_id = '{}' AND id = '{occ}'",
                self.tenant.0
            ))
            .await;
    }

    /// The session ended `ago` before now (its start an hour earlier).
    async fn end(&self, occ: Uuid, ago: TimeDelta) {
        let ends = Utc::now() - ago;
        self.db
            .exec(&format!(
                "UPDATE occurrences SET starts_at = '{}', ends_at = '{}' WHERE id = '{occ}'",
                (ends - TimeDelta::hours(1)).to_rfc3339(),
                ends.to_rfc3339()
            ))
            .await;
    }

    /// The commands `who` is offered on the session.
    async fn can(&self, occ: Uuid, who: &str) -> J {
        let ctx = RequestCtx::user(self.tenant, ActorId(self.id[who]));
        let k = &self.s.kernel;
        let row = k.get(&ctx, "occurrences", RecordId(occ)).await.unwrap();
        json!(k.record_permits(&ctx, "occurrences", &row).await.unwrap())
    }

    /// The agency's justification window.
    async fn window(&self, minutes: i64) {
        let ctx = RequestCtx::user(self.tenant, ActorId(self.id["admin"]));
        self.s
            .kernel
            .set_tenant_setting(&ctx, "occurrence.justify_window_minutes", json!(minutes))
            .await
            .expect("setting");
    }

    /// The session's history as `who` reads it over HTTP.
    async fn history(&self, occ: Uuid, who: &str) -> J {
        let req = Request::builder()
            .uri(format!("/v1/history/occurrence/{occ}"))
            .header("authorization", format!("Bearer {}", self.tok[who]))
            .body(Body::empty())
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        assert_eq!(resp.status(), 200, "{who} reads the history");
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        serde_json::from_slice(&bytes).unwrap()
    }

    /// The session's justification flag, as staff read it.
    async fn flag(&self, occ: Uuid) -> J {
        let ctx = RequestCtx::user(self.tenant, ActorId(self.id["coord_a"]));
        let r = self.s.kernel.get(&ctx, "occurrences", RecordId(occ)).await;
        match &r.expect("occurrence")["justification"] {
            Value::Text(t) => json!(t),
            _ => J::Null,
        }
    }

    /// Is the session's report asked for (its `has_report`, which the message follows)?
    async fn asked(&self, occ: Uuid) -> bool {
        let ctx = RequestCtx::user(self.tenant, ActorId(self.id["coord_a"]));
        let r = self.s.kernel.get(&ctx, "occurrences", RecordId(occ)).await;
        r.expect("occurrence")["has_report"] == Value::Bool(true)
    }

    async fn derive(&self) {
        let (s, j) = self.call("/test/timers/run", "coord_a", json!({})).await;
        assert_eq!((s, &j["jobs"]["dead"]), (StatusCode::OK, &json!(0)), "{j}");
    }

    async fn reports(&self, occ: Uuid) -> usize {
        let ctx = RequestCtx::user(self.tenant, ActorId(self.id["coord_a"]));
        let q = ListQuery::default().filter("occurrence_id", Op::Eq, Value::Uuid(occ));
        let rows = self.s.kernel.list(&ctx, "reports", q).await;
        rows.expect("reports").len()
    }
}

/// Every way to answer, with inputs that suit it.
const ANSWERS: [(&str, &str); 4] = [
    ("confirm_held", "{}"),
    ("absent_beneficiary", r#"{"reason":"illness"}"#),
    ("absent_provider", r#"{"reason":"illness"}"#),
    ("absent_both", r#"{"reason":"illness"}"#),
];

fn ill() -> J {
    json!({ "reason": "illness" })
}

#[tokio::test]
async fn an_absence_is_justified_once_by_its_provider() {
    let Some(w) = world().await else { return };
    // The video room saw only the pupil; the tutor says the pupil was absent, with a reason.
    let occ = w
        .session("remote", TimeDelta::hours(2), "provider_absent")
        .await;
    assert_eq!(w.flag(occ).await, "to_justify", "an absence has no flag");
    let (s, r) = w.run(occ, "absent_beneficiary", "tutor", ill()).await;
    assert_eq!(s, 200, "{r}");
    assert_eq!(
        (&r["status"], &r["absent_party"], &r["absence_reason"]),
        (
            &json!("beneficiary_absent"),
            &json!("beneficiary"),
            &json!("illness")
        )
    );
    assert!(r["justified_at"].is_string(), "{r}");
    assert_eq!(w.flag(occ).await, "justified");
    // Once: a second answer, of any kind, is refused.
    for (command, inputs) in ANSWERS {
        assert_eq!(
            w.run(occ, command, "tutor", serde_json::from_str(inputs).unwrap())
                .await,
            (409, json!("occurrence.already_justified")),
            "the tutor answers twice"
        );
    }
    let other = w.session("remote", TimeDelta::hours(5), "missed").await;
    let (s, r) = w
        .run(other, "absent_both", "tutor", json!({ "reason": "other" }))
        .await;
    assert_eq!(
        (s, &r["status"], &r["absent_party"]),
        (200, &json!("missed"), &json!("both"))
    );
    // A parent never answers for the session.
    let third = w.session("remote", TimeDelta::hours(8), "missed").await;
    assert_eq!(
        w.run(third, "absent_provider", "parent", ill()).await.0,
        403,
        "a parent justifies the tutor's absence"
    );
}

#[tokio::test]
async fn an_absence_is_justified_within_the_window_on_a_remote_tutorial_only() {
    let Some(w) = world().await else { return };
    // The window is seven days: five minutes past it is over, five minutes before it is open.
    let (week, edge) = (TimeDelta::days(7), TimeDelta::minutes(5));
    let late = w.session("remote", week + edge, "beneficiary_absent").await;
    let on_site = w
        .session("in_person", TimeDelta::hours(2), "beneficiary_absent")
        .await;
    for (command, inputs) in ANSWERS {
        let inputs: J = serde_json::from_str(inputs).unwrap();
        assert_eq!(
            w.run(late, command, "tutor", inputs.clone()).await,
            (409, json!("occurrence.justify_window_closed")),
            "the tutor justifies after the window"
        );
        // An in-person session is settled on site, not justified this way, whoever asks.
        assert_eq!(
            w.run(on_site, command, "coord_a", inputs).await,
            (409, json!("occurrence.not_remote")),
            "an in-person session is justified"
        );
    }
    assert_eq!(w.flag(on_site).await, J::Null);
    for state in STATES {
        w.put(on_site, state).await;
        let command = format!("allow_rejustify_{state}");
        assert_eq!(
            w.run(on_site, &command, "coord_a", json!({})).await,
            (409, json!("occurrence.not_remote")),
            "an in-person session is reopened: {state}"
        );
    }
    // Out of the way: the tutor's next session is at nearly the same time.
    w.put(late, "cancelled").await;
    let in_time = w.session("remote", week - edge, "missed").await;
    assert_eq!(
        w.run(in_time, "absent_beneficiary", "tutor", ill()).await.0,
        200
    );
}

#[tokio::test]
async fn staff_correct_an_answer_or_ask_for_another() {
    let Some(w) = world().await else { return };
    let occ = w
        .session("remote", TimeDelta::days(8), "provider_absent")
        .await;
    // The provider cannot reopen their own session, before or after an answer.
    assert_eq!(
        w.run(occ, "allow_rejustify_provider_absent", "tutor", json!({}))
            .await,
        (409, json!("occurrence.own_session")),
        "a tutor reopens their own justification"
    );
    // Staff answer after the window, and correct what was answered.
    let (s, r) = w.run(occ, "absent_provider", "coord_a", ill()).await;
    assert_eq!((s, &r["absent_party"]), (200, &json!("provider")), "{r}");
    let (s, r) = w.run(occ, "absent_beneficiary", "coord_a", ill()).await;
    assert_eq!((s, &r["absent_party"]), (200, &json!("beneficiary")), "{r}");
    // Reopened, in each state: the flag asks again, the provider answers once more, and that closes it.
    for (n, state) in STATES.into_iter().enumerate() {
        let ago = TimeDelta::days(9 + n as i64);
        let occ = w.session("remote", ago, state).await;
        assert_eq!(w.run(occ, "absent_both", "coord_a", ill()).await.0, 200);
        w.put(occ, state).await;
        let command = format!("allow_rejustify_{state}");
        assert_eq!(
            w.run(occ, &command, "tutor", json!({})).await,
            (409, json!("occurrence.own_session")),
            "a tutor reopens their own session: {state}"
        );
        let (s, r) = w.run(occ, &command, "coord_a", json!({})).await;
        assert_eq!((s, &r["status"]), (200, &json!(state)), "{r}");
        assert_eq!(w.flag(occ).await, "to_justify");
        let (s, r) = w.run(occ, "confirm_held", "tutor", json!({})).await;
        assert_eq!(
            (s, &r["status"], &r["absent_party"], &r["absence_reason"]),
            (200, &json!("done"), &J::Null, &J::Null),
            "a reopened answer is refused"
        );
        assert_eq!(
            w.run(occ, "absent_both", "tutor", ill()).await,
            (409, json!("occurrence.already_justified")),
            "an allowance is used twice"
        );
        assert_eq!(w.flag(occ).await, "justified");
    }
}

#[tokio::test]
async fn the_lists_filter_on_the_justification() {
    let Some(w) = world().await else { return };
    let open = w.session("remote", TimeDelta::hours(2), "missed").await;
    let answered = w.session("remote", TimeDelta::hours(5), "missed").await;
    let held = w.session("remote", TimeDelta::hours(8), "done").await;
    let on_site = w.session("in_person", TimeDelta::hours(11), "missed").await;
    assert_eq!(w.run(answered, "absent_both", "tutor", ill()).await.0, 200);
    for (value, want) in [("to_justify", open), ("justified", answered)] {
        let q = ListQuery::default().filter("justification", Op::Eq, Value::Text(value.into()));
        let ctx = RequestCtx::user(w.tenant, ActorId(w.id["tutor"]));
        let got = w.s.kernel.list(&ctx, "occurrences", q).await.expect("list");
        let ids: Vec<_> = got.iter().map(|r| r["id"].clone()).collect();
        assert_eq!(ids, [Value::Uuid(want)], "the {value} list");
    }
    assert_eq!(w.flag(held).await, J::Null);
    assert_eq!(w.flag(on_site).await, J::Null);
}

#[tokio::test]
async fn an_answer_that_the_session_took_place_opens_its_report_once() {
    let Some(w) = world().await else { return };
    let occ = w
        .session("remote", TimeDelta::hours(2), "provider_absent")
        .await;
    let absent = w.session("remote", TimeDelta::hours(5), "missed").await;
    // The timers planned at creation run first: what follows comes from the answers alone.
    w.derive().await;
    assert_eq!(w.run(absent, "absent_both", "tutor", ill()).await.0, 200);
    assert_eq!(w.run(occ, "confirm_held", "tutor", json!({})).await.0, 200);
    // Settled with no answer and no clock (an import): its late timer opens nothing.
    let settled = w.session("remote", TimeDelta::hours(8), "done").await;
    w.derive().await;
    assert_eq!(
        w.reports(settled).await,
        0,
        "an unanswered session opens one"
    );
    assert_eq!(w.reports(occ).await, 1, "a session held has no report");
    assert!(w.asked(occ).await, "its tutor is not asked for the report");
    assert!(!w.asked(absent).await, "asked for a report nobody has");
    assert_eq!(w.reports(absent).await, 0, "a missed session has a report");
    // Corrected by staff to an absence and back: still one.
    assert_eq!(
        w.run(occ, "confirm_held", "coord_a", json!({})).await.0,
        200
    );
    w.derive().await;
    assert_eq!(w.reports(occ).await, 1);
}

/// Who may not edit the session answers nothing for it: another tutor of the agency, and another agency's staff.
#[tokio::test]
async fn only_those_who_may_edit_the_session_answer_for_it() {
    let Some(mut w) = world().await else { return };
    let occ = w.session("remote", TimeDelta::hours(2), "missed").await;
    let (other, net, site) = (TenantId(Uuid::new_v4()), Uuid::new_v4(), Uuid::new_v4());
    w.db.add_tenant(other, true).await;
    w.db.add_org(other, &[(net, None), (site, Some(net))]).await;
    for (who, tenant, at, role, scope) in [
        ("other tutor", w.tenant, w.site, "tutor", vec![]),
        ("other agency", other, net, "coordinator", vec![net]),
    ] {
        let actor = ActorId(Uuid::new_v4());
        w.db.bootstrap_member(tenant, actor, at, role, &scope).await;
        w.tok
            .insert(who, w.s.auth.issue(tenant, actor, 3600).unwrap());
    }
    for who in ["other tutor", "other agency"] {
        for (command, inputs) in ANSWERS {
            let inputs = serde_json::from_str(inputs).unwrap();
            assert_eq!(
                w.run(occ, command, who, inputs).await.0,
                404,
                "{who} answers for a session they cannot see"
            );
        }
        let reopen = w.run(occ, "allow_rejustify_missed", who, json!({})).await;
        assert_eq!(reopen.0, 404, "{who} reopens a session they cannot see");
    }
    assert_eq!(w.flag(occ).await, "to_justify");
}

/// Staff take back the permission to answer again, in each state, until the provider has used it: the answer given
/// stands, the flag asks no more, and there is nothing left to take back.
#[tokio::test]
async fn staff_take_back_the_permission_to_answer_again() {
    let Some(w) = world().await else { return };
    for (n, state) in STATES.into_iter().enumerate() {
        let ago = TimeDelta::days(9 + n as i64);
        let occ = w.session("remote", ago, state).await;
        assert_eq!(w.run(occ, "absent_both", "coord_a", ill()).await.0, 200);
        w.put(occ, state).await;
        let allow = format!("allow_rejustify_{state}");
        let withdraw = format!("withdraw_rejustify_{state}");
        let closed = (409, json!("occurrence.rejustify_not_open"));
        assert_eq!(
            w.run(occ, &withdraw, "coord_a", json!({})).await,
            closed,
            "NOTHING TO TAKE BACK: {state}"
        );
        assert_eq!(w.run(occ, &allow, "coord_a", json!({})).await.0, 200);
        assert_eq!(
            w.run(occ, &withdraw, "tutor", json!({})).await,
            (409, json!("occurrence.own_session")),
            "A TUTOR TAKES IT BACK ON THEIR OWN SESSION: {state}"
        );
        let (s, r) = w.run(occ, &withdraw, "coord_a", json!({})).await;
        assert_eq!((s, &r["status"]), (200, &json!(state)), "{r}");
        assert_eq!(w.flag(occ).await, "justified", "{state}");
        assert_eq!(
            w.run(occ, "confirm_held", "tutor", json!({})).await,
            (409, json!("occurrence.already_justified")),
            "A PERMISSION TAKEN BACK STILL OPENS THE ANSWER: {state}"
        );
    }
    let on_site = w.session("in_person", TimeDelta::hours(1), "missed").await;
    assert_eq!(
        w.run(on_site, "withdraw_rejustify_missed", "coord_a", json!({}))
            .await,
        (409, json!("occurrence.not_remote")),
        "AN IN-PERSON SESSION"
    );
}

/// The family reads the session's history, so an answer takes the listed reason and no free text.
#[tokio::test]
async fn an_answer_carries_no_free_text_to_the_family() {
    let Some(w) = world().await else { return };
    let occ = w.session("remote", TimeDelta::hours(2), "missed").await;
    let note = json!({ "reason": "other", "detail": "a private note" });
    for command in ["absent_beneficiary", "absent_provider", "absent_both"] {
        let (s, r) = w.run(occ, command, "tutor", note.clone()).await;
        assert_eq!(s, 422, "{command} takes a free text: {r}");
    }
    let (s, r) = w.run(occ, "absent_beneficiary", "tutor", ill()).await;
    assert_eq!(s, 200, "{r}");
    for who in ["parent", "child"] {
        let read = w.history(occ, who).await.to_string();
        assert!(read.contains("illness"), "{who} reads the reason: {read}");
        assert!(!read.contains("private note"), "{who} reads the free text");
    }
}

/// The window is each agency's (`occurrence.justify_window_minutes`). The command and the row's `_can` flag agree a
/// minute before its end and a minute after; a value above the platform's shortens nothing and lengthens nothing.
#[tokio::test]
async fn each_agency_sets_its_own_window() {
    let Some(a) = world().await else { return };
    let b = agency(a.db.clone()).await;
    let c = agency(a.db.clone()).await;
    for (w, minutes) in [(&b, 24 * 60), (&c, 30 * 24 * 60)] {
        w.window(minutes).await;
    }
    let (day, week) = (TimeDelta::days(1), TimeDelta::days(7));
    for (w, window, what) in [
        (&a, week, "the default window"),
        (&b, day, "a shorter window"),
        (&c, week, "a window above the platform's"),
    ] {
        for (edge, open) in [(-1, true), (1, false)] {
            let occ = w.session("remote", TimeDelta::hours(2), "missed").await;
            w.end(occ, window + TimeDelta::minutes(edge)).await;
            let can = w.can(occ, "tutor").await;
            for command in [
                "confirm_held",
                "absent_beneficiary",
                "absent_provider",
                "absent_both",
            ] {
                assert_eq!(
                    can[command],
                    json!(open),
                    "{what}: {command} offered, {edge} min"
                );
            }
            let want = if open {
                (200, json!("beneficiary_absent"))
            } else {
                (409, json!("occurrence.justify_window_closed"))
            };
            let (s, r) = w.run(occ, "absent_beneficiary", "tutor", ill()).await;
            let got = if s == 200 { r["status"].clone() } else { r };
            assert_eq!((s, got), want, "{what}: justified, {edge} min");
        }
    }
}
