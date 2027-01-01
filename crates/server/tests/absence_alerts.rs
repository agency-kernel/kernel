//! Who is told when someone has not joined a remote session, and when a pair's sessions are cancelled too often
//! (k-absence-alerts), once each, with each agency's own delays, counts and switches.
//! Real database, real HTTP router, controlled clock.
#![cfg(feature = "testkit")]

use std::collections::BTreeMap;
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, Record, Records, TenantId, Uuid, Value};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

struct W {
    db: TestDb,
    s: Shared,
    tenant: TenantId,
    site: Uuid,
    staff: String,
    staff_id: Uuid,
    tutor: Uuid,
    child: Uuid,
    parent: Uuid,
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
    let staff_id = staff;
    let staff = s.auth.issue(tenant, ActorId(staff), 3600).unwrap();
    let mut w = W {
        db,
        s,
        tenant,
        site,
        staff,
        staff_id,
        tutor: Uuid::nil(),
        child: Uuid::nil(),
        parent: Uuid::nil(),
    };
    w.at("2027-01-04T10:00:00Z").await;
    let at = Some(json!({ "site": site }));
    let t = w
        .ok("POST", "/test/scenarios/provider_ready", at.clone())
        .await;
    let f = w.ok("POST", "/test/scenarios/family_with_child", at).await;
    w.tutor = id(&t["tutor"]);
    w.child = id(&f["child"]);
    w.parent = id(&f["parent"]);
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
        let ctx = kernel_api::RequestCtx::user(self.tenant, ActorId(self.staff_id));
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
}

impl W {
    /// How many times each person was told `template`, by person.
    async fn told(&self, template: &str) -> BTreeMap<Uuid, usize> {
        let j = self.ok("GET", "/test/messages", None).await;
        let mut n = BTreeMap::new();
        for m in j["items"].as_array().unwrap() {
            if m["template"] == json!(format!("message.occurrence.{template}")) {
                *n.entry(id(&m["to"])).or_default() += 1;
            }
        }
        n
    }

    async fn joins(&self, session: Uuid, party: Uuid, at: &str) {
        let b = json!({ "occurrence_id": session, "party_id": party, "at": at });
        self.ok("POST", "/test/webhooks/joined", Some(b)).await;
        self.run().await;
    }

    /// The pupil is listed on the session, and has not joined.
    async fn on_the_roster(&self, session: Uuid, pupil: Uuid) {
        self.db
            .exec(&format!(
                "INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role, provider_id) \
                 VALUES ('{}', '{}', '{session}', '{}', '{pupil}', 'beneficiary', '{}')",
                self.tenant.0,
                Uuid::new_v4(),
                self.site,
                self.tutor
            ))
            .await;
        self.run().await;
    }

    /// The banner's two marks: the tutor's, the pupil's.
    async fn missing(&self, session: Uuid) -> (bool, bool) {
        let path = format!("/v1/records/occurrence/{session}");
        let j = self.ok("GET", &path, None).await;
        let on = |f: &str| j[f] == json!("missing");
        (on("provider_alert"), on("pupil_alert"))
    }

    async fn cancel(&self, session: Uuid, reason: &str) {
        self.cancel_with(
            session,
            json!({ "reason": reason, "detail": "Told by phone" }),
        )
        .await;
    }

    async fn cancel_with(&self, session: Uuid, inputs: J) {
        let path = format!("/v1/records/occurrence/{session}/cancel");
        self.ok("POST", &path, Some(json!({ "inputs": inputs })))
            .await;
        self.run().await;
    }

    /// A session of `pair` on a day of February 2027.
    async fn day(&self, pair: Uuid, d: u32) -> Uuid {
        self.session(json!({ "engagement_id": pair,
            "starts_at": format!("2027-02-{d:02}T16:00:00Z"), "ends_at": format!("2027-02-{d:02}T17:00:00Z") }))
            .await
    }

