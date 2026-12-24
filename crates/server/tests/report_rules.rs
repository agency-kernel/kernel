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
use kernel_api::{ActorId, Clock, PortError, RequestCtx, TenantId, Uuid};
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
