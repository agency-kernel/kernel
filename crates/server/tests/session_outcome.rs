//! The outcome of an in-person session comes from the attendance recorded on site: no video room tells who came.
//! Real database, real HTTP router, controlled clock.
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

struct W {
    db: TestDb,
    s: Shared,
    tenant: TenantId,
    site: Uuid,
    /// Who `staff` is.
    office: ActorId,
    staff: String,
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
    for role in ["manager", "coordinator", "test_admin"] {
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
    let office = ActorId(staff);
    let staff = s.auth.issue(tenant, office, 3600).unwrap();
    let mut w = W {
        db,
        s,
        tenant,
        site,
        office,
        staff,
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
    async fn ok(&self, method: &str, path: &str, body: Option<J>) -> J {
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {}", self.staff))
            .header("content-type", "application/json")
            .body(body.map_or(Body::empty(), |j| Body::from(j.to_string())))
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let j = serde_json::from_slice(&bytes).unwrap_or(J::Null);
        assert!(st.is_success(), "{method} {path}: {st} {j}");
        j
    }

    /// Sets the clock and runs what is due.
    async fn at(&self, now: &str) {
        self.ok("POST", "/test/clock", Some(json!({ "set": now })))
            .await;
        self.run().await;
    }

    async fn setting(&self, key: &str, v: J) {
        let ctx = kernel_api::RequestCtx::user(self.tenant, self.office);
        let k = &self.s.kernel;
        k.set_tenant_setting(&ctx, key, v).await.unwrap();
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

/// Well after the end and its overrun grace.
const AFTER: &str = "2027-01-04T20:00:00Z";

/// Every case of an in-person tutorial at once: who was recorded how, before the end, and what the session becomes.
#[tokio::test]
async fn an_in_person_tutorial_ends_as_its_attendance_says() {
    let Some(w) = world().await else { return };
    // (pupil, tutor, outcome, reports)
    let cases = [
        (Some("present"), None, "done", 1),
        (Some("late"), Some("present"), "done", 1),
        (Some("absent_excused"), None, "beneficiary_absent", 1),
        (None, Some("present"), "beneficiary_absent", 1),
        (
            Some("present"),
            Some("absent_excused"),
            "provider_absent",
            0,
        ),
        (
            Some("absent_unexcused"),
            Some("absent_excused"),
            "missed",
            0,
        ),
        (None, None, "missed", 0),
    ];
    let mut sessions = vec![];
    for (pupil, tutor, ..) in &cases {
        // Each its own pair of people: nobody is in two places at once.
        let s = w.session_of_new_people(json!({})).await;
        let c = w.enrol(s, Uuid::new_v4(), "beneficiary").await;
        let t = w.enrol(s, Uuid::new_v4(), "provider").await;
        for (row, value) in [(c, pupil), (t, tutor)] {
            if let Some(v) = value {
                w.attendance(row, v).await;
            }
        }
        sessions.push(s);
    }
    w.at("2027-01-04T17:05:00Z").await;
    assert_eq!(
        w.state(sessions[0]).await,
        "in_progress",
        "attendance settles nothing before the overrun grace has passed"
    );
    w.at(AFTER).await;
    for (s, (pupil, tutor, outcome, reports)) in sessions.iter().zip(&cases) {
        assert_eq!(
            w.state(*s).await,
            *outcome,
            "the outcome with the pupil {pupil:?} and the tutor {tutor:?}"
        );
        assert_eq!(
            w.reports(*s).await,
            *reports,
            "the reports with the pupil {pupil:?} and the tutor {tutor:?}"
        );
    }
}

/// An in-person meeting is held when someone is recorded present, and opens its report.
#[tokio::test]
async fn an_in_person_meeting_is_held_when_someone_is_recorded_present() {
    let Some(w) = world().await else { return };
    let kind = || json!({ "kind": "meeting", "meeting_type": "information" });
    let held = w.session_of_new_people(kind()).await;
    let empty = w.session_of_new_people(kind()).await;
    for (s, first) in [(held, "present"), (empty, "absent_unexcused")] {
        let a = w.enrol(s, Uuid::new_v4(), "beneficiary").await;
        let b = w.enrol(s, Uuid::new_v4(), "beneficiary").await;
        w.attendance(a, first).await;
        w.attendance(b, "absent_excused").await;
    }
    w.at(AFTER).await;
    assert_eq!(
        (w.state(held).await.as_str(), w.reports(held).await),
        ("done", 1),
        "a meeting someone came to is held"
    );
    assert_eq!(
        (w.state(empty).await.as_str(), w.reports(empty).await),
        ("missed", 0),
        "a meeting nobody came to is not held"
    );
}

/// Attendance recorded, or corrected, after the session was settled settles it again; the tutor is asked for the
/// report once, however often it changes.
#[tokio::test]
async fn attendance_recorded_after_the_end_corrects_the_outcome() {
    let Some(w) = world().await else { return };
    let s = w.session(json!({})).await;
    let child = w.enrol(s, w.child, "beneficiary").await;
    w.at(AFTER).await;
    assert_eq!(w.state(s).await, "missed", "nothing recorded yet");
    for (value, outcome) in [
        ("present", "done"),
        ("absent_unexcused", "beneficiary_absent"),
        ("late", "done"),
    ] {
        w.attendance(child, value).await;
        w.run().await;
        assert_eq!(
            w.state(s).await,
            outcome,
            "a late {value} settles the session again"
        );
    }
    assert_eq!(w.reports(s).await, 1, "one report, however often settled");
    let j = w.ok("GET", "/test/messages", None).await;
    let asked = j["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["template"] == json!("message.report.write_now"))
        .count();
    assert_eq!(asked, 1, "the tutor is asked for the report once: {j}");
    // A meeting too.
    let m = w
        .session_of_new_people(json!({ "kind": "meeting", "meeting_type": "information",
            "starts_at": "2027-01-05T16:00:00Z", "ends_at": "2027-01-05T17:00:00Z" }))
        .await;
    let guest = w.enrol(m, Uuid::new_v4(), "beneficiary").await;
    w.at("2027-01-05T20:00:00Z").await;
    assert_eq!(w.state(m).await, "missed");
    w.attendance(guest, "present").await;
    w.run().await;
    assert_eq!(
        w.state(m).await,
        "done",
        "a late attendance holds a meeting after all"
    );
}

/// The tutor is asked once, when the report opens, though the attendance of either is recorded and corrected after it.
#[tokio::test]
async fn a_tutor_is_asked_once_whoever_is_recorded_absent() {
    let Some(w) = world().await else { return };
    let s = w.session(json!({})).await;
    let child = w.enrol(s, w.child, "beneficiary").await;
    let tutor = w.enrol(s, w.tutor, "provider").await;
    w.at(AFTER).await;
    for (who, value, outcome) in [
        (child, "present", "done"),
        (tutor, "absent_unexcused", "provider_absent"),
        (child, "absent_unexcused", "missed"),
        (child, "present", "provider_absent"),
        (tutor, "present", "done"),
    ] {
        w.attendance(who, value).await;
        w.run().await;
        assert_eq!(w.state(s).await, outcome, "{value}");
        let j = w.ok("GET", "/test/messages", None).await;
        let of = |m: &&J| m["template"] == json!("message.report.write_now");
        let n = j["items"].as_array().unwrap().iter().filter(of).count();
        assert_eq!(n, 1, "ASKED ONCE, then {outcome}");
    }
}

/// The tutor is asked for a report only where one opened: a remote meeting has none, so nobody is asked for it.
#[tokio::test]
async fn a_tutor_is_asked_only_for_a_report_that_opened() {
    let Some(w) = world().await else { return };
    for (day, kind, mode, reports, asked) in [
        ("05", "tutorial", "in_person", 1, 1),
        ("06", "meeting", "remote", 0, 1),
        ("07", "meeting", "in_person", 1, 2),
    ] {
        let mut b = json!({ "kind": kind, "delivery_mode": mode,
            "starts_at": format!("2027-01-{day}T16:00:00Z"), "ends_at": format!("2027-01-{day}T17:00:00Z") });
        if kind == "meeting" {
            b["meeting_type"] = json!("information");
        }
        let s = w.session_of_new_people(b).await;
        // Both sides came: a remote meeting of a type is held only then.
        for role in ["provider", "beneficiary"] {
            let p = w.enrol(s, Uuid::new_v4(), role).await;
            w.db.exec(&format!(
                "UPDATE participations SET joined_at = '2027-01-{day}T16:05:00Z', attendance = {} WHERE id = '{p}'",
                if mode == "remote" { "NULL" } else { "'present'" }
            ))
            .await;
        }
        w.at(&format!("2027-01-{day}T20:00:00Z")).await;
        assert_eq!(w.state(s).await, "done", "the {mode} {kind} is held");
        assert_eq!(
            w.reports(s).await,
            reports,
            "the reports of a {mode} {kind}"
        );
        let j = w.ok("GET", "/test/messages", None).await;
        let of = |m: &&J| m["template"] == json!("message.report.write_now");
        let n = j["items"].as_array().unwrap().iter().filter(of).count();
        assert_eq!(
            n, asked,
            "ASKED ONLY FOR A REPORT THAT OPENED: {mode} {kind}"
        );
    }
}

/// A group session follows its children: one settled again after a late attendance settles its group again.
#[tokio::test]
async fn a_group_follows_a_child_corrected_after_the_end() {
    let Some(w) = world().await else { return };
    let group = w.session(json!({ "kind": "joint" })).await;
    let child = w.session_of_new_people(json!({ "parent_id": group })).await;
    let pupil = w.enrol(child, Uuid::new_v4(), "beneficiary").await;
    w.at(AFTER).await;
    assert_eq!(w.state(group).await, "missed");
    // A group none of whose sessions took place was missed.
    for (value, child_is, group_is) in [
        ("present", "done", "done"),
        ("absent_excused", "beneficiary_absent", "missed"),
    ] {
        w.attendance(pupil, value).await;
        w.run().await;
        assert_eq!(w.state(child).await, child_is);
        assert_eq!(
            w.state(group).await,
            group_is,
            "the group follows its child, late {value}"
        );
    }
}

/// What staff recorded wins over a join of the same person; a join still counts for a person nobody recorded.
#[tokio::test]
async fn a_recorded_absence_wins_over_a_join() {
    let Some(w) = world().await else { return };
    let (a, b) = (
        w.session_of_new_people(json!({})).await,
        w.session_of_new_people(json!({})).await,
    );
    for s in [a, b] {
        let tutor = w.enrol(s, Uuid::new_v4(), "provider").await;
        w.attendance(tutor, "present").await;
        let pupil = w.enrol(s, Uuid::new_v4(), "beneficiary").await;
        w.db.exec(&format!(
            "UPDATE participations SET joined_at = '2027-01-04T16:05:00Z' WHERE id = '{pupil}'"
        ))
        .await;
        if s == a {
            w.attendance(pupil, "absent_unexcused").await;
        }
    }
    w.at(AFTER).await;
    assert_eq!(
        w.state(a).await,
        "beneficiary_absent",
        "a recorded absence wins over a join"
    );
    assert_eq!(
        w.state(b).await,
        "done",
        "a join counts for a pupil nobody recorded"
    );
}

/// A field event took place once its end has passed, whoever was recorded.
#[tokio::test]
async fn a_field_event_is_done_by_the_clock() {
    let Some(w) = world().await else { return };
    let s = w
        .session_of_new_people(json!({ "kind": "field_event" }))
        .await;
    w.at("2027-01-04T16:30:00Z").await;
    assert_eq!(w.state(s).await, "in_progress");
    w.at(AFTER).await;
    assert_eq!(
        w.state(s).await,
        "done",
        "a field event nobody was recorded at took place"
    );
}

/// A remote session is settled by who joined the room: an attendance recorded for it changes nothing.
#[tokio::test]
async fn a_remote_session_keeps_the_outcome_of_its_room() {
    let Some(w) = world().await else { return };
    let kinds = [
        json!({ "delivery_mode": "remote" }),
        json!({ "delivery_mode": "remote", "kind": "meeting", "meeting_type": "information" }),
    ];
    for extra in kinds {
        let s = w.session_of_new_people(extra.clone()).await;
        let early = w.enrol(s, Uuid::new_v4(), "beneficiary").await;
        w.attendance(early, "present").await;
        w.at(AFTER).await;
        assert_eq!(
            w.state(s).await,
            "missed",
            "attendance settled a remote session: {extra}"
        );
        w.attendance(early, "late").await;
        w.run().await;
        assert_eq!(
            w.state(s).await,
            "missed",
            "a late attendance settled a remote session: {extra}"
        );
        w.at("2027-01-04T10:00:00Z").await;
    }
}

/// The state a screen shows of a remote session: `to_launch` while its call is open and it has not started, in lists and
/// their filter too. Two agencies, each with its own join window.
#[tokio::test]
async fn a_remote_session_is_to_launch_from_its_join_window_to_its_start() {
    let Some(w) = world().await else { return };
    let Some(late) = world().await else { return };
    late.setting("occurrence.join_window_minutes", json!(3))
        .await;
    let (a, b) = (
        json!({ "delivery_mode": "remote" }),
        json!({ "delivery_mode": "remote" }),
    );
    let (s, l) = (w.session(a).await, late.session(b).await);
    let in_person = w.session_of_new_people(json!({})).await;
    // A joint session has no call of its own: its pupils' sessions have theirs.
    let joint = json!({ "kind": "joint", "delivery_mode": "remote" });
    let group = w.session_of_new_people(joint).await;
    let part = json!({ "parent_id": group, "delivery_mode": "remote" });
    let part = w.session_of_new_people(part).await;
    let stage = async |w: &W, id: Uuid| {
        let j = w
            .ok("GET", &format!("/v1/records/occurrence/{id}"), None)
            .await;
        let of = async |x: &str| {
            let path = format!("/v1/records/occurrence?f.stage={x}&limit=100");
            let l = w.ok("GET", &path, None).await;
            l["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["id"] == j["id"])
        };
        let shown = j["stage"].as_str().unwrap().to_string();
        assert!(
            of(&shown).await,
            "a list filters on the state shown, {shown}"
        );
        assert_eq!(
            of("to_launch").await,
            shown == "to_launch",
            "only what is to launch: {shown}"
        );
        shown
    };
    assert_eq!(stage(&w, s).await, "planned");
    for x in [&w, &late] {
        x.at("2027-01-04T15:52:00Z").await;
    }
    assert_eq!(
        stage(&w, s).await,
        "to_launch",
        "the call is open, the session has not started"
    );
    assert_eq!(
        stage(&late, l).await,
        "planned",
        "the other agency opens its calls later"
    );
    assert_eq!(
        stage(&w, in_person).await,
        "planned",
        "nothing to launch in person"
    );
    assert_eq!(stage(&w, part).await, "to_launch");
    assert_eq!(
        stage(&w, group).await,
        "in_progress",
        "a joint session is not launched itself"
    );
    late.at("2027-01-04T15:58:00Z").await;
    assert_eq!(stage(&late, l).await, "to_launch");
    late.at("2027-01-04T16:00:00Z").await;
    assert_eq!(
        stage(&late, l).await,
        "in_progress",
        "nothing is to launch once it has started"
    );
    // Cancelled while its call was open: that is what is said of it.
    w.ok(
        "POST",
        &format!("/v1/records/occurrence/{s}/cancel"),
        Some(json!({ "inputs": { "reason": "other", "detail": "Ill" } })),
    )
    .await;
    assert_eq!(
        stage(&w, s).await,
        "cancelled",
        "a cancelled session is not to launch"
    );
}

/// What a roster shows of a pupil follows their attendance, and the call they joined where nothing is recorded.
#[tokio::test]
async fn a_pupils_state_follows_their_attendance() {
    let Some(w) = world().await else { return };
    let s = w.session(json!({})).await;
    let child = w.enrol(s, w.child, "beneficiary").await;
    let state = async || {
        let path = format!("/v1/records/participation/{child}");
        w.ok("GET", &path, None).await["attendance_state"].clone()
    };
    assert_eq!(state().await, json!("expected"), "nothing is known yet");
    for (recorded, shown) in [
        ("present", "present"),
        ("absent_unexcused", "absent"),
        ("late", "late"),
        ("absent_excused", "absent"),
    ] {
        w.attendance(child, recorded).await;
        assert_eq!(state().await, json!(shown), "recorded {recorded}");
    }
    let path = format!("/v1/records/participation?f.occurrence_id={s}&f.attendance_state=absent");
    let j = w.ok("GET", &path, None).await;
    assert_eq!(
        j["items"].as_array().unwrap().len(),
        1,
        "a list filters on it: {j}"
    );
    let set = async |sql: &str| {
        w.db.exec(&format!(
            "UPDATE participations SET {sql} WHERE id = '{child}'"
        ))
        .await;
    };
    set("attendance = NULL, absence_reason = NULL, joined_at = now()").await;
    assert_eq!(
        state().await,
        json!("present"),
        "they joined the call and nobody recorded them"
    );
    set("status = 'removed'").await;
    assert_eq!(
        state().await,
        J::Null,
        "nothing is expected of someone taken off"
    );
}

/// The state shown is the session's own wherever its mark says nothing of that state.
#[tokio::test]
async fn a_mark_shows_only_in_the_states_it_is_about() {
    let Some(w) = world().await else { return };
    let s = w.session(json!({})).await;
    for (status, launch, closed) in [
        ("planned", "planned", "planned"),
        ("in_progress", "to_launch", "in_progress"),
        ("done", "done", "closed"),
        ("beneficiary_absent", "beneficiary_absent", "closed"),
        ("provider_absent", "provider_absent", "closed"),
        ("missed", "missed", "closed"),
        ("cancelled", "cancelled", "cancelled"),
        ("archived", "archived", "archived"),
    ] {
        for (phase, shown) in [("to_launch", launch), ("closed", closed)] {
            let set = format!("status = '{status}', phase = '{phase}'");
            w.db.exec(&format!("UPDATE occurrences SET {set} WHERE id = '{s}'"))
                .await;
            // Read in the table: a session put away is in no answer its staff get.
            w.db.exec(&format!(
                "DO $$ BEGIN ASSERT (SELECT stage FROM occurrences WHERE id = '{s}') = '{shown}',
                 '{status} marked {phase}'; END $$"
            ))
            .await;
        }
    }
}

/// A session by video the pupil did not join: its tutor is asked once whether it took place. Nobody is asked of one on
/// site, of one the pupil joined, of one the tutor missed too, or once the tutor has answered.
#[tokio::test]
async fn a_tutor_is_asked_whether_a_video_session_without_its_pupil_took_place() {
    let Some(w) = world().await else { return };
    let asked = async || {
        let j = w.ok("GET", "/test/messages", None).await;
        let of = |m: &&J| m["template"] == json!("message.occurrence.confirm_attendance");
        let all = j["items"].as_array().unwrap();
        all.iter().filter(of).count()
    };
    for (day, mode, tutor, pupil, outcome, total) in [
        ("05", "remote", true, false, "beneficiary_absent", 1),
        ("06", "remote", true, true, "done", 1),
        ("07", "remote", false, false, "missed", 1),
        ("08", "in_person", true, false, "beneficiary_absent", 1),
    ] {
        let s = w
            .session_of_new_people(json!({ "delivery_mode": mode,
                "starts_at": format!("2027-01-{day}T16:00:00Z"), "ends_at": format!("2027-01-{day}T17:00:00Z") }))
            .await;
        for (role, there) in [("provider", tutor), ("beneficiary", pupil)] {
            let p = w.enrol(s, Uuid::new_v4(), role).await;
            let how = match (mode, there) {
                ("remote", true) => format!("joined_at = '2027-01-{day}T16:05:00Z'"),
                ("remote", false) => continue,
                (_, true) => "attendance = 'present'".into(),
                (_, false) => "attendance = 'absent_unexcused'".into(),
            };
            w.db.exec(&format!("UPDATE participations SET {how} WHERE id = '{p}'"))
                .await;
        }
        w.at(&format!("2027-01-{day}T20:00:00Z")).await;
        assert_eq!(w.state(s).await, outcome, "{mode} {day}");
        assert_eq!(asked().await, total, "ASKED ONCE, for {mode} {outcome}");
        // They have no address here: what counts is that the email is written.
        let mails = "SELECT count(*) FROM deliveries WHERE template = 'message.occurrence.confirm_attendance_email'";
        let mails = w.db.scalar(mails).await;
        assert_eq!(mails, total as i64, "EMAILED ONCE, for {mode} {outcome}");
        if day == "05" {
            // Staff answer for the tutor, the other way round and back: they are not asked again.
            for (command, inputs) in [
                ("confirm_held", json!({})),
                ("absent_beneficiary", json!({ "reason": "illness" })),
            ] {
                let path = format!("/v1/commands/occurrences/{s}/{command}");
                w.ok("POST", &path, Some(json!({ "inputs": inputs }))).await;
                w.run().await;
            }
            assert_eq!(w.state(s).await, "beneficiary_absent");
            assert_eq!(asked().await, 1, "asked what is ALREADY ANSWERED");
        }
    }
}

/// A meeting by who came, of each type and mode: its animator (its provider here) and the people it was for. By video it
/// is who connected; on site, for an information meeting, who was recorded, whether its animator was or not.
#[tokio::test]
async fn a_meeting_ends_as_who_came_says() {
    let Some(w) = world().await else { return };
    let mut all = vec![];
    for (mode, kind, both, animator, people) in [
        (
            "remote",
            "information",
            "done",
            "beneficiary_absent",
            "missed",
        ),
        ("remote", "welcome", "done", "missed", "missed"),
        (
            "in_person",
            "information",
            "done",
            "beneficiary_absent",
            "done",
        ),
    ] {
        for (a, b, outcome) in [
            (true, true, both),
            (true, false, animator),
            (false, true, people),
            (false, false, "missed"),
        ] {
            let s = w
                .session_of_new_people(
                    json!({ "kind": "meeting", "meeting_type": kind, "delivery_mode": mode }),
                )
                .await;
            for (role, there) in [("provider", a), ("beneficiary", b)] {
                let p = w.enrol(s, Uuid::new_v4(), role).await;
                let how = match (mode, there) {
                    ("remote", true) => "joined_at = '2027-01-04T16:05:00Z'",
                    ("remote", false) => continue,
                    (_, true) => "attendance = 'present'",
                    // The call says nothing of a meeting on site.
                    (_, false) => "joined_at = '2027-01-04T16:05:00Z'",
                };
                w.db.exec(&format!("UPDATE participations SET {how} WHERE id = '{p}'"))
                    .await;
            }
            all.push((
                s,
                format!("{mode} {kind}, animator {a}, people {b}"),
                outcome,
            ));
        }
    }
    w.at(AFTER).await;
    let mut wrong = vec![];
    for (s, case, outcome) in &all {
        let got = w.state(*s).await;
        if got != *outcome {
            wrong.push(format!("ENDS AS, {case}: {got}, not {outcome}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    // On site, someone recorded later settles it again.
    let (alone, ..) = &all[9];
    let p = w.enrol(*alone, Uuid::new_v4(), "beneficiary").await;
    w.attendance(p, "late").await;
    w.run().await;
    assert_eq!(w.state(*alone).await, "done", "someone came after all");
}