    /// How often the tutor was told that the pair's sessions are cancelled often.
    async fn often(&self) -> usize {
        let told = self.told("cancelled_often").await;
        told.get(&self.tutor).copied().unwrap_or_default()
    }

    /// The agency's own reasons to cancel a session at a school, by code.
    async fn reasons(&self, codes: &[&str]) -> Vec<Uuid> {
        let mgr = Uuid::new_v4();
        self.db
            .bootstrap_member(self.tenant, ActorId(mgr), self.site, "manager", &[])
            .await;
        let ctx = kernel_api::RequestCtx::user(self.tenant, ActorId(mgr));
        let text = |s: &str| Value::Text(s.into());
        let list = Record::from([
            ("code".into(), text("cancel_in_person")),
            ("label".into(), text("Reasons")),
        ]);
        let k = &self.s.kernel;
        let list = k.create(&ctx, "option_lists", list).await.unwrap();
        let mut ids = vec![];
        for code in codes {
            let v = Record::from([
                ("list_id".into(), list["id"].clone()),
                ("code".into(), text(code)),
                ("label".into(), text(code)),
            ]);
            let v = k.create(&ctx, "option_values", v).await.unwrap();
            let Value::Uuid(id) = v["id"] else {
                panic!("no id: {v:?}")
            };
            ids.push(id);
        }
        ids
    }

    /// An active pair at a school, of the tutor and the pupil.
    async fn pair(&self) -> Uuid {
        let (p, referent) = (Uuid::new_v4(), Uuid::new_v4());
        self.db
            .bootstrap_member(self.tenant, ActorId(referent), self.site, "referent", &[])
            .await;
        self.db
            .exec(&format!(
                "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, provider_id, beneficiary_id, referent_id, status, starts_on, delivery_mode) \
                 VALUES ('{}', '{p}', '{}', 'Maths', gen_random_uuid(), '{}', '{}', '{referent}', 'active', '2026-12-01', 'in_person')",
                self.tenant.0, self.site, self.tutor, self.child
            ))
            .await;
        p
    }
}

fn once(who: &[Uuid]) -> BTreeMap<Uuid, usize> {
    who.iter().map(|w| (*w, 1)).collect()
}

/// A pupil who has not joined: the tutor who is there, the pupil and family, and staff are told once, at the delay each
/// agency chose, and the banner goes when they join.
#[tokio::test]
async fn a_missing_pupil_is_told_once_at_the_agencys_delay() {
    let Some(a) = world().await else { return };
    let Some(b) = world().await else { return };
    b.setting("occurrence.pupil_late_minutes", json!(12)).await;
    let remote = || json!({ "delivery_mode": "remote" });
    let (s, l) = (a.session(remote()).await, b.session(remote()).await);
    for (w, x) in [(&a, s), (&b, l)] {
        w.at("2027-01-04T15:55:00Z").await;
        w.joins(x, w.tutor, "2027-01-04T15:55:00Z").await;
        w.at("2027-01-04T16:04:00Z").await;
        assert_eq!(
            w.missing(x).await,
            (false, false),
            "nobody is missing before the delay"
        );
        w.at("2027-01-04T16:05:00Z").await;
    }
    assert_eq!(
        a.missing(s).await,
        (false, true),
        "the pupil has not joined"
    );
    assert_eq!(
        b.missing(l).await,
        (false, false),
        "the other agency waits longer"
    );
    assert_eq!(
        b.told("pupil_missing").await,
        once(&[]),
        "nobody is told before the agency's delay"
    );
    b.at("2027-01-04T16:12:00Z").await;
    assert_eq!(b.missing(l).await, (false, true), "at its own delay");
    for (w, x) in [(&a, s), (&b, l)] {
        // What is due runs again.
        w.run().await;
        w.at("2027-01-04T16:20:00Z").await;
        assert_eq!(
            w.told("pupil_missing").await,
            once(&[w.tutor]),
            "the tutor is told once"
        );
        assert_eq!(
            w.told("pupil_missing_staff").await,
            once(&[w.staff_id]),
            "staff are told once"
        );
        assert_eq!(
            w.told("join_now").await,
            once(&[w.child, w.parent]),
            "the pupil and the family are told once"
        );
        w.on_the_roster(x, w.child).await;
        assert_eq!(w.missing(x).await, (false, true), "listed is not there");
        w.joins(x, w.child, "2027-01-04T16:21:00Z").await;
        assert_eq!(
            w.missing(x).await,
            (false, false),
            "the banner goes when they join"
        );
        assert_eq!(
            w.told("pupil_missing").await,
            once(&[w.tutor]),
            "joining tells nobody anything"
        );
    }
}

