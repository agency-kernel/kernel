//! What an agency declares about the reports of its sessions: when a report opens and for which kinds of session.
//! And when a pupil's feedback does.
//! Real database, real HTTP router, controlled clock.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{
    ActorId, Clock, PortError, Record, RecordId, Records, RequestCtx, TenantId, Uuid, Value,
};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

/// Every message that asks for a report again.
const REMINDERS: [&str; 3] = [
    "message.report.section_overdue",
    "message.report.reminder_first",
    "message.report.reminder_second",
];

struct W {
    db: TestDb,
    s: Shared,
    tenant: TenantId,
    site: Uuid,
    staff: String,
    admin: ActorId,
    tutor: Uuid,
    child: Uuid,
}

async fn world() -> Option<W> {
    let m = manifest::tutoring();
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site, staff) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_org(tenant, &[(net, None), (site, Some(net))]).await;
    for role in ["coordinator", "test_admin"] {
        db.bootstrap_member(tenant, ActorId(staff), net, role, &[net])
            .await;
    }
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let s = Arc::new(AppState {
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
    let admin = ActorId(staff);
    let staff = s.auth.issue(tenant, ActorId(staff), 3600).unwrap();
    let mut w = W {
        db,
        s,
        tenant,
        site,
        staff,
        admin,
        tutor: Uuid::nil(),
        child: Uuid::nil(),
    };
    w.at("2027-01-04T10:00:00Z").await;
    let at = Some(json!({ "site": site }));
    let t = w
        .ok("POST", "/test/scenarios/provider_ready", at.clone())
        .await;
    let f = w.ok("POST", "/test/scenarios/family_with_child", at).await;
    w.tutor = id(&t["tutor"]);
    w.child = id(&f["child"]);
    Some(w)
}

fn id(j: &J) -> Uuid {
    Uuid::parse_str(j.as_str().unwrap_or_else(|| panic!("not a uuid: {j}"))).unwrap()
}

impl W {
    /// A request with a bearer token.
    async fn call(&self, tok: &str, method: &str, path: &str, body: Option<J>) -> (StatusCode, J) {
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {tok}"))
            .header("content-type", "application/json")
            .body(body.map_or(Body::empty(), |j| Body::from(j.to_string())))
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    /// The same as staff, and it goes through.
    async fn ok(&self, method: &str, path: &str, body: Option<J>) -> J {
        let (st, j) = self.call(&self.staff, method, path, body).await;
        assert!(st.is_success(), "{method} {path}: {st} {j}");
        j
    }

    /// The agency's own value of a setting.
    async fn set(&self, key: &str, value: J) {
        let ctx = RequestCtx::user(self.tenant, self.admin);
        self.s
            .kernel
            .set_tenant_setting(&ctx, key, value)
            .await
            .unwrap();
    }

    /// Sets the clock and runs what is due.
    async fn at(&self, now: &str) {
        self.ok("POST", "/test/clock", Some(json!({ "set": now })))
            .await;
        self.run().await;
    }

    async fn run(&self) {
        let j = self.ok("POST", "/test/timers/run", Some(json!({}))).await;
        assert_eq!(j["jobs"]["dead"], json!(0), "{j}");
    }

    /// The same, for a tutor and a pupil of its own.
    async fn session_of_new_people(&self, mut extra: J) -> Uuid {
        let at = Some(json!({ "site": self.site }));
        let t = self
            .ok("POST", "/test/scenarios/provider_ready", at.clone())
            .await;
        let f = self
            .ok("POST", "/test/scenarios/family_with_child", at)
            .await;
        extra["provider_id"] = t["tutor"].clone();
        extra["beneficiary_id"] = f["child"].clone();
        if extra["kind"] == json!("field_event") {
            extra["organisers"] = json!([t["tutor"]]);
        }
        self.session(extra).await
    }

    /// A session on 4 January 2027, 16:00 to 17:00 UTC, with `extra` over an in-person tutorial's fields.
    async fn session(&self, extra: J) -> Uuid {
        let mut b = json!({ "site_id": self.site, "provider_id": self.tutor, "beneficiary_id": self.child,
            "title": "Maths", "starts_at": "2027-01-04T16:00:00Z", "ends_at": "2027-01-04T17:00:00Z",
            "delivery_mode": "in_person" });
        for (k, v) in extra.as_object().unwrap() {
            b[k] = v.clone();
        }
        id(&self.ok("POST", "/v1/occurrences", Some(b)).await["id"])
    }

    /// Puts a party on the session's roster (one-off sessions get theirs from no route yet).
    async fn enrol(&self, session: Uuid, party: Uuid, role: &str) -> Uuid {
        let p = Uuid::new_v4();
        self.db
            .exec(&format!(
                "INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role) \
                 VALUES ('{}', '{p}', '{session}', '{}', '{party}', '{role}')",
                self.tenant.0, self.site
            ))
            .await;
        p
    }

    async fn attendance(&self, participation: Uuid, value: &str) {
        let path = format!("/v1/records/participation/{participation}");
        let row = self.ok("GET", &path, None).await;
        let mut b =
            json!({ "attendance": value, "absence_reason": null, "version": row["version"] });
        if value.starts_with("absent") {
            b["absence_reason"] = json!("illness");
        }
        self.ok("PATCH", &path, Some(b)).await;
    }

    async fn state(&self, session: Uuid) -> String {
        let j = self
            .ok("GET", &format!("/v1/records/occurrence/{session}"), None)
            .await;
        j["status"].as_str().unwrap().into()
    }

    async fn reports(&self, session: Uuid) -> i64 {
        self.db
            .scalar(&format!(
                "SELECT count(*) FROM reports WHERE occurrence_id = '{session}'"
            ))
            .await
    }
}

/// Every state a report may open in.
const EVERY: [&str; 4] = [
    "in_progress",
    "done",
    "beneficiary_absent",
    "provider_absent",
];
const DURING: &str = "2027-01-04T16:30:00Z";
const AFTER: &str = "2027-01-04T20:00:00Z";

/// The states a report opens in are the agency's: one that lists only the tutor's absence gets a report of that and
/// of nothing else; by default a session held has one and a session its tutor missed has none. The tutor is asked for
/// each report that opens and for no other, whatever the kind of session. A cancelled session's state cannot be listed.
#[tokio::test]
async fn a_report_opens_in_the_states_the_agency_lists() {
    let Some(w) = world().await else { return };
    let ctx = RequestCtx::user(w.tenant, w.admin);
    let refused =
        w.s.kernel
            .set_tenant_setting(&ctx, "report.opens_in", json!(["cancelled"]))
            .await;
    assert!(
        matches!(&refused, Err(PortError::Invalid(r)) if r.code == "config.bad_value"),
        "a report cannot be asked for on a cancelled session: {refused:?}"
    );
    // Each kind of session, whether its tutor came, the state it ends in, and its reports: by default, then listed.
    let sessions = [
        ("tutorial", "in_person", true, "done", [1, 0]),
        ("tutorial", "in_person", false, "provider_absent", [0, 1]),
        ("tutorial", "remote", true, "done", [1, 0]),
        ("tutorial", "remote", false, "provider_absent", [0, 1]),
        ("meeting", "in_person", true, "done", [1, 0]),
    ];
    let mut asked = 0;
    for (i, (day, list)) in [
        ("2027-01-05", None),
        ("2027-01-06", Some(json!(["provider_absent"]))),
    ]
    .into_iter()
    .enumerate()
    {
        if let Some(l) = list {
            w.set("report.opens_in", l).await;
        }
        for (kind, mode, came, state, want) in sessions {
            let mut b = json!({ "kind": kind, "delivery_mode": mode,
                "starts_at": format!("{day}T16:00:00Z"), "ends_at": format!("{day}T17:00:00Z") });
            if kind == "meeting" {
                b["meeting_type"] = json!("information");
            }
            let s = w.session_of_new_people(b).await;
            for (role, there) in [("beneficiary", true), ("provider", came)] {
                let p = w.enrol(s, Uuid::new_v4(), role).await;
                if mode == "in_person" {
                    let value = if there { "present" } else { "absent_excused" };
                    w.attendance(p, value).await;
                } else if there {
                    w.db.exec(&format!(
                        "UPDATE participations SET joined_at = '{day}T16:05:00Z' WHERE id = '{p}'"
                    ))
                    .await;
                }
            }
            w.at(&format!("{day}T20:00:00Z")).await;
            assert_eq!(w.state(s).await, state, "{mode} {kind}");
            assert_eq!(
                w.reports(s).await,
                want[i],
                "OPENS IN the listed states: {mode} {kind}, {state}, {day}"
            );
            asked += want[i];
            let j = w.ok("GET", "/test/messages", None).await;
            let of = |m: &&J| m["template"] == json!("message.report.write_now");
            let got = j["items"].as_array().unwrap().iter().filter(of).count();
            assert_eq!(
                got as i64, asked,
                "asked for what opened: {mode} {kind}, {state}, {day}"
            );
        }
    }
}

/// An agency that wants its reports earlier gets each one when the session starts, once; the tutor is asked for it when
/// they are today, at the end, even where the session then turns out to have been missed.
#[tokio::test]
async fn a_report_may_open_while_its_session_is_under_way() {
    let Some(w) = world().await else { return };
    let mut sessions = vec![];
    for tutor in ["present", "absent_excused"] {
        let s = w.session_of_new_people(json!({})).await;
        for (role, value) in [("beneficiary", "present"), ("provider", tutor)] {
            let p = w.enrol(s, Uuid::new_v4(), role).await;
            w.attendance(p, value).await;
        }
        sessions.push(s);
    }
    let asked = async || {
        let j = w.ok("GET", "/test/messages", None).await;
        let of = |m: &&J| m["template"] == json!("message.report.write_now");
        j["items"].as_array().unwrap().iter().filter(of).count()
    };
    w.set("report.opens_in", json!(["in_progress", "done"]))
        .await;
    w.at(DURING).await;
    for s in &sessions {
        assert_eq!(w.state(*s).await, "in_progress");
        assert_eq!(
            w.reports(*s).await,
            1,
            "a report opens when its session starts"
        );
    }
    assert_eq!(
        asked().await,
        0,
        "nobody is asked for a report before the end"
    );
    w.at(AFTER).await;
    for (s, state) in sessions.iter().zip(["done", "provider_absent"]) {
        assert_eq!(w.state(*s).await, state);
        assert_eq!(w.reports(*s).await, 1, "the end opens no second report");
    }
    assert_eq!(
        asked().await,
        1,
        "the tutor who came is asked once, at the end; the other's report is out of sight"
    );
}

/// The kinds of session that have a report: today's by default (a remote meeting has none), the agency's own list
/// once it sets one.
#[tokio::test]
async fn a_report_opens_for_the_kinds_the_agency_lists() {
    let Some(w) = world().await else { return };
    for (day, list, want) in [
        ("2027-01-05", None, [1, 1, 1, 0]),
        ("2027-01-06", Some(json!(["remote_meeting"])), [0, 0, 0, 1]),
        ("2027-01-07", None, [0, 0, 0, 0]),
    ] {
        if let Some(l) = list {
            w.set("report.opens_for", l).await;
        }
        // Listed, and still held to the states the agency lists.
        if day == "2027-01-07" {
            let all = json!(["tutorial", "in_person_meeting", "remote_meeting"]);
            w.set("report.opens_for", all).await;
            w.set("report.opens_in", json!(["provider_absent"])).await;
        }
        let mut sessions = vec![];
        for (kind, mode) in [
            ("tutorial", "in_person"),
            ("tutorial", "remote"),
            ("meeting", "in_person"),
            ("meeting", "remote"),
        ] {
            let mut b = json!({ "kind": kind, "delivery_mode": mode,
                "starts_at": format!("{day}T16:00:00Z"), "ends_at": format!("{day}T17:00:00Z") });
            if kind == "meeting" {
                b["meeting_type"] = json!("information");
            }
            let s = w.session_of_new_people(b).await;
            for role in ["provider", "beneficiary"] {
                let p = w.enrol(s, Uuid::new_v4(), role).await;
                w.db.exec(&format!(
                    "UPDATE participations SET joined_at = '{day}T16:05:00Z', attendance = {} WHERE id = '{p}'",
                    if mode == "remote" { "NULL" } else { "'present'" }
                ))
                .await;
            }
            sessions.push(s);
        }
        w.at(&format!("{day}T20:00:00Z")).await;
        for ((s, n), kind) in sessions.iter().zip(want).zip([
            "tutorial",
            "remote tutorial",
            "meeting on site",
            "remote meeting",
        ]) {
            assert_eq!(w.state(*s).await, "done", "{day}: the {kind} is held");
            assert_eq!(w.reports(*s).await, n, "{day}: the reports of a {kind}");
        }
    }
}

/// A cancelled session opens no report, whatever the agency lists, and its state cannot be listed. One cancelled
/// after its report opened leaves that report as it was: nothing more is written, scored, handed in, signed, opened
/// or asked for, and a list can leave it out.
#[tokio::test]
async fn a_cancelled_session_opens_no_report_and_freezes_an_open_one() {
    let Some(w) = world().await else { return };
    let ctx = RequestCtx::user(w.tenant, w.admin);
    let all = json!(["cancelled"]);
    let refused =
        w.s.kernel
            .set_tenant_setting(&ctx, "report.opens_in", all)
            .await;
    assert!(
        matches!(&refused, Err(PortError::Invalid(r)) if r.code == "config.bad_value"),
        "a report cannot be asked for on a cancelled session: {refused:?}"
    );
    w.set("report.opens_in", json!(EVERY)).await;
    // Nobody is seen in these rooms; what a cancellation takes away is told apart from a report out of sight.
    w.set("report.withheld_in", json!([])).await;
    let cancel = async |s: Uuid| {
        let path = format!("/v1/commands/occurrences/{s}/cancel");
        let why = json!({ "inputs": { "reason": "site_closed" } });
        w.ok("POST", &path, Some(why)).await;
    };
    let early = w.session_of_new_people(json!({})).await;
    cancel(early).await;
    // Two alike, one of them cancelled: what the other still allows tells what the cancellation takes away. They are
    // remote: such a session is under way from its join window on, and may be cancelled until it starts.
    let mut open = vec![];
    for day in ["04", "05"] {
        let s = w
            .session(
                json!({ "delivery_mode": "remote", "starts_at": format!("2027-01-{day}T16:00:00Z"),
                "ends_at": format!("2027-01-{day}T17:00:00Z") }),
            )
            .await;
        w.enrol(s, w.tutor, "provider").await;
        w.enrol(s, w.child, "beneficiary").await;
        w.at(&format!("2027-01-{day}T15:55:00Z")).await;
        let j = w
            .ok("GET", &format!("/v1/occurrences/{s}/report"), None)
            .await;
        let report = id(&j["id"]);
        w.ok("POST", &format!("/v1/reports/{report}/sections"), None)
            .await;
        let row = async |entity: &str| {
            let list = format!("/v1/records/{entity}?f.author_id={}&limit=100", w.tutor);
            let j = w.ok("GET", &list, None).await;
            let rows = j["items"].as_array().unwrap();
            rows.iter()
                .find(|r| r["report_id"] == json!(report))
                .unwrap()["id"]
                .clone()
        };
        let (section, score) = (row("report_section").await, row("report_score").await);
        open.push((s, report, id(&section), id(&score)));
    }
    let tutor = w.s.auth.issue(w.tenant, ActorId(w.tutor), 3600).unwrap();
    let write = async |entity: &str, id: Uuid, mut b: J| {
        let path = format!("/v1/records/{entity}/{id}");
        b["version"] = w.ok("GET", &path, None).await["version"].clone();
        w.call(&tutor, "PATCH", &path, Some(b)).await
    };
    let form = json!({ "subject": "Fractions", "summary": "Halves and quarters", "activities": ["exercises"],
        "rating_overall": 4, "rating_attention": 4, "rating_engagement": 4, "rating_participation": 4,
        "rating_understanding": 4, "rating_focus": 4, "rating_motivation": 4, "rating_autonomy": 4 });
    // Both are ready to hand in, so only the cancellation can stand in the way.
    for (_, _, section, score) in &open {
        let (st, j) = write("report_section", *section, form.clone()).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let (st, j) = write("report_score", *score, json!({ "score": "secure" })).await;
        assert_eq!(st, StatusCode::OK, "{j}");
    }
    cancel(open[1].0).await;
    // Whoever joins after the cancellation opens nothing either: a pupil would add a score row to a section that is
    // there, a tutor of a session with no pupil on its roster a section alone.
    w.enrol(open[1].0, Uuid::new_v4(), "beneficiary").await;
    w.at("2027-01-06T15:30:00Z").await;
    let bare = w
        .session(json!({ "delivery_mode": "remote", "starts_at": "2027-01-06T16:00:00Z", "ends_at": "2027-01-06T17:00:00Z" }))
        .await;
    w.enrol(bare, w.tutor, "provider").await;
    w.at("2027-01-06T15:55:00Z").await;
    let path = format!("/v1/occurrences/{bare}/report");
    let bare_report = id(&w.ok("GET", &path, None).await["id"]);
    let sections = format!("/v1/reports/{bare_report}/sections");
    w.ok("POST", &sections, None).await;
    cancel(bare).await;
    w.enrol(bare, Uuid::new_v4(), "provider").await;
    let (st, j) = w.call(&w.staff, "POST", &sections, None).await;
    let code = j["code"].as_str();
    assert_eq!(
        code,
        Some("occurrence.cancelled"),
        "FROZEN section: {st} {j}"
    );
    // What its people may still do on a session's report.
    let tries = async |(_, report, section, score): &(Uuid, Uuid, Uuid, Uuid)| {
        let hand_in = format!("/v1/records/report_section/{section}/hand_in");
        let sign = format!("/v1/reports/{report}/sign");
        let sections = format!("/v1/reports/{report}/sections");
        let run = Some(json!({ "inputs": {} }));
        let edit = json!({ "summary": "Decimals" });
        [
            ("edit", write("report_section", *section, edit).await),
            (
                "score",
                write("report_score", *score, json!({ "score": "excelling" })).await,
            ),
            ("open", w.call(&w.staff, "POST", &sections, None).await),
            ("hand in", w.call(&tutor, "POST", &hand_in, run).await),
            ("sign", w.call(&tutor, "POST", &sign, None).await),
        ]
    };
    for (what, (st, j)) in tries(&open[0]).await {
        assert!(
            st.is_success(),
            "{what} of a session that goes on: {st} {j}"
        );
    }
    let frozen = async |code: &str| {
        for (what, (st, j)) in tries(&open[1]).await {
            // An archived session is hidden from its tutor, who learns no reason, and from the module that opens
            // sections.
            let hidden = match what {
                "open" => st == StatusCode::NOT_FOUND,
                "sign" => st == StatusCode::FORBIDDEN,
                _ => false,
            };
            let known = j["code"] == json!(code) || code == "occurrence.archived" && hidden;
            assert!(known, "FROZEN {what}: {code}: {st} {j}");
        }
    };
    frozen("occurrence.cancelled").await;
    let j = w
        .ok(
            "GET",
            "/v1/records/report?f.occurrence_status=cancelled&limit=100",
            None,
        )
        .await;
    assert_eq!(
        j["items"].as_array().unwrap().len(),
        2,
        "a list tells them apart: {j}"
    );
    // Put away, it is no less frozen.
    let archive = async |s: Uuid| {
        let path = format!("/v1/commands/occurrences/{s}/archive");
        w.ok("POST", &path, Some(json!({ "inputs": {} }))).await;
    };
    archive(open[1].0).await;
    frozen("occurrence.archived").await;
    // Who still reads the session is told why, on the report itself too.
    let summary = Record::from([
        ("summary".into(), Value::Text("Late".into())),
        ("version".into(), Value::Int(1)),
    ]);
    let r =
        w.s.kernel
            .update(&ctx, "reports", RecordId(open[1].1), summary);
    let r = r.await;
    assert!(
        matches!(&r, Err(PortError::Refused(x)) if x.code == "occurrence.archived"),
        "THE REPORT of an archived session: {r:?}"
    );
    // Long after: no second report, and nobody is reminded of the one that was open, not even somebody who wrote it
    // beside the tutor (the deadline's reminder is theirs).
    w.db.exec("UPDATE report_sections SET role = 'organiser'")
        .await;
    w.at("2027-01-20T10:00:00Z").await;
    assert_eq!(w.state(early).await, "cancelled");
    assert_eq!(
        w.reports(early).await,
        0,
        "a cancelled session opens no report"
    );
    assert_eq!(w.reports(open[1].0).await, 1);
    // Nobody can write it any more, so the daily staff report does not wait for it.
    let j = w.ok("GET", "/v1/report-digest", None).await;
    let sum = |k: &str| -> i64 {
        let sites = j["sites"].as_array().unwrap();
        sites.iter().map(|s| s[k].as_i64().unwrap()).sum()
    };
    assert_eq!(sum("overdue"), 0, "NOT OVERDUE once cancelled: {j}");
    assert_eq!(
        sum("awaiting_validation"),
        1,
        "the other one is waited for: {j}"
    );
    let j = w.ok("GET", "/test/messages", None).await;
    // The session that took place was a draft for a day, so its tutor was asked: only the others count.
    let of = |m: &&J| {
        REMINDERS.iter().any(|t| m["template"] == json!(t)) && m["record"] != json!(open[0].0)
    };
    let late: Vec<&J> = j["items"].as_array().unwrap().iter().filter(of).collect();
    // One session is only cancelled, the other was archived after.
    let put_away = |m: &J| {
        [open[1].0, open[1].2]
            .iter()
            .any(|r| m["record"] == json!(r))
    };
    assert!(
        !late.iter().any(|m| put_away(m)),
        "REMINDED of an archived session: {j}"
    );
    assert_eq!(late.len(), 0, "NO REMINDER for a cancelled session: {j}");
    // The one handed in waits for nobody either once its session is put away.
    archive(open[0].0).await;
    let j = w.ok("GET", "/v1/report-digest", None).await;
    let waiting = |s: &J| s["awaiting_validation"] != json!(0);
    assert!(
        !j["sites"].as_array().unwrap().iter().any(waiting),
        "NOT AWAITED once archived: {j}"
    );
}

/// A lesson that was held opens its pupil's feedback, one draft on the agency's form, however often the lesson is
/// settled again; no other session does: a pupil who was absent, a tutor who was, a cancelled lesson, a meeting. The
/// agency lists the lessons it is for, and none of them is a choice.
#[tokio::test]
async fn a_held_lesson_opens_its_pupils_feedback_once() {
    let Some(w) = world().await else { return };
    let drafts = async |s: Uuid| {
        w.db.scalar(&format!(
            "SELECT count(*) FROM session_feedback WHERE occurrence_id = '{s}' AND status = 'draft'"
        ))
        .await
    };
    let on = |day: &str, kind: &str, mode: &str| {
        let mut b = json!({ "kind": kind, "delivery_mode": mode,
            "starts_at": format!("{day}T16:00:00Z"), "ends_at": format!("{day}T17:00:00Z") });
        if kind == "meeting" {
            b["meeting_type"] = json!("information");
        }
        b
    };
    // Who came, as the room or the attendance sheet tells it. Answers the pupil's participation.
    let came = async |s: Uuid, day: &str, mode: &str, tutor: bool, pupil: bool| {
        let mut last = Uuid::nil();
        for (role, there) in [("provider", tutor), ("beneficiary", pupil)] {
            last = w.enrol(s, Uuid::new_v4(), role).await;
            if mode == "in_person" {
                let value = if there { "present" } else { "absent_excused" };
                w.attendance(last, value).await;
            } else if there {
                w.db.exec(&format!(
                    "UPDATE participations SET joined_at = '{day}T16:05:00Z' WHERE id = '{last}'"
                ))
                .await;
            }
        }
        last
    };

    let day = "2027-01-05";
    for (kind, mode, tutor, pupil, state, want) in [
        ("tutorial", "in_person", true, true, "done", 1),
        ("tutorial", "remote", true, true, "done", 1),
        (
            "tutorial",
            "in_person",
            true,
            false,
            "beneficiary_absent",
            0,
        ),
        ("tutorial", "remote", true, false, "beneficiary_absent", 0),
        ("tutorial", "in_person", false, true, "provider_absent", 0),
        ("meeting", "in_person", true, true, "done", 0),
    ] {
        let s = w.session_of_new_people(on(day, kind, mode)).await;
        came(s, day, mode, tutor, pupil).await;
        let now = json!({ "set": format!("{day}T20:00:00Z") });
        w.ok("POST", "/test/clock", Some(now)).await;
        let ran = w.ok("POST", "/test/timers/run", Some(json!({}))).await;
        assert_eq!(
            ran["jobs"]["dead"],
            json!(0),
            "NOTHING REFUSED: {mode} {kind}, {state}: {ran}"
        );
        assert_eq!(w.state(s).await, state, "{mode} {kind}");
        assert_eq!(
            drafts(s).await,
            want,
            "OPENS FEEDBACK: {mode} {kind}, {state}"
        );
    }
    let s = w
        .session_of_new_people(on("2027-01-06", "tutorial", "remote"))
        .await;
    let why = json!({ "inputs": { "reason": "site_closed" } });
    w.ok(
        "POST",
        &format!("/v1/commands/occurrences/{s}/cancel"),
        Some(why),
    )
    .await;
    w.at("2027-01-06T20:00:00Z").await;
    assert_eq!(drafts(s).await, 0, "OPENS FEEDBACK: cancelled");

    // The clock found the pupil absent, then staff answer that the lesson took place: it opens then, once.
    let day = "2027-01-06";
    let s = w.session_of_new_people(on(day, "tutorial", "remote")).await;
    came(s, day, "remote", true, false).await;
    w.at(&format!("{day}T20:30:00Z")).await;
    assert_eq!(
        (w.state(s).await.as_str(), drafts(s).await),
        ("beneficiary_absent", 0)
    );
    for now in ["20:40", "20:50"] {
        let path = format!("/v1/commands/occurrences/{s}/confirm_held");
        w.ok("POST", &path, Some(json!({ "inputs": {} }))).await;
        w.at(&format!("{day}T{now}:00Z")).await;
        assert_eq!(
            (w.state(s).await.as_str(), drafts(s).await),
            ("done", 1),
            "OPENS FEEDBACK: answered"
        );
    }

    // The pupil's own, and only theirs: they find it, the session's people copied, on the agency's form, and fill it in.
    let day = "2027-01-07";
    let mut b = on(day, "tutorial", "in_person");
    let s = w.session(b.clone()).await;
    let sheet = came(s, day, "in_person", true, true).await;
    w.at(&format!("{day}T20:00:00Z")).await;
    let pupil = w.s.auth.issue(w.tenant, ActorId(w.child), 3600).unwrap();
    let list = "/v1/records/session_feedback?limit=100";
    let (st, j) = w.call(&pupil, "GET", list, None).await;
    assert_eq!(
        (st, j["items"].as_array().unwrap().len()),
        (StatusCode::OK, 1),
        "{j}"
    );
    let row = &j["items"][0];
    let want = json!([s, w.site, w.tutor, w.child, "draft", "full", null]);
    let got = json!([
        row["occurrence_id"],
        row["site_id"],
        row["provider_id"],
        row["beneficiary_id"],
        row["status"],
        row["form"],
        row["rating_overall"]
    ]);
    assert_eq!(got, want, "{row}");
    assert_eq!(
        w.ok("GET", list, None).await["items"],
        json!([]),
        "a draft is the pupil's alone"
    );
    let path = format!(
        "/v1/records/session_feedback/{}",
        row["id"].as_str().unwrap()
    );
    let answers = json!({ "version": row["version"], "rating_overall": 4, "rating_manner": 4, "rating_clarity": 4,
        "rating_exercises": 4, "appreciation": "reading" });
    let (st, j) = w.call(&pupil, "PATCH", &path, Some(answers)).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // Settled again, twice, by a corrected attendance, each time later: still that one, with its answers.
    for (now, value, state) in [
        ("21:00", "absent_excused", "beneficiary_absent"),
        ("21:10", "present", "done"),
    ] {
        w.attendance(sheet, value).await;
        w.at(&format!("{day}T{now}:00Z")).await;
        assert_eq!(w.state(s).await, state);
        assert_eq!(drafts(s).await, 1, "ONE DRAFT once {state}");
        let (st, j) = w
            .call(
                &pupil,
                "POST",
                &format!("{path}/complete"),
                Some(json!({ "inputs": {} })),
            )
            .await;
        let want = if state == "done" {
            StatusCode::OK
        } else {
            StatusCode::CONFLICT
        };
        assert_eq!(st, want, "{state}: {j}");
    }

    // The agency's choices: the kinds of lesson listed, none at all, and the short form, which is for video only.
    for (day, list, form, want) in [
        ("2027-01-12", json!(["remote"]), "full", [0, 1]),
        ("2027-01-13", json!([]), "full", [0, 0]),
        (
            "2027-01-14",
            json!(["remote", "in_person"]),
            "short",
            [0, 1],
        ),
        ("2027-01-15", json!(["in_person"]), "full", [1, 0]),
    ] {
        w.set("feedback.opens_for", list).await;
        w.set("feedback.form", json!(form)).await;
        for (mode, n) in ["in_person", "remote"].into_iter().zip(want) {
            let s = w.session_of_new_people(on(day, "tutorial", mode)).await;
            came(s, day, mode, true, true).await;
            w.at(&format!("{day}T20:00:00Z")).await;
            assert_eq!(w.state(s).await, "done", "SETTLED {day} {mode}");
            assert_eq!(
                drafts(s).await,
                n,
                "OPENS FOR the lessons listed: {day} {mode}"
            );
        }
    }

    // An agency without the module its feedback belongs to still settles its lessons.
    b["starts_at"] = json!("2027-01-19T16:00:00Z");
    b["ends_at"] = json!("2027-01-19T17:00:00Z");
    let s = w.session_of_new_people(b).await;
    came(s, "2027-01-19", "in_person", true, true).await;
    w.set("modules.enabled", json!(["scheduling"])).await;
    w.at("2027-01-19T20:00:00Z").await;
    assert_eq!(w.state(s).await, "done", "SETTLED without the module");
    assert_eq!(drafts(s).await, 0);
}

/// An agency with policies of its own, published before the platform could open a feedback, still settles its lessons:
/// the report opens as before, no feedback does, and each refusal shows on its job.
#[tokio::test]
async fn a_lesson_settles_whatever_refuses_its_feedback() {
    let Some(w) = world().await else { return };
    let (day, own) = ("2027-01-05", &w.s.manifest.policies);
    let from = own.find("@id(\"system-timer-feedback\")").unwrap();
    let to = from + own[from..].find("};").unwrap() + 2;
    let own = format!("{}{}", &own[..from], &own[to..]);
    let ctx = RequestCtx::user(w.tenant, w.admin);
    w.s.kernel.publish_policies(&ctx, &own).await.unwrap();
    let mut held = vec![];
    for mode in ["in_person", "remote"] {
        let s = w
            .session_of_new_people(json!({ "delivery_mode": mode,
                "starts_at": format!("{day}T16:00:00Z"), "ends_at": format!("{day}T17:00:00Z") }))
            .await;
        for role in ["provider", "beneficiary"] {
            let p = w.enrol(s, Uuid::new_v4(), role).await;
            w.db.exec(&format!(
                "UPDATE participations SET joined_at = '{day}T16:05:00Z', attendance = {} WHERE id = '{p}'",
                if mode == "remote" { "NULL" } else { "'present'" }
            ))
            .await;
        }
        held.push(s);
    }
    let now = json!({ "set": format!("{day}T20:00:00Z") });
    w.ok("POST", "/test/clock", Some(now)).await;
    w.ok("POST", "/test/timers/run", Some(json!({}))).await;
    for s in held {
        assert_eq!(w.state(s).await, "done", "SETTLES whatever is refused");
        assert_eq!(w.reports(s).await, 1);
        let open = "flow = 'occurrence.starts.session_feedback' AND state = 'dead' AND reason->>'code' = 'access.forbidden'";
        let seen = format!("SELECT count(*) FROM jobs WHERE record_id = '{s}' AND {open}");
        assert_eq!(w.db.scalar(&seen).await, 1, "the refusal shows on its job");
        let rows = format!("SELECT count(*) FROM session_feedback WHERE occurrence_id = '{s}'");
        assert_eq!(w.db.scalar(&rows).await, 0);
    }
}

/// The feedback is opened a little after its lesson settles. What changed in between counts: a lesson corrected since,
/// or an agency that asks for none any more, opens nothing, and nothing is refused.
#[tokio::test]
async fn a_feedback_waiting_to_open_looks_at_its_lesson_and_the_settings_again() {
    let Some(w) = world().await else { return };
    // The jobs that open a feedback wait two hours here, so that something can happen before they run.
    w.db.exec(
        "CREATE FUNCTION public.test_wait() RETURNS trigger LANGUAGE plpgsql AS \
         $$ BEGIN NEW.next_at := NEW.next_at + interval '2 hours'; RETURN NEW; END $$; \
         CREATE TRIGGER test_wait BEFORE INSERT ON jobs FOR EACH ROW \
         WHEN (NEW.flow = 'occurrence.starts.session_feedback') EXECUTE FUNCTION public.test_wait()",
    )
    .await;
    let count = async |of: &str, s: Uuid| {
        w.db.scalar(&format!("SELECT count(*) FROM {of} = '{s}'"))
            .await
    };
    let drafts = "session_feedback WHERE occurrence_id";
    let waiting = "jobs WHERE flow = 'occurrence.starts.session_feedback' AND state = 'pending' AND record_id";
    for (day, change, want) in [
        ("2027-01-05", "nothing", 1),
        ("2027-01-06", "corrected", 0),
        ("2027-01-07", "not asked for", 0),
    ] {
        let s = w
            .session_of_new_people(json!({ "delivery_mode": "in_person",
                "starts_at": format!("{day}T16:00:00Z"), "ends_at": format!("{day}T17:00:00Z") }))
            .await;
        let mut sheet = Uuid::nil();
        for role in ["provider", "beneficiary"] {
            sheet = w.enrol(s, Uuid::new_v4(), role).await;
            w.attendance(sheet, "present").await;
        }
        w.at(&format!("{day}T20:00:00Z")).await;
        assert_eq!(w.state(s).await, "done");
        assert_eq!(
            (count(waiting, s).await, count(drafts, s).await),
            (1, 0),
            "the opening waits"
        );
        match change {
            "corrected" => w.attendance(sheet, "absent_excused").await,
            "not asked for" => w.set("feedback.opens_for", json!([])).await,
            _ => {}
        }
        w.at(&format!("{day}T21:00:00Z")).await;
        assert_eq!(count(waiting, s).await, 1, "still waits");
        let now = json!({ "set": format!("{day}T23:00:00Z") });
        w.ok("POST", "/test/clock", Some(now)).await;
        let ran = w.ok("POST", "/test/timers/run", Some(json!({}))).await;
        assert_eq!(
            (count(waiting, s).await, count(drafts, s).await),
            (0, want),
            "LOOKS AGAIN: {change}: {ran}"
        );
        assert_eq!(
            ran["jobs"]["dead"],
            json!(0),
            "LOOKS AGAIN: {change}: {ran}"
        );
    }
}

/// While nobody can say a session took place, its report is out of sight for its tutor and for staff, its scores with
/// it: nothing is read, written or reminded. An answer that it took place brings it back with what it held; one already
/// validated never goes. The states are the agency's, and one that opens a report hides none.
#[tokio::test]
async fn a_report_is_out_of_sight_until_someone_says_the_session_took_place() {
    let Some(w) = world().await else { return };
    w.set("report.opens_in", json!(["in_progress", "done"]))
        .await;
    let tutor = w.s.auth.issue(w.tenant, ActorId(w.tutor), 3600).unwrap();
    let pupil = async |s: Uuid, day: &str| {
        let p = w.enrol(s, w.child, "beneficiary").await;
        w.db.exec(&format!(
            "UPDATE participations SET joined_at = '{day}T16:05:00Z' WHERE id = '{p}'"
        ))
        .await;
    };
    let answer = async |s: Uuid, command: &str, now: &str| {
        w.at(now).await;
        let inputs = match command {
            "confirm_held" => json!({ "inputs": {} }),
            _ => json!({ "inputs": { "reason": "technical" } }),
        };
        let path = format!("/v1/commands/occurrences/{s}/{command}");
        w.ok("POST", &path, Some(inputs)).await;
        w.run().await;
    };
    // One remote session a day; its tutor writes the report while it is open and is never seen in the room.
    let open = async |day: &str| {
        let s = w
            .session(
                json!({ "delivery_mode": "remote", "starts_at": format!("{day}T16:00:00Z"),
                "ends_at": format!("{day}T17:00:00Z") }),
            )
            .await;
        w.enrol(s, w.tutor, "provider").await;
        pupil(s, day).await;
        w.at(&format!("{day}T15:55:00Z")).await;
        let path = format!("/v1/occurrences/{s}/report");
        let report = id(&w.ok("GET", &path, None).await["id"]);
        w.ok("POST", &format!("/v1/reports/{report}/sections"), None)
            .await;
        let of = async |entity: &str| {
            let path = format!("/v1/records/{entity}?limit=100");
            let j = w.ok("GET", &path, None).await;
            let rows = j["items"].as_array().unwrap();
            let row = rows.iter().find(|r| r["report_id"] == json!(report));
            id(&row.unwrap()["id"])
        };
        (s, of("report_section").await, of("report_score").await)
    };
    let get = async |tok: &str, entity: &str, id: Uuid| {
        w.call(tok, "GET", &format!("/v1/records/{entity}/{id}"), None)
            .await
    };
    let patch = async |entity: &str, id: Uuid, version: &J, mut b: J| {
        b["version"] = version.clone();
        w.call(
            &tutor,
            "PATCH",
            &format!("/v1/records/{entity}/{id}"),
            Some(b),
        )
        .await
    };
    let listed = async |tok: &str, entity: &str, id: Uuid| {
        let path = format!("/v1/records/{entity}?limit=100");
        let (_, j) = w.call(tok, "GET", &path, None).await;
        let rows = j["items"].as_array().unwrap();
        rows.iter().any(|r| r["id"] == json!(id))
    };
    let seen = async |section: Uuid, score: Uuid, want: bool, what: &str| {
        for tok in [&tutor, &w.staff] {
            for (entity, id) in [("report_section", section), ("report_score", score)] {
                let (st, j) = get(tok, entity, id).await;
                assert_eq!(st == StatusCode::OK, want, "{what}: {entity}: {st} {j}");
                assert_eq!(
                    listed(tok, entity, id).await,
                    want,
                    "{what}: {entity} listed"
                );
            }
        }
    };

    let (s, section, score) = open("2027-01-04").await;
    let v = get(&tutor, "report_section", section).await.1["version"].clone();
    let (st, j) = patch(
        "report_section",
        section,
        &v,
        json!({ "summary": "Halves" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let v = j["version"].clone();
    seen(section, score, true, "OPEN").await;
    w.at(AFTER).await;
    assert_eq!(w.state(s).await, "provider_absent");
    seen(section, score, false, "WITHHELD").await;
    let (st, _) = patch("report_section", section, &v, json!({ "summary": "x" })).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "WITHHELD: nothing is written");
    // It is not signed either, which would freeze it for good; asking for its sections opens no second one.
    let path = format!("/v1/occurrences/{s}/report");
    let report = id(&w.ok("GET", &path, None).await["id"]);
    let (st, j) = w
        .call(&tutor, "POST", &format!("/v1/reports/{report}/sign"), None)
        .await;
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::CONFLICT, &json!("report.withheld")),
        "NOT SIGNED while withheld: {j}"
    );
    let path = format!("/v1/reports/{report}/sections");
    let (st, j) = w.call(&tutor, "POST", &path, None).await;
    assert_eq!(
        (st, &j["items"]),
        (StatusCode::OK, &json!([])),
        "OPENED AGAIN while withheld: {j}"
    );
    let rows = format!("SELECT count(*) FROM report_sections WHERE report_id = '{report}'");
    assert_eq!(w.db.scalar(&rows).await, 1);
    let asked = async || {
        let j = w.ok("GET", "/test/messages", None).await;
        let of = |m: &&J| m["template"] == json!("message.report.write_now");
        j["items"].as_array().unwrap().iter().filter(of).count()
    };
    assert_eq!(asked().await, 0, "NOT ASKED FOR while withheld");
    // Nobody is reminded of it, long after it was due: a message reaches only who may see its record.
    w.at("2027-01-10T10:00:00Z").await;
    let reminded = async || {
        let j = w.ok("GET", "/test/messages", None).await;
        let of = |m: &&J| REMINDERS.iter().any(|t| m["template"] == json!(t));
        j["items"].as_array().unwrap().iter().filter(of).count()
    };
    assert_eq!(reminded().await, 0, "NO REMINDER of a withheld report");
    // Nobody at all was there: the same. It took place after all: back, with what it held, and only one of it.
    answer(s, "absent_both", "2027-01-10T10:01:00Z").await;
    seen(section, score, false, "NOBODY THERE").await;
    answer(s, "confirm_held", "2027-01-10T10:02:00Z").await;
    seen(section, score, true, "BACK").await;
    assert_eq!(asked().await, 1, "asked for once it is back");
    let since = async || {
        let j = w
            .ok("GET", &format!("/v1/records/occurrence/{s}"), None)
            .await;
        j["report_asked_at"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    assert!(since().await.starts_with("2027-01-10T10:02"), "SINCE THEN");
    // Out of sight and back once more: its reminders count anew.
    answer(s, "absent_both", "2027-01-10T10:03:00Z").await;
    answer(s, "confirm_held", "2027-01-10T11:00:00Z").await;
    assert!(
        since().await.starts_with("2027-01-10T11:00"),
        "SINCE IT CAME BACK"
    );
    let j = get(&tutor, "report_section", section).await.1;
    assert_eq!(j["summary"], json!("Halves"), "its answers are kept: {j}");
    assert_eq!(w.reports(s).await, 1);
    // Validated: it stays, whatever is said of the session later.
    w.db.exec(&format!(
        "UPDATE report_sections SET status = 'validated' WHERE id = '{section}'; \
         UPDATE report_scores SET section_status = 'validated' WHERE id = '{score}'"
    ))
    .await;
    answer(s, "absent_provider", "2027-01-10T10:03:00Z").await;
    seen(section, score, true, "VALIDATED stays").await;

    // The agency's own states: none hides, and one that opens a report hides none.
    for (day, opens, hides) in [
        ("2027-01-11", json!(["in_progress"]), json!([])),
        (
            "2027-01-12",
            json!(["in_progress", "provider_absent"]),
            json!(["provider_absent"]),
        ),
    ] {
        w.set("report.opens_in", opens).await;
        w.set("report.withheld_in", hides).await;
        let (s, section, score) = open(day).await;
        w.at(&format!("{day}T20:00:00Z")).await;
        assert_eq!(w.state(s).await, "provider_absent");
        seen(section, score, true, "THE AGENCY'S LIST").await;
    }
    // Those two are waited for, so their tutor is reminded of each, twice.
    w.at("2027-01-20T10:00:00Z").await;
    assert_eq!(reminded().await, 4, "a report in sight is reminded of");
}

/// The same whatever the kind of session: each has its own way to end with nobody there.
#[tokio::test]
async fn a_report_is_out_of_sight_for_every_kind_of_session() {
    let Some(w) = world().await else { return };
    w.set("report.opens_in", json!(["in_progress", "done"]))
        .await;
    let every = json!(["tutorial", "in_person_meeting", "remote_meeting"]);
    w.set("report.opens_for", every).await;
    let tutor = w.s.auth.issue(w.tenant, ActorId(w.tutor), 3600).unwrap();
    for (day, kind, mode, state) in [
        ("2027-01-04", "tutorial", "in_person", "provider_absent"),
        ("2027-01-05", "tutorial", "in_person", "missed"),
        ("2027-01-06", "meeting", "in_person", "missed"),
        ("2027-01-07", "meeting", "remote", "missed"),
    ] {
        let mut b = json!({ "kind": kind, "delivery_mode": mode,
            "starts_at": format!("{day}T16:00:00Z"), "ends_at": format!("{day}T17:00:00Z") });
        if kind == "meeting" {
            b["meeting_type"] = json!("information");
        }
        let s = w.session(b).await;
        for (who, role) in [(w.tutor, "provider"), (w.child, "beneficiary")] {
            let p = w.enrol(s, who, role).await;
            if state == "provider_absent" {
                let came = role == "beneficiary";
                w.attendance(p, if came { "present" } else { "absent_excused" })
                    .await;
            }
        }
        w.at(&format!("{day}T16:30:00Z")).await;
        let report = id(&w
            .ok("GET", &format!("/v1/occurrences/{s}/report"), None)
            .await["id"]);
        let path = format!("/v1/reports/{report}/sections");
        let j = w.ok("POST", &path, None).await;
        let path = format!("/v1/records/report_section/{}", id(&j["items"][0]["id"]));
        let seen = async || {
            let mut out = vec![];
            for tok in [&tutor, &w.staff] {
                out.push(w.call(tok, "GET", &path, None).await.0);
            }
            out
        };
        assert_eq!(seen().await, [StatusCode::OK; 2], "{kind} {mode}");
        w.at(&format!("{day}T20:00:00Z")).await;
        assert_eq!(w.state(s).await, state);
        assert_eq!(
            seen().await,
            [StatusCode::NOT_FOUND; 2],
            "WITHHELD: {mode} {kind}, {state}"
        );
    }
}

/// People are still taken off a session whose report is out of sight, and off its report: a score nobody waits for, a
/// report handed in written again, both there when it comes back.
#[tokio::test]
async fn people_are_taken_off_a_session_whose_report_is_out_of_sight() {
    let Some(w) = world().await else { return };
    w.set("report.opens_in", json!(["in_progress", "done"]))
        .await;
    let s = w.session(json!({ "delivery_mode": "remote" })).await;
    w.enrol(s, w.tutor, "provider").await;
    let there = w.enrol(s, w.child, "beneficiary").await;
    let others = [Uuid::new_v4(), Uuid::new_v4()];
    for o in others {
        w.enrol(s, o, "beneficiary").await;
    }
    w.db.exec(&format!(
        "UPDATE participations SET joined_at = '2027-01-04T16:05:00Z' WHERE id = '{there}'"
    ))
    .await;
    w.at(DURING).await;
    let path = format!("/v1/occurrences/{s}/report");
    let report = id(&w.ok("GET", &path, None).await["id"]);
    w.ok("POST", &format!("/v1/reports/{report}/sections"), None)
        .await;
    w.at(AFTER).await;
    assert_eq!(w.state(s).await, "provider_absent");
    for (o, status) in others.into_iter().zip(["draft", "submitted"]) {
        w.db.exec(&format!(
            "UPDATE report_sections SET status = '{status}' WHERE report_id = '{report}'"
        ))
        .await;
        let path = format!("/v1/occurrences/{s}/participants/remove");
        let (st, j) = w
            .call(&w.staff, "POST", &path, Some(json!({ "party_id": o })))
            .await;
        assert_eq!(st, StatusCode::OK, "TAKEN OFF, report {status}: {j}");
    }
    let off = format!(
        "SELECT count(*) FROM report_scores WHERE report_id = '{report}' AND removed_at IS NOT NULL"
    );
    assert_eq!(
        w.db.scalar(&off).await,
        2,
        "their scores are not waited for"
    );
    let drafts = format!(
        "SELECT count(*) FROM report_sections WHERE report_id = '{report}' AND status = 'draft'"
    );
    assert_eq!(
        w.db.scalar(&drafts).await,
        1,
        "one handed in is written again"
    );
}

/// A session whose report is out of sight is not closed by the one section already validated: the others still count,
/// though nobody reads them (k-session-states).
#[tokio::test]
async fn a_report_out_of_sight_closes_no_session() {
    let Some(w) = world().await else { return };
    w.set("report.opens_in", json!(["in_progress", "done"]))
        .await;
    let s = w.session(json!({ "delivery_mode": "remote" })).await;
    for tutor in [w.tutor, Uuid::new_v4()] {
        w.enrol(s, tutor, "provider").await;
    }
    let there = w.enrol(s, w.child, "beneficiary").await;
    w.db.exec(&format!(
        "UPDATE participations SET joined_at = '2027-01-04T16:05:00Z' WHERE id = '{there}'"
    ))
    .await;
    w.at(DURING).await;
    let path = format!("/v1/occurrences/{s}/report");
    let report = id(&w.ok("GET", &path, None).await["id"]);
    w.ok("POST", &format!("/v1/reports/{report}/sections"), None)
        .await;
    let rows = format!("SELECT count(*) FROM report_sections WHERE report_id = '{report}'");
    assert_eq!(w.db.scalar(&rows).await, 2, "one section per tutor");
    w.db.exec(&format!(
        "UPDATE report_sections SET status = 'validated' WHERE report_id = '{report}' AND author_id = '{}'",
        w.tutor
    ))
    .await;
    w.at(AFTER).await;
    let path = format!("/v1/records/occurrence/{s}");
    let j = w.ok("GET", &path, None).await;
    assert_eq!(
        (&j["report_state"], &j["stage"]),
        (&json!("withheld"), &json!("provider_absent")),
        "a section out of sight still keeps its session open: {j}"
    );
}
