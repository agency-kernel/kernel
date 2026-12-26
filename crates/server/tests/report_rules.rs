//! What an agency declares about the reports of its sessions: when a report opens and for which kinds of session.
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
    assert_eq!(asked().await, 2, "each tutor is asked once, at the end");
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
    // Long after: no second report, and nobody is reminded of the one that was open.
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
    let of = |m: &&J| m["template"] == json!("message.report.section_overdue");
    let late: Vec<&J> = j["items"].as_array().unwrap().iter().filter(of).collect();
    // One session is only cancelled, the other was archived after.
    let put_away = |m: &J| m["record"] == json!(open[1].2);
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