/// A session moved before it starts tells of nobody at the time it had, and once at its new one. (One under way moves no
/// more, so there is no second alert.)
#[tokio::test]
async fn a_moved_session_tells_who_is_missing_at_its_new_time() {
    let Some(w) = world().await else { return };
    let s = w.session(json!({ "delivery_mode": "remote" })).await;
    let to = json!({ "inputs": { "starts_at": "2027-01-04T17:00:00Z", "ends_at": "2027-01-04T18:00:00Z",
        "reason": "schedule_change" } });
    let path = format!("/v1/commands/occurrences/{s}/move");
    w.at("2027-01-04T15:00:00Z").await;
    w.ok("POST", &path, Some(to)).await;
    w.at("2027-01-04T16:30:00Z").await;
    assert_eq!(
        w.told("pupil_missing_staff").await,
        once(&[]),
        "told at THE TIME IT NO LONGER HAS"
    );
    w.at("2027-01-04T17:20:00Z").await;
    assert_eq!(
        w.told("pupil_missing_staff").await,
        once(&[w.staff_id]),
        "ONCE, at its new time"
    );
}

/// Nobody there: each is missing at their own delay, and the second says nothing of the first again.
#[tokio::test]
async fn a_missing_tutor_is_told_to_staff_and_each_agency_chooses_who_is_reported() {
    let Some(a) = world().await else { return };
    let Some(b) = world().await else { return };
    a.setting("occurrence.late_alert_minutes", json!(8)).await;
    b.setting("occurrence.missing_alerts", json!(["provider"]))
        .await;
    let remote = || json!({ "delivery_mode": "remote" });
    let (s, l) = (a.session(remote()).await, b.session(remote()).await);
    for w in [&a, &b] {
        w.at("2027-01-04T16:05:00Z").await;
        w.at("2027-01-04T16:08:00Z").await;
    }
    assert_eq!(a.missing(s).await, (true, true), "nobody has joined");
    assert_eq!(
        a.told("provider_missing_staff").await,
        once(&[a.staff_id]),
        "staff hear of the tutor once"
    );
    assert_eq!(
        a.told("pupil_missing_staff").await,
        once(&[a.staff_id]),
        "the tutor's absence repeats nothing of the pupil"
    );
    assert_eq!(
        b.missing(l).await,
        (true, false),
        "an agency reports only whom it lists"
    );
    assert_eq!(
        b.told("join_now").await,
        once(&[]),
        "nobody is told of someone the agency does not report"
    );
    a.at("2027-01-04T18:00:00Z").await;
    assert_eq!(
        a.missing(s).await,
        (false, false),
        "nobody is missing from a session that is over"
    );
}

/// Reporting nobody: no banner and no message, the tutor's late alert included.
#[tokio::test]
async fn an_agency_reports_nobody_missing() {
    let Some(w) = world().await else { return };
    w.setting("occurrence.missing_alerts", json!([])).await;
    let s = w.session(json!({ "delivery_mode": "remote" })).await;
    w.at("2027-01-04T16:05:00Z").await;
    assert_eq!(w.missing(s).await, (false, false));
    for t in [
        "pupil_missing",
        "join_now",
        "pupil_missing_staff",
        "provider_missing_staff",
        "provider_late",
        "you_are_late",
    ] {
        assert_eq!(w.told(t).await, once(&[]), "{t} is switched off");
    }
}

/// A pair whose sessions are cancelled too often: its tutor and staff are told by the one that reaches the agency's
/// count over its period, never the family, and not again by the next.
#[tokio::test]
async fn a_pair_that_cancels_too_often_is_told_once() {
    let Some(a) = world().await else { return };
    let Some(b) = world().await else { return };
    b.setting("occurrence.cancel_alert_count", json!(2)).await;
    b.setting("occurrence.cancel_alert_days", json!(7)).await;
    let (p, q) = (a.pair().await, b.pair().await);
    // A closed site says nothing of the pair, and neither does another pair's session.
    a.cancel(a.day(p, 1).await, "site_closed").await;
    let other = a.session_of_new_people(json!({})).await;
    a.cancel(other, "other").await;
    for d in [2, 3] {
        a.cancel(a.day(p, d).await, "beneficiary_unavailable").await;
    }
    assert_eq!(
        a.told("cancelled_often").await,
        once(&[]),
        "two are not too often here, and a closed site is not counted"
    );
    a.cancel(a.day(p, 4).await, "provider_unavailable").await;
    assert_eq!(
        a.told("cancelled_often").await,
        once(&[a.tutor]),
        "the third tells the tutor"
    );
    assert_eq!(
        a.told("cancelled_often_staff").await,
        once(&[a.staff_id]),
        "and staff"
    );
    // The next day, so that no hourly limit on messages stands in for the count.
    a.at("2027-01-05T10:00:00Z").await;
    a.cancel(a.day(p, 5).await, "other").await;
    assert_eq!(
        a.told("cancelled_often").await,
        once(&[a.tutor]),
        "the fourth says nothing again"
    );

    // The other agency counts two, over a week: ten days apart they are not together.
    b.cancel(b.day(q, 2).await, "other").await;
    b.at("2027-01-14T10:00:00Z").await;
    b.cancel(b.day(q, 3).await, "other").await;
    assert_eq!(
        b.told("cancelled_often").await,
        once(&[]),
        "ten days apart is outside the agency's week"
    );
    b.at("2027-01-15T10:00:00Z").await;
    b.cancel(b.day(q, 4).await, "other").await;
    assert_eq!(
        b.told("cancelled_often").await,
        once(&[b.tutor]),
        "two in a week reach the agency's count"
    );
    // A pair that ends takes its coming sessions with it: nobody is told it cancels too often.
    let r = b.pair().await;
    for d in [16, 17, 18] {
        b.day(r, d).await;
    }
    let path = format!("/v1/records/engagement/{r}/end_pair");
    let end = json!({ "inputs": { "end_kind": "completed" } });
    b.ok("POST", &path, Some(end)).await;
    b.run().await;
    assert_eq!(
        b.told("cancelled_often").await,
        once(&[b.tutor]),
        "the end of a pair is no repeated cancellation"
    );
    b.setting("occurrence.cancel_alert_count", json!(0)).await;
    b.at("2027-01-30T10:00:00Z").await;
    for d in [8, 9] {
        b.cancel(b.day(q, d).await, "other").await;
    }
    assert_eq!(
        b.told("cancelled_often").await,
        once(&[b.tutor]),
        "at 0 nobody is told"
    );
}

/// An agency that shortens a tutor's commitment cancels the sessions past it: nobody of the pair did, so none counts, then
/// or with those a person cancels later.
#[tokio::test]
async fn a_shorter_commitment_is_no_repeated_cancellation() {
    let Some(w) = world().await else { return };
    w.setting("series.follow_engagement", json!("apply")).await;
    let p = w.pair().await;
    let b = json!({ "org_unit_id": w.site, "kind": "school_year", "name": "2026-2027", "starts_on": "2026-09-01",
        "ends_on": "2027-06-30", "time_zone": "Europe/Paris", "closed_days": [] });
    let period = w.ok("POST", "/v1/periods", Some(b)).await["id"].clone();
    let b = json!({ "site_id": w.site, "provider_id": w.tutor, "beneficiary_id": w.child, "period_id": period,
        "engagement_id": p, "title": "Maths", "starts_at": "2027-01-05T16:00:00Z", "time_zone": "Europe/Paris",
        "rrule": "FREQ=WEEKLY;BYDAY=TU", "duration_minutes": 60, "until_on": "2027-02-23",
        "roster": [{ "party_id": w.tutor, "role": "provider" }, { "party_id": w.child, "role": "beneficiary" }] });
    let j = w.ok("POST", "/v1/series", Some(b)).await;
    let planned: Vec<Uuid> = (j["occurrences"].as_array().unwrap().iter())
        .map(|o| id(&o["id"]))
        .collect();
    assert_eq!(planned.len(), 8, "{j}");
    let person = Uuid::now_v7();
    w.db.exec(&format!(
        "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, status, actor_id, \
           engagement_starts_on, engagement_months) \
         VALUES ('{}', '{person}', '{}', 'Ada', 'Low', 'tutor', 'active', '{}', '2026-10-31', 6)",
        w.tenant.0, w.site, w.tutor
    ))
    .await;
    // Until 31 January: the four sessions of February go.
    let b = json!({ "starts_on": "2026-10-31", "months": 3, "agreed_end_on": null });
    let path = format!("/v1/people/{person}/engagement");
    let j = w.ok("POST", &path, Some(b)).await;
    assert_eq!(j["cancelled"].as_array().unwrap().len(), 4, "{j}");
    // The day after each time, so that no hourly limit on messages stands in for the count.
    w.at("2027-01-05T10:00:00Z").await;
    assert_eq!(
        w.often().await,
        0,
        "a date the agency changed is told as a pair that cancels"
    );
    for s in &planned[1..3] {
        w.cancel(*s, "other").await;
    }
    w.at("2027-01-06T10:00:00Z").await;
    assert_eq!(
        w.often().await,
        0,
        "the planner's cancellations add to a person's two"
    );
    w.cancel(planned[3], "other").await;
    w.at("2027-01-07T10:00:00Z").await;
    assert_eq!(
        w.often().await,
        1,
        "a session of a series that a person cancels counts"
    );
}

/// It counts what happened, whoever may still read it: one put away counts, whatever a person writes as the detail. Told once per
/// period in whatever order the cancellations were written, and again a period later if it goes on.
#[tokio::test]
async fn repeated_cancellations_are_told_once_a_period() {
    let Some(w) = world().await else { return };
    let p = w.pair().await;
    let first = w.day(p, 2).await;
    w.cancel(first, "other").await;
    let path = format!("/v1/records/occurrence/{first}/archive");
    w.ok("POST", &path, Some(json!({ "inputs": {} }))).await;
    w.cancel(w.day(p, 3).await, "other").await;
    // Written by a person, the words of the pair's end are only words.
    let inputs = json!({ "reason": "other", "detail": "pair_ended" });
    w.at("2027-01-04T11:00:01Z").await;
    w.cancel_with(w.day(p, 4).await, inputs).await;
    assert_eq!(
        w.often().await,
        1,
        "three count, the one put away and the one with those words too"
    );
    // One that read its clock before the third and was written after it, a day later for the hourly limit's sake.
    let late = w.day(p, 5).await;
    let clock = json!({ "set": "2027-01-04T11:00:00Z" });
    w.ok("POST", "/test/clock", Some(clock)).await;
    let inputs = json!({ "inputs": { "reason": "other", "detail": "x" } });
    let path = format!("/v1/records/occurrence/{late}/cancel");
    w.ok("POST", &path, Some(inputs)).await;
    w.at("2027-01-05T12:00:00Z").await;
    assert_eq!(w.often().await, 1, "one written late tells nobody again");
    for (now, d) in [("2027-01-14T10:00:00Z", 6), ("2027-01-24T10:00:00Z", 7)] {
        w.at(now).await;
        w.cancel(w.day(p, d).await, "other").await;
    }
    assert_eq!(w.often().await, 1, "not at each one within the period");
    w.at("2027-02-04T12:00:00Z").await;
    w.cancel(w.day(p, 8).await, "other").await;
    assert_eq!(w.often().await, 2, "a period later, if it goes on");
}

/// An agency's own reasons: the ones it lists as saying nothing of the pair are left out, a closed site by default.
#[tokio::test]
async fn an_agency_chooses_the_reasons_that_do_not_count() {
    let Some(w) = world().await else { return };
    w.setting("occurrence.cancel_alert_count", json!(2)).await;
    let r = w.reasons(&["site_closed", "centre_shut", "ill"]).await;
    let p = w.pair().await;
    for d in [2, 3] {
        w.cancel_with(w.day(p, d).await, json!({ "reason_id": r[0] }))
            .await;
    }
    assert_eq!(w.often().await, 0, "a closed site is left out by default");
    let listed = json!(["site_closed", "centre_shut"]);
    w.setting("occurrence.cancel_alert_ignores", listed).await;
    w.cancel_with(w.day(p, 4).await, json!({ "reason_id": r[2] }))
        .await;
    w.cancel_with(w.day(p, 5).await, json!({ "reason_id": r[1] }))
        .await;
    assert_eq!(w.often().await, 0, "and so is what the agency adds");
    w.cancel_with(w.day(p, 6).await, json!({ "reason_id": r[2] }))
        .await;
    assert_eq!(w.often().await, 1, "its other reasons count");
}

/// Whoever is accounted for is not missing, one already told of is not told of twice, a substitute hears it as the
/// tutor does, and a session on site has no such banner.
#[tokio::test]
async fn who_is_missing_and_who_is_told() {
    let Some(w) = world().await else { return };
    let remote = || json!({ "delivery_mode": "remote" });
    let s = w.session(remote()).await;
    for (party, role) in [(w.child, "beneficiary"), (w.tutor, "provider")] {
        w.db.exec(&format!(
            "INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role, provider_id, attendance) \
             VALUES ('{}', '{}', '{s}', '{}', '{party}', '{role}', '{}', 'absent_excused')",
            w.tenant.0,
            Uuid::new_v4(),
            w.site,
            w.tutor
        ))
        .await;
    }
    w.at("2027-01-04T16:06:00Z").await;
    assert_eq!(
        w.missing(s).await,
        (false, false),
        "an absence recorded already is not reported"
    );

    let Some(w) = world().await else { return };
    let s = w.session(json!({})).await;
    w.at("2027-01-04T16:06:00Z").await;
    assert_eq!(
        w.missing(s).await,
        (false, false),
        "nobody joins a session on site"
    );

    let Some(w) = world().await else { return };
    w.setting("occurrence.late_alert_minutes", json!(20)).await;
    let s = w.session(remote()).await;
    let at = Some(json!({ "site": w.site }));
    let t = w.ok("POST", "/test/scenarios/provider_ready", at).await;
    let substitute = id(&t["tutor"]);
    w.db.exec(&format!(
        "UPDATE occurrences SET substitute_id = '{substitute}' WHERE id = '{s}'"
    ))
    .await;
    w.at("2027-01-04T16:05:00Z").await;
    let told = once(&[w.tutor, substitute]);
    assert_eq!(
        w.told("pupil_missing").await,
        told,
        "the substitute is told too"
    );
    w.setting("occurrence.pupil_late_minutes", json!(30)).await;
    w.at("2027-01-04T16:20:00Z").await;
    assert_eq!(
        w.missing(s).await,
        (true, true),
        "a longer delay makes nobody present"
    );
    w.at("2027-01-04T16:30:00Z").await;
    assert_eq!(w.told("pupil_missing").await, told, "nor tells it twice");
}
