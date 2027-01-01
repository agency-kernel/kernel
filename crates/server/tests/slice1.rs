//! Slice 1 end to end over HTTP, on a real database (the `testkit` feature): the hard edge cases 1, 3 and 4 of
//! docs/feature-gaps.md §2.2, same-tenant scope probes generated from the blueprints, dev JWT auth, and the
//! `subject_only` sign command.
#![cfg(feature = "testkit")]

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use chrono::{DateTime, TimeDelta, Timelike, Utc};
use chrono_tz::Tz;
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{
    ActorId, Clock, ConfigKey, PortError, Record, RecordId, Records, RequestCtx, Settings,
    TenantId, Uuid, Value,
};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

struct W {
    db: TestDb,
    s: Shared,
    tenant: TenantId,
    site: Uuid,
    network: Uuid,
    admin: String,
    admin_id: Uuid,
}

/// One request to the app, as [`W::call`] sends it; free of the world so a probe can run on its own task.
async fn send(
    s: Shared,
    method: &str,
    path: &str,
    tok: Option<&str>,
    acting: Option<Uuid>,
    body: Option<J>,
) -> (StatusCode, J) {
    let mut b = Request::builder().method(method).uri(path);
    if let Some(t) = tok {
        b = b.header("authorization", format!("Bearer {t}"));
    }
    if let Some(a) = acting {
        b = b.header("x-acting-for", a.to_string());
    }
    let req = match body {
        Some(j) => b
            .header("content-type", "application/json")
            .body(Body::from(j.to_string()))
            .unwrap(),
        None => b.body(Body::empty()).unwrap(),
    };
    let resp = app(s).oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(J::Null))
}

async fn world() -> Option<W> {
    world_with(&[]).await
}

/// The world with platform values of declared keys (the host's configuration).
async fn world_with(platform: &[(&str, J)]) -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org(tenant, &[(net, None), (site, Some(net))]).await;
    let admin = Uuid::new_v4();
    db.bootstrap_admin(tenant, ActorId(admin), net, &[net])
        .await;
    // The test runner's own identity: the only role that may mint tokens and build scenarios.
    db.bootstrap_member(tenant, ActorId(admin), net, "test_admin", &[])
        .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let m = manifest::tutoring();
    let s = Arc::new(AppState {
        kernel: Arc::new(
            platform
                .iter()
                .fold(db.kernel(clock.clone()), |k, (key, v)| {
                    k.with_platform_setting(key, v.clone()).unwrap()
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
    let admin_id = admin;
    let admin = s.auth.issue(tenant, ActorId(admin), 3600).unwrap();
    Some(W {
        db,
        s,
        tenant,
        site,
        network: net,
        admin,
        admin_id,
    })
}

fn at(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

fn uuid(j: &J) -> Uuid {
    Uuid::parse_str(j.as_str().unwrap_or_else(|| panic!("not a uuid: {j}"))).unwrap()
}

impl W {
    async fn call(
        &self,
        method: &str,
        path: &str,
        tok: Option<&str>,
        acting: Option<Uuid>,
        body: Option<J>,
    ) -> (StatusCode, J) {
        send(self.s.clone(), method, path, tok, acting, body).await
    }

    async fn ok(&self, method: &str, path: &str, tok: &str, body: Option<J>) -> J {
        let (st, j) = self.call(method, path, Some(tok), None, body).await;
        assert!(st.is_success(), "{method} {path}: {st} {j}");
        j
    }

    async fn clock(&self, t: DateTime<Utc>) {
        self.ok(
            "POST",
            "/test/clock",
            &self.admin.clone(),
            Some(json!({ "set": t })),
        )
        .await;
    }

    async fn run_timers(&self) -> J {
        let j = self
            .ok("POST", "/test/timers/run", &self.admin.clone(), None)
            .await;
        assert_eq!(
            (&j["jobs"]["dead"], &j["jobs"]["retried"]),
            (&json!(0), &json!(0)),
            "job failures: {j}"
        );
        j
    }

    async fn messages(&self) -> Vec<J> {
        let j = self
            .ok("GET", "/test/messages", &self.admin.clone(), None)
            .await;
        j["items"].as_array().unwrap().clone()
    }

    /// Captured messages of the lateness timer (the pack's automations send reminders and cancel notices too).
    async fn alerts(&self) -> Vec<J> {
        self.messages()
            .await
            .into_iter()
            .filter(|m| {
                m["template"] == "message.occurrence.provider_late"
                    || m["template"] == "message.occurrence.you_are_late"
            })
            .collect()
    }

    async fn scenario(&self, name: &str, body: J) -> J {
        self.ok(
            "POST",
            &format!("/test/scenarios/{name}"),
            &self.admin.clone(),
            Some(body),
        )
        .await
    }

    /// (tutor id, tutor token)
    async fn tutor(&self) -> (Uuid, String) {
        let j = self
            .scenario("provider_ready", json!({ "site": self.site }))
            .await;
        (uuid(&j["tutor"]), j["token"].as_str().unwrap().to_string())
    }

    /// (parent id, child id, parent token)
    async fn family(&self) -> (Uuid, Uuid, String) {
        let j = self
            .scenario("family_with_child", json!({ "site": self.site }))
            .await;
        (
            uuid(&j["parent"]),
            uuid(&j["child"]),
            j["token"].as_str().unwrap().to_string(),
        )
    }

    async fn school_year(&self, closed: &[&str]) -> Uuid {
        let j = self
            .ok(
                "POST",
                "/v1/periods",
                &self.admin.clone(),
                Some(json!({
                    "org_unit_id": self.site, "kind": "school_year", "name": "2026-2027",
                    "starts_on": "2026-09-01", "ends_on": "2027-06-30", "time_zone": "Europe/Paris",
                    "closed_days": closed,
                })),
            )
            .await;
        uuid(&j["id"])
    }

    /// A new tutor and a new child: (tutor, child).
    async fn pair(&self) -> (Uuid, Uuid) {
        let (tutor, _) = self.tutor().await;
        let (_, child, _) = self.family().await;
        (tutor, child)
    }

    async fn series(
        &self,
        tutor: Uuid,
        child: Uuid,
        period: Uuid,
        starts_at: &str,
        rrule: &str,
    ) -> (StatusCode, J) {
        self.series_in("in_person", tutor, child, period, starts_at, rrule)
            .await
    }

    async fn series_in(
        &self,
        mode: &str,
        tutor: Uuid,
        child: Uuid,
        period: Uuid,
        starts_at: &str,
        rrule: &str,
    ) -> (StatusCode, J) {
        self.call(
            "POST",
            "/v1/series",
            Some(&self.admin.clone()),
            None,
            Some(json!({
                "site_id": self.site, "provider_id": tutor, "beneficiary_id": child, "period_id": period,
                "title": "Maths", "starts_at": starts_at, "time_zone": "Europe/Paris", "rrule": rrule,
                "duration_minutes": 60, "delivery_mode": mode,
            })),
        )
        .await
    }

    async fn occurrences(&self, tok: &str) -> Vec<J> {
        let j = self.ok("GET", "/v1/occurrences?limit=200", tok, None).await;
        let mut v = j["items"].as_array().unwrap().clone();
        v.sort_by_key(|o| o["starts_at"].as_str().unwrap().to_string());
        v
    }

    async fn joined(&self, occurrence: Uuid, party: Uuid, t: DateTime<Utc>) {
        self.ok(
            "POST",
            "/test/webhooks/joined",
            &self.admin.clone(),
            Some(json!({ "occurrence_id": occurrence, "party_id": party, "at": t })),
        )
        .await;
    }

    /// A delegation record: `actor` may act for `subject` (until `until`), written by the coordinator.
    async fn delegate(&self, actor: Uuid, subject: Uuid, until: Option<DateTime<Utc>>) {
        let ctx = RequestCtx::user(self.tenant, ActorId(self.admin_id));
        self.s
            .kernel
            .create(
                &ctx,
                "delegations",
                Record::from([
                    ("actor_id".to_string(), Value::Uuid(actor)),
                    ("subject_id".to_string(), Value::Uuid(subject)),
                    ("org_unit_id".to_string(), Value::Uuid(self.site)),
                    ("until".to_string(), until.map_or(Value::Null, Value::Time)),
                ]),
            )
            .await
            .unwrap();
    }

    async fn edit(&self, tok: &str, occ: &str, body: J) -> (StatusCode, J) {
        self.call(
            "POST",
            &format!("/v1/occurrences/{occ}/edit"),
            Some(tok),
            None,
            Some(body),
        )
        .await
    }

    /// (local start, status) of every occurrence, oldest first.
    async fn shape(&self) -> Vec<(String, String)> {
        self.occurrences(&self.admin.clone())
            .await
            .iter()
            .map(|o| {
                (
                    o["local_start"].as_str().unwrap()[..16].to_string(),
                    o["status"].as_str().unwrap().to_string(),
                )
            })
            .collect()
    }

    async fn done(self) {
        let W { db, s, .. } = self;
        drop(s);
        db.drop_db().await;
    }
}

/// Edge case 1: a weekly 17:00 series in the agency zone (Europe/Paris) across the autumn change, created from a
/// device 8 hours ahead (Asia/Tokyo). Every occurrence stays 17:00 agency time, one entry each; a "this and
/// following" move from the third occurrence keeps every id (no duplicate in a synced calendar).
#[tokio::test]
async fn edge_1_dst_and_far_viewer() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-10-01T08:00:00Z")).await;
    let period = w.school_year(&[]).await;
    let (tutor, _) = w.tutor().await;
    let (_, child, parent_tok) = w.family().await;
    // The device shows 13 Oct 00:00 in Tokyo; it sends the instant and the agency zone, never its own.
    let tokyo: Tz = "Asia/Tokyo".parse().unwrap();
    let (st, j) = w
        .series(
            tutor,
            child,
            period,
            "2026-10-12T15:00:00Z",
            "FREQ=WEEKLY;COUNT=6",
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let old_series = uuid(&j["series"]["id"]);
    let before = w.occurrences(&parent_tok).await;
    assert_eq!(before.len(), 6);
    let mut tokyo_hours = BTreeSet::new();
    for o in &before {
        assert!(
            o["local_start"].as_str().unwrap().ends_with("T17:00:00"),
            "{o}"
        );
        tokyo_hours.insert(
            at(o["starts_at"].as_str().unwrap())
                .with_timezone(&tokyo)
                .hour(),
        );
    }
    // Agency time is the anchor: the far viewer's clock moves (00:00, then 01:00 after Paris leaves summer time).
    assert_eq!(tokyo_hours, BTreeSet::from([0, 1]));
    let utc_hours: Vec<u32> = before
        .iter()
        .map(|o| at(o["starts_at"].as_str().unwrap()).hour())
        .collect();
    assert_eq!(utc_hours, vec![15, 15, 16, 16, 16, 16]);

    // Move the third and following to 18:00.
    let third = before[2]["id"].as_str().unwrap().to_string();
    let edited = w
        .ok(
            "POST",
            &format!("/v1/occurrences/{third}/edit"),
            &w.admin.clone(),
            Some(json!({ "scope": "following", "local_time": "18:00:00" })),
        )
        .await;
    assert_eq!(edited["items"].as_array().unwrap().len(), 4, "{edited}");
    let after = w.occurrences(&parent_tok).await;
    let ids = |v: &[J]| {
        v.iter()
            .map(|o| o["id"].as_str().unwrap().to_string())
            .collect::<BTreeSet<_>>()
    };
    assert_eq!(after.len(), 6, "no duplicate, nothing lost");
    assert_eq!(ids(&before), ids(&after), "every occurrence keeps its id");
    let locals: Vec<String> = after
        .iter()
        .map(|o| o["local_start"].as_str().unwrap()[11..16].to_string())
        .collect();
    assert_eq!(
        locals,
        ["17:00", "17:00", "18:00", "18:00", "18:00", "18:00"]
    );
    let days: BTreeSet<String> = after
        .iter()
        .map(|o| o["local_start"].as_str().unwrap()[..10].to_string())
        .collect();
    assert_eq!(days.len(), 6, "one entry per day");
    let new_series: BTreeSet<Uuid> = after[2..].iter().map(|o| uuid(&o["series_id"])).collect();
    assert_eq!(new_series.len(), 1);
    let new_series = new_series.into_iter().next().unwrap();
    assert_ne!(new_series, old_series);
    let s = w
        .ok(
            "GET",
            &format!("/v1/series/{new_series}"),
            &w.admin.clone(),
            None,
        )
        .await;
    assert_eq!(uuid(&s["split_from"]), old_series);
    assert!(
        s["local_start"].as_str().unwrap().ends_with("T18:00:00"),
        "{s}"
    );
    w.done().await;
}

/// Edge case 3: monthly on the 31st across the period end: the last day of short months, none on a closed day,
/// none after the period end; a series starting after the period end is refused with the end date.
#[tokio::test]
async fn edge_3_monthly_on_the_31st_across_the_period_end() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-10-01T08:00:00Z")).await;
    let period = w.school_year(&["2026-12-31"]).await;
    let (tutor, _) = w.tutor().await;
    let (_, child, parent_tok) = w.family().await;
    let (st, j) = w
        .series(tutor, child, period, "2026-10-31T16:00:00Z", "FREQ=MONTHLY")
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let days: Vec<String> = w
        .occurrences(&parent_tok)
        .await
        .iter()
        .map(|o| {
            let l = o["local_start"].as_str().unwrap();
            assert!(l.ends_with("T17:00:00"), "{o}");
            l[..10].to_string()
        })
        .collect();
    assert_eq!(
        days,
        [
            "2026-10-31",
            "2026-11-30",
            "2027-01-31",
            "2027-02-28",
            "2027-03-31",
            "2027-04-30",
            "2027-05-31",
            "2027-06-30",
        ]
    );
    let (st, j) = w
        .series(tutor, child, period, "2027-07-31T15:00:00Z", "FREQ=MONTHLY")
        .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{j}");
    assert_eq!(j["code"], "series.after_period_end");
    assert_eq!(j["params"]["period_end"], "2027-06-30");
    w.done().await;
}

/// Edge case 4: the provider joins at start+4:59, the beneficiary never joins; at start+5:01 it is too late to cancel,
/// and a session stored as cancelled stays so: no lateness alert, no message, no report. The control session (provider
/// at 5:01) shows the alert does fire.
#[tokio::test]
async fn edge_4_derived_status_at_the_boundary() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-12-01T08:00:00Z")).await;
    let period = w.school_year(&[]).await;
    let (tutor, _) = w.tutor().await;
    let (_, child, _) = w.family().await;
    // SMS goes to a verified contact point only (in-app needs none); a reserved test number.
    w.db.add_contact_point(
        w.tenant,
        kernel::testkit::ContactPoint::verified(tutor, "sms", "+15550100", &["session_updates"]),
    )
    .await;
    let s = at("2026-12-07T16:00:00Z");
    let (_, a) = w
        .series_in(
            "remote",
            tutor,
            child,
            period,
            "2026-12-07T16:00:00Z",
            "FREQ=WEEKLY;COUNT=1",
        )
        .await;
    let (_, b) = w
        .series_in(
            "remote",
            tutor,
            child,
            period,
            "2026-12-08T16:00:00Z",
            "FREQ=WEEKLY;COUNT=1",
        )
        .await;
    let occ_a = uuid(&a["occurrences"][0]["id"]);
    let occ_b = uuid(&b["occurrences"][0]["id"]);
    let m = |s: i64| TimeDelta::seconds(s);

    // Provider joins one second before the deadline.
    w.clock(s + m(299)).await;
    w.joined(occ_a, tutor, s + m(299)).await;
    w.clock(s + m(300)).await;
    w.run_timers().await;
    assert!(w.alerts().await.is_empty(), "no lateness alert");
    let o = w
        .ok(
            "GET",
            &format!("/v1/occurrences/{occ_a}"),
            &w.admin.clone(),
            None,
        )
        .await;
    assert_eq!(o["status"], "in_progress");
    w.clock(s + m(301)).await;
    let (st, j) = w
        .edit(
            &w.admin.clone(),
            &occ_a.to_string(),
            json!({ "scope": "this", "cancel": { "reason": "provider_unavailable" } }),
        )
        .await;
    assert_eq!(
        (st.as_u16(), &j["code"]),
        (409, &json!("occurrence.already_started")),
        "{j}"
    );
    // One cancelled under way before that was refused (stored as such) stays cancelled.
    w.db.exec(&format!(
        "UPDATE occurrences SET status = 'cancelled' WHERE id = '{occ_a}'"
    ))
    .await;
    // The end of the session passes: the derived status does not touch a cancelled session.
    w.clock(s + TimeDelta::hours(2)).await;
    w.run_timers().await;
    let o = w
        .ok(
            "GET",
            &format!("/v1/occurrences/{occ_a}"),
            &w.admin.clone(),
            None,
        )
        .await;
    assert_eq!(o["status"], "cancelled");
    assert!(w.alerts().await.is_empty(), "no SMS, no message");
    assert_eq!(w.db.count(w.tenant, "reports").await, 0, "no report");

    // Control: the provider joins at 5:01 the next day; at 5:00 both are told.
    let sb = at("2026-12-08T16:00:00Z");
    w.clock(sb + m(300)).await;
    w.run_timers().await;
    w.joined(occ_b, tutor, sb + m(301)).await;
    // The pack's day-before reminder (a durable automation job): session b's ran on time and reached the child;
    // session a's ran late, when a had already started, so its condition (still planned) skipped it. The evening
    // reminder fired on Monday at 18:00 exactly (the clock was set to that instant) and reached b's tutor.
    let reminders: Vec<J> = w
        .messages()
        .await
        .into_iter()
        .filter(|m| m["template"] == "message.occurrence.reminder")
        .collect();
    assert_eq!(reminders.len(), 2, "{reminders:?}");
    assert!(
        reminders.iter().all(|r| uuid(&r["record"]) == occ_b),
        "{reminders:?}"
    );
    let mut to: Vec<Uuid> = reminders.iter().map(|r| uuid(&r["to"])).collect();
    to.sort();
    let mut want = vec![tutor, child];
    want.sort();
    assert_eq!(
        to, want,
        "one to the tutor (evening), one to the child (day before)"
    );
    let msgs = w.alerts().await;
    let mut got: Vec<(String, String)> = msgs
        .iter()
        .map(|x| {
            (
                x["template"].as_str().unwrap().to_string(),
                x["channel"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    got.sort();
    assert_eq!(
        got,
        [
            (
                "message.occurrence.provider_late".to_string(),
                "in_app".to_string()
            ),
            (
                "message.occurrence.you_are_late".to_string(),
                "sms".to_string()
            ),
        ]
    );
    let to: BTreeSet<Uuid> = msgs.iter().map(|x| uuid(&x["to"])).collect();
    assert_eq!(to, BTreeSet::from([tutor, child]));
    w.done().await;
}

/// Nobody joins a session held on site, so nobody is late to it there: neither the tutor nor the family is told. The
/// same session held remotely tells the tutor, the pupil and the guardian.
#[tokio::test]
async fn a_session_on_site_tells_nobody_the_tutor_is_late() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-12-01T08:00:00Z")).await;
    let period = w.school_year(&[]).await;
    let mut told = vec![];
    for (mode, day, phone) in [("in_person", 7, 0), ("remote", 8, 2)] {
        let (tutor, _) = w.tutor().await;
        let (parent, child, _) = w.family().await;
        for (who, n) in [(tutor, phone), (parent, phone + 1)] {
            let phone = format!("+1555010{n}");
            w.db.add_contact_point(
                w.tenant,
                kernel::testkit::ContactPoint::verified(who, "sms", &phone, &["session_updates"]),
            )
            .await;
        }
        let start = format!("2026-12-{day:02}T16:00:00Z");
        let (st, j) = w
            .series_in(mode, tutor, child, period, &start, "FREQ=WEEKLY;COUNT=1")
            .await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        w.clock(at(&start) + TimeDelta::minutes(6)).await;
        w.run_timers().await;
        let to: BTreeSet<Uuid> = w.alerts().await.iter().map(|x| uuid(&x["to"])).collect();
        told.push((mode, to, BTreeSet::from([tutor, parent, child])));
    }
    let [(_, on_site, _), (_, all, remote)] = &told[..] else {
        unreachable!()
    };
    assert!(
        on_site.is_empty(),
        "AN ON-SITE SESSION SAYS THE TUTOR IS LATE: {on_site:?}"
    );
    assert_eq!(all, remote, "a remote session tells all three");
    w.done().await;
}

/// Same-tenant scope probes, generated from the blueprints: for every listed entity, a record is the caller's
/// if one of its User-reference fields (access attributes of type User) is the caller or one of their children.
/// Same-tenant scope probes generated from the route registry (`routes.yaml`) and the blueprints (guard GA3).
/// Two tutors and two families. For every `list` route whose entity has User-reference attributes (party scope),
/// each probe sees only records naming them; for every route with `{id}` (detail, write, command) on an entity
/// that has records, each probe gets 404 on every record of the other pair. A registry route that cannot be
/// probed must be named in `UNPROBED` with the reason.
// Four workers: the id probes run four at a time, one per connection of the test kernel's pool (`PROBES_AT_ONCE`).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn same_tenant_scope_probes() {
    // One person sends a write per route and foreign record: the subject is access, not the edge's rates.
    let rates = server::edge::widest_rates(manifest::tutoring());
    let Some(w) = world_with(&rates).await else {
        return;
    };
    w.clock(at("2026-10-01T08:00:00Z")).await;
    let period = w.school_year(&[]).await;
    let mut pairs = vec![];
    for i in 0..2 {
        let (tutor, tutor_tok) = w.tutor().await;
        let (parent, child, parent_tok) = w.family().await;
        let start = format!("2026-10-1{}T15:00:00Z", 2 + i);
        let (st, j) = w
            .series(tutor, child, period, &start, "FREQ=WEEKLY;COUNT=3")
            .await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        pairs.push((
            (tutor, tutor_tok, vec![tutor]),
            (parent, parent_tok, vec![parent, child]),
        ));
    }
    // Routes whose records this world does not create (reports exist only after a delivery is done).
    const UNPROBED: &[(&str, &str)] = &[
        (
            "/v1/me/activity",
            "it has no records of its own and takes no person: covered by activity.rs a_person_reads_what_they_did_newest_first (another tutor, staff, another agency, acting for someone)",
        ),
        (
            "/v1/onboarding/{id}/training",
            "no list route for individuals in this world (the generic edge serves them): covered by training_step.rs a_certificate_checked_by_staff_opens_the_step (another agency's coordinator, the person themself)",
        ),
        (
            "/v1/onboarding/{id}/steps/{step}",
            "no list route for individuals in this world (the generic edge serves them): covered by onboarding.rs a_hidden_person_takes_no_step (another site's coordinator, another tenant)",
        ),
        (
            "/v1/onboarding/{id}/sign/{step}",
            "no list route for individuals in this world (the generic edge serves them): covered by onboarding.rs a_person_signs_their_commitments_alone (another guardian reads it as unknown; staff, a coordinator and a guardian acting for a child are refused)",
        ),
        (
            "/v1/onboarding/steps/{step}",
            "its people are ids in the body, not the path: covered by onboarding.rs a_step_for_several_people_judges_each_as_the_single_one (another site's person, an unknown id, another agency's member)",
        ),
        (
            "/v1/individuals/{id}/learning-content",
            "no list route for individuals in this world (the generic edge serves them): covered by content.rs a_role_without_the_right_never_gets_a_link (another site's pupil) and two_agencies_open_their_own_content_only",
        ),
        (
            "/v1/individuals/{id}/learning-content/offered",
            "no list route for individuals in this world (the generic edge serves them): covered by content.rs a_role_without_the_right_never_gets_a_link (another site's pupil)",
        ),
        (
            "/v1/onboarding/{id}",
            "no list route for individuals in this world (the generic edge serves them): covered by onboarding.rs a_hidden_person_reads_like_an_unknown_one (another site's coordinator, another agency)",
        ),
        (
            "/v1/sign-up",
            "no record id and no member: the caller's own sign-up state under the provider's token (dev-token builds answer auth.idp_unavailable); covered by signin.rs the_sign_up_screen_reads_the_terms_version_and_the_callers_own_open_request (another subject, another agency)",
        ),
        (
            "/v1/memberships/{id}/end",
            "membership has no list route of its own (the generic records edge lists it): covered by signin.rs an_ended_role_closes_the_next_request_with_the_same_token (a writer who could not grant the role, one's own role, another tenant's membership)",
        ),
        (
            "/v1/commands/report_sections/{id}/reopen_for_roster",
            "run by the roster's own principal only, never by a person: covered by reports.rs (a validated or signed report closes the roster)",
        ),
        (
            "/v1/people/{id}/invite",
            "people have no list route here: covered by invite_person.rs who_may_not_invite_a_person_learns_nothing_of_them (another unit's coordinator, another agency, a tutor)",
        ),
        (
            "/v1/people/{id}/engagement",
            "people have no list route here: covered by pair_extend.rs a_change_waits_for_staff_where_the_agency_says_so (the tutor, the family, another agency)",
        ),
        (
            "/v1/bookings/{id}/invited",
            "no meeting in this world: covered by booking.rs a_meeting_is_for_the_people_it_is_meant_for (403 for a tutor; 404 for another school's coordinator and another agency's)",
        ),
        (
            "/v1/bookings/{id}/invite",
            "no meeting in this world: covered by booking.rs people_are_invited_once_a_series (403 for a tutor and for staff of another school who see the meeting; 404 for another agency)",
        ),
        (
            "/v1/bookings/open",
            "no meeting in this world, and one is offered to people it does not name: covered by booking.rs (another audience, another school, another agency)",
        ),
        (
            "/v1/commands/event_guests/{id}/erase_guest",
            "no event has a guest in this world: covered by event_guests.rs a_guest_is_read_by_the_sites_staff_only (another site's staff, the event's tutor, another agency)",
        ),
        (
            "/v1/commands/event_summaries/{id}/fill_in",
            "no field event has started in this world: covered by planning_server.rs a_field_event_opens_its_summary_when_it_starts_and_keeps_its_first_writer (another tutor, the family and another site's coordinator)",
        ),
        (
            "/v1/commands/event_summaries/{id}/rewrite",
            "no field event has started in this world: covered by planning_server.rs a_field_event_opens_its_summary_when_it_starts_and_keeps_its_first_writer (another tutor, the family and another site's coordinator)",
        ),
        (
            "/v1/commands/invitations/{id}/invite",
            "no invitation in this world (staff only, no party attribute): covered by kernel tests::identity (a tutor sees no invitation)",
        ),
        (
            "/v1/commands/invitations/{id}/resend",
            "no invitation in this world (staff only, no party attribute): covered by kernel tests::identity (a tutor sees no invitation)",
        ),
        (
            "/v1/commands/invitations/{id}/withdraw",
            "no invitation in this world (staff only, no party attribute): covered by kernel tests::identity (a tutor sees no invitation)",
        ),
        (
            "/v1/commands/signups/{id}/decline",
            "no sign-up request in this world (filed with the identity provider's token): covered by kernel tests::signup (a site coordinator, a tutor and another agency's coordinator see none)",
        ),
        (
            "/v1/signups/{id}/approve",
            "no sign-up request in this world (filed with the identity provider's token): covered by kernel tests::signup (another agency's coordinator, a site coordinator and a tutor get not found) and signin.rs",
        ),
        (
            "/v1/sign-in/invitations/{id}",
            "read signed out, with no token of anyone: covered by signin.rs the_page_of_a_link_shows_who_invites_and_nothing_of_a_dead_one (another tenant's invitation, unknown, used, expired, withdrawn, replaced)",
        ),
        (
            "/v1/sign-in/invitations/{id}/redeem",
            "signs in with the identity provider's token, not a dev token: covered by signin.rs (another tenant's invitation, reuse, expiry)",
        ),
        (
            "/v1/commands/engagements/{id}/pause_quiet",
            "no person runs it (`by: [flow]`), and planning records are not in this world: covered by pair_quiet.rs",
        ),
        (
            "/v1/commands/engagements/{id}/resume_quiet",
            "no person runs it (`by: [flow]`), and planning records are not in this world: covered by pair_quiet.rs",
        ),
        (
            "/v1/commands/engagements/{id}/change_referent",
            "planning records are not in this world: covered by planning.rs planning_records_follow_the_role_families",
        ),
        (
            "/v1/commands/availabilities/{id}/archive",
            "planning records are not in this world: covered by planning.rs planning_records_follow_the_role_families",
        ),
        (
            "/v1/commands/classrooms/{id}/archive",
            "planning records are not in this world: covered by planning.rs planning_records_follow_the_role_families",
        ),
        (
            "/v1/commands/classrooms/{id}/reactivate",
            "planning records are not in this world: covered by planning.rs planning_records_follow_the_role_families",
        ),
        (
            "/v1/commands/engagements/{id}/end_pair",
            "planning records are not in this world: covered by planning.rs planning_records_follow_the_role_families",
        ),
        (
            "/v1/commands/engagements/{id}/pause",
            "planning records are not in this world: covered by planning.rs planning_records_follow_the_role_families",
        ),
        (
            "/v1/commands/engagements/{id}/resume",
            "planning records are not in this world: covered by planning.rs planning_records_follow_the_role_families",
        ),
        (
            "/v1/commands/service_types/{id}/archive",
            "planning records are not in this world: covered by planning.rs planning_records_follow_the_role_families",
        ),
        (
            "/v1/commands/service_types/{id}/reactivate",
            "planning records are not in this world: covered by planning.rs planning_records_follow_the_role_families",
        ),
        (
            "/v1/commands/ref_items/{id}/archive",
            "reference data is not in this world: covered by reference_data.rs non_managers_cannot_run_the_reference_commands (403 for coordinator, tutor, parent and pupil on this route)",
        ),
        (
            "/v1/commands/ref_items/{id}/reactivate",
            "reference data is not in this world: covered by reference_data.rs non_managers_cannot_run_the_reference_commands (403 for coordinator, tutor, parent and pupil on this route)",
        ),
        (
            "/v1/commands/option_lists/{id}/archive",
            "option lists are not in this world: covered by option_lists.rs a_tenant_owns_its_lists (403 for every reader, 404 for another agency)",
        ),
        (
            "/v1/commands/option_lists/{id}/reactivate",
            "option lists are not in this world: covered by option_lists.rs a_tenant_owns_its_lists (403 for every reader)",
        ),
        (
            "/v1/commands/option_values/{id}/archive",
            "option lists are not in this world: covered by option_lists.rs a_tenant_owns_its_lists (403 for every reader, 404 for another agency)",
        ),
        (
            "/v1/commands/option_values/{id}/reactivate",
            "option lists are not in this world: covered by option_lists.rs a_tenant_owns_its_lists (403 for every reader)",
        ),
        (
            "/v1/commands/tenant_fields/{id}/archive",
            "added fields are not in this world: covered by tenant_fields.rs managers_alone_define_fields (404 for every other member and another agency)",
        ),
        (
            "/v1/commands/tenant_fields/{id}/reactivate",
            "added fields are not in this world: covered by tenant_fields.rs managers_alone_define_fields (404 for every other member and another agency)",
        ),
        (
            "/v1/commands/programmes/{id}/activate",
            "reference data is not in this world: covered by reference_data.rs non_managers_cannot_run_the_reference_commands (403 for coordinator, tutor, parent and pupil on this route)",
        ),
        (
            "/v1/commands/programmes/{id}/suspend",
            "reference data is not in this world: covered by reference_data.rs non_managers_cannot_run_the_reference_commands (403 for coordinator, tutor, parent and pupil on this route)",
        ),
        (
            "/v1/commands/programmes/{id}/resume",
            "reference data is not in this world: covered by reference_data.rs non_managers_cannot_run_the_reference_commands (403 for coordinator, tutor, parent and pupil on this route)",
        ),
        (
            "/v1/commands/programmes/{id}/close",
            "reference data is not in this world: covered by reference_data.rs non_managers_cannot_run_the_reference_commands (403 for coordinator, tutor, parent and pupil on this route)",
        ),
        (
            "/v1/commands/background_checks/{id}/resubmit",
            "background checks are not in this world: covered by background_check.rs only_the_tutor_writes_the_entry (staff, another tutor, a guardian and another agency cannot)",
        ),
        (
            "/v1/commands/background_checks/{id}/change_site",
            "background checks are not in this world: covered by background_check.rs a_tutor_who_moved_sends_the_check_to_their_new_site (staff, another tutor and a guardian cannot)",
        ),
        (
            "/v1/commands/background_checks/{id}/approve",
            "background checks are not in this world: covered by background_check.rs staff_in_scope_decide_and_nobody_their_own (404 outside scope, 409 own_check)",
        ),
        (
            "/v1/commands/background_checks/{id}/turn_down",
            "background checks are not in this world: covered by background_check.rs staff_in_scope_decide_and_nobody_their_own (404 outside scope, 409 own_check)",
        ),
        (
            "/v1/commands/background_checks/{id}/reopen",
            "background checks are not in this world: covered by background_check.rs staff_in_scope_decide_and_nobody_their_own (404 outside scope, 409 own_check)",
        ),
        (
            "/v1/commands/background_checks/{id}/drop_document_file",
            "background checks are not in this world: covered by background_check.rs a_document_nobody_decided_on_goes_after_a_week (the tutor and staff cannot run it)",
        ),
        (
            "/v1/commands/background_checks/{id}/send_next",
            "background checks are not in this world: covered by background_check.rs a_validation_holds_for_a_year_and_is_renewed (staff, another tutor and a guardian cannot)",
        ),
        (
            "/v1/commands/background_checks/{id}/lapse",
            "background checks are not in this world: covered by background_check.rs a_validation_holds_for_a_year_and_is_renewed (staff cannot run it)",
        ),
        (
            "/v1/commands/background_checks/{id}/lapse_waiting",
            "background checks are not in this world: covered by background_check.rs a_validation_holds_for_a_year_and_is_renewed (staff cannot run it)",
        ),
        (
            "/v1/commands/volunteer_assessments/{id}/fill_in",
            "assessments of volunteers are not in this world: covered by volunteer_assessments.rs the_person_fills_it_in_and_a_coordinator_where_allowed (404 for everyone else)",
        ),
        (
            "/v1/commands/volunteer_assessments/{id}/hand_in",
            "assessments of volunteers are not in this world: covered by volunteer_assessments.rs the_person_fills_it_in_and_a_coordinator_where_allowed (404 for everyone else)",
        ),
        (
            "/v1/commands/volunteer_assessments/{id}/write_up",
            "assessments of volunteers are not in this world: covered by volunteer_assessments.rs only_its_writer_writes_one (404 for everyone else, 409 not_writer)",
        ),
        (
            "/v1/commands/volunteer_assessments/{id}/hand_over",
            "assessments of volunteers are not in this world: covered by volunteer_assessments.rs a_manager_hands_an_unfinished_text_over (404 or 403 for everyone else)",
        ),
        (
            "/v1/commands/volunteer_assessments/{id}/turn_in",
            "assessments of volunteers are not in this world: covered by volunteer_assessments.rs only_its_writer_writes_one (404 for everyone else, 409 not_writer)",
        ),
        (
            "/v1/commands/daily_reports/{id}/complete",
            "daily reports are not in this world: covered by daily_reports.rs staff_of_the_school_complete_it (404 for everyone else)",
        ),
        (
            "/v1/commands/daily_reports/{id}/correct",
            "daily reports are not in this world: covered by daily_reports.rs staff_of_the_school_complete_it (409 before it is completed)",
        ),
        (
            "/v1/commands/volunteer_assessments/{id}/approve",
            "assessments of volunteers are not in this world: covered by volunteer_assessments.rs staff_decide_and_nobody_their_own (404 outside scope, 409 own)",
        ),
        (
            "/v1/commands/volunteer_assessments/{id}/send_back",
            "assessments of volunteers are not in this world: covered by volunteer_assessments.rs staff_decide_and_nobody_their_own (404 outside scope, 409 own)",
        ),
        (
            "/v1/commands/volunteer_assessments/{id}/discard",
            "assessments of volunteers are not in this world: covered by volunteer_assessments.rs staff_decide_and_nobody_their_own (404 outside scope, 409 own)",
        ),
        (
            "/v1/commands/volunteer_assessments/{id}/reinstate",
            "assessments of volunteers are not in this world: covered by volunteer_assessments.rs staff_decide_and_nobody_their_own (404 outside scope, 409 own)",
        ),
        (
            "/v1/commands/vsc_reports/{id}/hand_in",
            "service-commitment reports are not in this world: covered by vsc_reports.rs only_the_person_submits_their_own (another tutor, a guardian, a coordinator and the manager cannot)",
        ),
        (
            "/v1/commands/vsc_reports/{id}/approve",
            "service-commitment reports are not in this world: covered by vsc_reports.rs staff_validate_and_nobody_their_own (404 outside scope, 409 own_report for the person)",
        ),
        (
            "/v1/commands/vsc_reports/{id}/send_back",
            "service-commitment reports are not in this world: covered by vsc_reports.rs staff_validate_and_nobody_their_own (404 outside scope, 409 own_report for the person)",
        ),
        (
            "/v1/commands/vsc_reports/{id}/discard",
            "service-commitment reports are not in this world: covered by vsc_reports.rs delete_hides_the_report_and_bulk_runs_the_same_checks (404 outside scope, 409 own_report for the person)",
        ),
        (
            "/v1/commands/assessments/{id}/end_moment",
            "assessments are not in this world: covered by assessments.rs only_staff_in_scope_write (the pupil, a guardian, a tutor, another site and another agency cannot end a moment)",
        ),
        (
            "/v1/commands/periods/{id}/close",
            "periods carry no party attribute (every member reads them), so no period is foreign to a probe: covered by crates/server/tests/periods.rs a_period_moves_from_planned_to_closed_by_its_commands (403 on this route family for a tutor and coord_b outside the unit; coord_a and the manager move the year)",
        ),
        (
            "/v1/commands/periods/{id}/conclude",
            "periods carry no party attribute (every member reads them), so no period is foreign to a probe: covered by crates/server/tests/periods.rs a_period_moves_from_planned_to_closed_by_its_commands (403 on this route family for a tutor and coord_b outside the unit; coord_a and the manager move the year)",
        ),
        (
            "/v1/commands/periods/{id}/open",
            "periods carry no party attribute (every member reads them), so no period is foreign to a probe: covered by crates/server/tests/periods.rs a_period_moves_from_planned_to_closed_by_its_commands (403 on this route family for a tutor and coord_b outside the unit; coord_a and the manager move the year)",
        ),
        (
            "/v1/commands/periods/{id}/archive",
            "this world's school years carry its series and stay live: covered by crates/server/tests/periods.rs who_writes_periods_and_holidays (403 access.forbidden on this route for a tutor, a parent, a pupil and coord_b outside the unit; coord_a and the manager archive)",
        ),
        (
            "/v1/commands/partners/{id}/archive",
            "partners are not in this world: covered by partners.rs managers_keep_the_partners (403 for a coordinator and a remote coordinator on this route), partners_answer_non_staff_like_an_unknown_id (a tutor, a parent and a pupil get the unknown id's status and body on this route) and another_agency_never_reaches_our_partners (404 for another agency)",
        ),
        (
            "/v1/commands/partners/{id}/reactivate",
            "partners are not in this world: covered by partners.rs partners_answer_non_staff_like_an_unknown_id (a tutor, a parent and a pupil get the unknown id's status and body on this route); reactivate is the manager's only (managers_keep_the_partners, on the records route)",
        ),
        (
            "/v1/commands/site_profiles/{id}/prospection_step",
            "site profiles are not in this world: covered by sites.rs site_profiles_suspend_reactivate_and_close (403 for a coordinator and a remote coordinator; a manager outside the unit's scope, a tutor, a parent and another agency get the unknown id's status and body on this route)",
        ),
        (
            "/v1/commands/site_profiles/{id}/suspend",
            "site profiles are not in this world: covered by sites.rs site_profiles_suspend_reactivate_and_close (403 for a coordinator and a remote coordinator; a manager outside the unit's scope, a tutor, a parent and another agency get the unknown id's status and body on this route)",
        ),
        (
            "/v1/commands/site_profiles/{id}/reactivate",
            "site profiles are not in this world: covered by sites.rs site_profiles_suspend_reactivate_and_close (403 for a coordinator and a remote coordinator; a manager outside the unit's scope, a tutor, a parent and another agency get the unknown id's status and body on this route)",
        ),
        (
            "/v1/commands/site_profiles/{id}/close",
            "site profiles are not in this world: covered by sites.rs site_profiles_suspend_reactivate_and_close (403 for a coordinator and a remote coordinator; a manager outside the unit's scope, a tutor, a parent and another agency get the unknown id's status and body on this route)",
        ),
        (
            "/v1/commands/media_items/{id}/archive",
            "media items are not in this world: covered by media_items.rs who_keeps_media_items (403 for a coordinator, a tutor, a parent and a pupil)",
        ),
        (
            "/v1/commands/media_items/{id}/reactivate",
            "media items are not in this world: covered by media_items.rs who_keeps_media_items (403 for a coordinator, a tutor, a parent and a pupil)",
        ),
        (
            "/v1/matching/proposals/{id}/accept",
            "matching records are not in this world: covered by matching.rs agreeing_creates_the_pair_and_takes_one_place (another site's proposal is 404 for a coordinator, a tutor, a parent and another agency)",
        ),
        (
            "/v1/commands/capacities/{id}/archive",
            "matching records are not in this world: covered by matching.rs matching_records_follow_the_role_families",
        ),
        (
            "/v1/commands/capacities/{id}/reactivate",
            "matching records are not in this world: covered by matching.rs matching_records_follow_the_role_families",
        ),
        (
            "/v1/commands/capacities/{id}/set_places",
            "matching records are not in this world: covered by matching.rs matching_records_follow_the_role_families",
        ),
        (
            "/v1/commands/proposals/{id}/decline",
            "matching records are not in this world: covered by matching.rs matching_records_follow_the_role_families",
        ),
        (
            "/v1/pairs/{id}/sessions",
            "no pair in this world: covered by pair_sessions.rs a_pair_that_is_not_theirs_live_and_remote_is_refused (another tutor and another tenant get 404)",
        ),
        (
            "/v1/pairs/{id}/extend",
            "no pair in this world: covered by pair_extend.rs a_refused_extension_changes_nothing (another school's coordinator and another tutor get 404)",
        ),
        (
            "/v1/pairs/extend",
            "answers per pair, and no pair in this world: covered by pair_extend.rs a_refused_extension_changes_nothing",
        ),
        (
            "/v1/pairs/plan",
            "answers per pair, and no pair in this world: covered by pair_extend.rs a_run_is_held_to_the_callers_rights_and_the_agencys_size",
        ),
        (
            "/v1/occurrences/{id}/report",
            "no report in this world: report scope is covered by sign_report_is_subject_only",
        ),
        (
            "/v1/reports/{id}/sign",
            "no report in this world: covered by sign_report_is_subject_only",
        ),
        (
            "/v1/commands/reports/{id}/sign",
            "no report in this world: covered by sign_report_is_subject_only",
        ),
        (
            "/v1/commands/session_ratings/{id}/complete",
            "no rating row in this world: covered by reports.rs a_meeting_is_rated_by_the_participants_its_type_names",
        ),
        (
            "/v1/commands/session_ratings/{id}/take_off",
            "the roster's own act, no person's: covered by reports.rs a_meetings_rating_follows_its_session",
        ),
        (
            "/v1/commands/session_ratings/{id}/put_back",
            "the roster's own act, no person's: covered by reports.rs a_meetings_rating_follows_its_session",
        ),
        (
            "/v1/commands/report_sections/{id}/reopen",
            "no report section in this world: covered by reports.rs who_reads_and_corrects_sections",
        ),
        (
            "/v1/commands/report_sections/{id}/discard",
            "no report section in this world: covered by reports.rs staff_delete_a_report_before_it_is_validated",
        ),
        (
            "/v1/commands/report_sections/{id}/remind",
            "staff only: covered by reports.rs staff_remind_an_author_and_not_twice_in_a_row",
        ),
        (
            "/v1/commands/report_sections/{id}/send_back",
            "no report section in this world: covered by reports.rs who_reads_and_corrects_sections",
        ),
        (
            "/v1/commands/report_sections/{id}/hand_in_for",
            "no report section in this world: covered by reports.rs staff_the_agency_lists_hand_a_report_in_for_its_author",
        ),
        (
            "/v1/commands/report_sections/{id}/hand_in",
            "no report section in this world: covered by reports.rs who_reads_and_corrects_sections",
        ),
        (
            "/v1/commands/report_sections/{id}/observe",
            "no report section in this world: covered by reports.rs the_report_form_takes_ratings_and_activities_from_config",
        ),
        (
            "/v1/commands/report_sections/{id}/approve",
            "no report section in this world: covered by reports.rs who_reads_and_corrects_sections",
        ),
        (
            "/v1/commands/session_feedback/{id}/complete",
            "no session feedback in this world: covered by session_feedback.rs complete_feedback_is_frozen",
        ),
        (
            "/v1/commands/session_feedback/{id}/correct",
            "no session feedback in this world: covered by session_feedback.rs staff_correct_a_complete_feedback_and_nobody_else",
        ),
        (
            "/v1/reports/{id}/sections",
            "no report in this world: covered by reports.rs opening_sections_refusals and who_reads_and_corrects_sections",
        ),
        (
            "/v1/programmes/{id}/slot-popularity",
            "no programme in this world: covered by slot_popularity.rs rates_count_only_the_people_the_reader_sees (another site, a programme hidden from the reader, another agency)",
        ),
        (
            "/v1/report-digest",
            "counts per site, not an items list, and no report in this world: covered by reports.rs who_reads_and_corrects_sections",
        ),
        (
            "/v1/commands/school_classes/{id}/archive",
            "classes are not in this world: covered by sites.rs a_class_is_one_per_school_year_and_name (404 for everyone but the staff of the school)",
        ),
        (
            "/v1/commands/school_classes/{id}/reactivate",
            "classes are not in this world: covered by sites.rs a_class_is_one_per_school_year_and_name (404 for everyone but the staff of the school)",
        ),
        (
            "/v1/commands/learners/{id}/archive",
            "no learner in this world: covered by records.rs learner_back_office_contract (other site ⇒ 404)",
        ),
        (
            "/v1/commands/learners/{id}/assign_group",
            "no learner in this world: covered by records.rs references_and_update_allow_list",
        ),
        (
            "/v1/commands/learners/{id}/reactivate",
            "no learner in this world: covered by records.rs learner_back_office_contract (other site ⇒ 404)",
        ),
    ];
    let m = manifest::tutoring();
    let reg: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(include_str!("../routes.yaml")).unwrap();
    // The generic command route runs any declared command: probe it once per command, on that blueprint's table.
    let mut routes: Vec<serde_yaml_ng::Value> = vec![];
    for r in reg["routes"].as_sequence().unwrap() {
        match r["probe_bodies"].as_mapping() {
            Some(bodies) => {
                for (k, body) in bodies {
                    let (entity, command) = k.as_str().unwrap().split_once('.').unwrap();
                    let table = &m.blueprint(entity).unwrap().table;
                    let mut c = r.clone();
                    let path = r["path"]
                        .as_str()
                        .unwrap()
                        .replace("{entity}", table)
                        .replace("{command}", command);
                    c["path"] = path.into();
                    c["entity"] = entity.into();
                    c["command"] = command.into();
                    c["probe_body"] = body.clone();
                    routes.push(c);
                }
            }
            None => routes.push(r.clone()),
        }
    }
    let routes = &routes;
    let field = |r: &serde_yaml_ng::Value, k: &str| r[k].as_str().unwrap_or("").to_string();
    let party_fields = |entity: &str| -> Vec<String> {
        m.blueprint(entity)
            .and_then(|b| b.access.as_ref())
            .map(|a| {
                a.attrs
                    .values()
                    .filter(|a| a.ref_type.as_deref() == Some("User"))
                    .map(|a| a.field.clone())
                    .collect()
            })
            .unwrap_or_default()
    };
    let mine = |rec: &J, fields: &[String], ids: &[Uuid]| {
        fields.iter().any(|f| {
            rec[f.as_str()]
                .as_str()
                .is_some_and(|v| ids.iter().any(|i| i.to_string() == v))
        })
    };
    // Every record of each entity, as the coordinator sees it (from the entity's list route).
    let mut all: std::collections::BTreeMap<String, Vec<J>> = Default::default();
    let (mut list_probes, mut id_probes) = (0, 0);
    let mut foreign: Vec<(String, String, String, Option<J>, String)> = vec![];
    let mut probed: BTreeSet<String> = BTreeSet::new();
    for r in routes.iter().filter(|r| field(r, "kind") == "list") {
        let (entity, path) = (field(r, "entity"), field(r, "path"));
        if UNPROBED.iter().any(|(p, _)| *p == path) {
            continue;
        }
        let list = format!("{path}?limit=200");
        let rows = w.ok("GET", &list, &w.admin.clone(), None).await["items"]
            .as_array()
            .unwrap()
            .clone();
        all.insert(entity.clone(), rows);
        let fields = party_fields(&entity);
        if fields.is_empty() {
            // No party attribute: every member sees these by policy (e.g. periods); nothing to scope.
            probed.insert(path);
            continue;
        }
        for (i, pair) in pairs.iter().enumerate() {
            for (_, tok, ids) in [&pair.0, &pair.1] {
                let seen = w.ok("GET", &list, tok, None).await["items"]
                    .as_array()
                    .unwrap()
                    .clone();
                assert!(!seen.is_empty(), "{entity}: probe {i} sees its own records");
                for rec in &seen {
                    assert!(
                        mine(rec, &fields, ids),
                        "GET {list}: probe {i} sees a record that is not theirs: {rec}"
                    );
                }
                list_probes += 1;
            }
        }
        probed.insert(path);
    }
    for r in routes.iter().filter(|r| field(r, "path").contains("{id}")) {
        let (method, path) = (field(r, "method"), field(r, "path"));
        let of = Some(field(r, "id_of"))
            .filter(|s| !s.is_empty())
            .unwrap_or(field(r, "entity"));
        if UNPROBED.iter().any(|(p, _)| *p == path) {
            continue;
        }
        let records = all
            .get(&of)
            .unwrap_or_else(|| panic!("{path}: no list route for {of}"));
        assert!(
            !records.is_empty(),
            "{path}: no {of} records to probe; list it in UNPROBED with a reason"
        );
        let fields = party_fields(&of);
        let body: Option<J> = r
            .get("probe_body")
            .map(|b| serde_json::to_value(b).unwrap());
        for (i, pair) in pairs.iter().enumerate() {
            for (_, tok, ids) in [&pair.0, &pair.1] {
                for rec in records.iter().filter(|rec| !mine(rec, &fields, ids)) {
                    let id = rec["id"].as_str().unwrap();
                    let url = path.replace("{id}", id);
                    let what = format!("{method} {url}: probe {i} reaches a foreign {of}");
                    foreign.push((method.clone(), url, tok.clone(), body.clone(), what));
                }
            }
        }
        probed.insert(path);
    }
    // Every probe expects 404 and changes nothing, so their order does not matter: they run `PROBES_AT_ONCE` at a
    // time. One after the other, the 536 of 1 Jan took 32 s of this test's 39 locally, and the test ran into the
    // merge-run shard limit twice (runs 53097471729, 53120595834). `id_probes` counts the answers, not the requests.
    const PROBES_AT_ONCE: usize = 4;
    let mut running = tokio::task::JoinSet::new();
    let mut foreign = foreign.into_iter();
    // How many probes were in flight at once, at most: the check that they still overlap.
    let (now, peak) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    loop {
        while running.len() < PROBES_AT_ONCE {
            let Some((method, url, tok, body, what)) = foreign.next() else {
                break;
            };
            let (s, now, peak) = (w.s.clone(), now.clone(), peak.clone());
            running.spawn(async move {
                peak.fetch_max(now.fetch_add(1, SeqCst) + 1, SeqCst);
                let (st, j) = send(s, &method, &url, Some(&tok), None, body).await;
                now.fetch_sub(1, SeqCst);
                (st, j, what)
            });
        }
        let Some(done) = running.join_next().await else {
            break;
        };
        let (st, j, what) = done.expect("a probe task panicked");
        assert_eq!(st, StatusCode::NOT_FOUND, "{what}: {j}");
        id_probes += 1;
    }
    assert!(
        peak.load(SeqCst) > 1,
        "THE ID PROBES RAN ONE AT A TIME AGAIN: {} in flight at most",
        peak.load(SeqCst)
    );
    for r in routes {
        let (kind, path) = (field(r, "kind"), field(r, "path"));
        if kind != "create" && !UNPROBED.iter().any(|(p, _)| *p == path) {
            assert!(
                probed.contains(&path),
                "{path}: a registry route the scope probes do not cover"
            );
        }
    }
    assert!(list_probes >= 8, "too few list probes: {list_probes}");
    assert!(
        id_probes >= 28,
        "too few foreign records probed by id: {id_probes}"
    );
    w.done().await;
}

/// `sign` is a `subject_only` command: only the author signs, never someone acting for them. Parents see the
/// report once signed. The trail records actor, subject, cause and the state change.
#[tokio::test]
async fn sign_report_is_subject_only() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-12-01T08:00:00Z")).await;
    let period = w.school_year(&[]).await;
    let (tutor, tutor_tok) = w.tutor().await;
    let (_, other_tok) = w.tutor().await;
    let (_, child, parent_tok) = w.family().await;
    let s = at("2026-12-07T16:00:00Z");
    let (_, j) = w
        .series(
            tutor,
            child,
            period,
            "2026-12-07T16:00:00Z",
            "FREQ=WEEKLY;COUNT=1",
        )
        .await;
    let occ = uuid(&j["occurrences"][0]["id"]);
    w.clock(s + TimeDelta::minutes(1)).await;
    w.joined(occ, tutor, s + TimeDelta::minutes(1)).await;
    w.joined(occ, child, s + TimeDelta::minutes(1)).await;
    // A series occurrence is an in-person tutorial (the default mode): settled after the 15-minute overrun grace.
    w.clock(s + TimeDelta::minutes(76)).await;
    w.run_timers().await;
    let o = w
        .ok(
            "GET",
            &format!("/v1/occurrences/{occ}"),
            &w.admin.clone(),
            None,
        )
        .await;
    assert_eq!(o["status"], "done");
    let r = w
        .ok(
            "GET",
            &format!("/v1/occurrences/{occ}/report"),
            &tutor_tok,
            None,
        )
        .await;
    assert_eq!(r["status"], "draft");
    let rid = r["id"].as_str().unwrap().to_string();
    let path = format!("/v1/occurrences/{occ}/report");
    assert_eq!(
        w.call("GET", &path, Some(&parent_tok), None, None).await.0,
        StatusCode::NOT_FOUND,
        "draft hidden from parents"
    );

    let sign = format!("/v1/reports/{rid}/sign");
    // Without a delegation the coordinator may not act for the tutor at all.
    let (st, j) = w
        .call("POST", &sign, Some(&w.admin.clone()), Some(tutor), None)
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("auth.acting_for_not_allowed")),
        "{j}"
    );
    // With one, they may act for the tutor, but never perform the tutor's own signature.
    w.delegate(w.admin_id, tutor, None).await;
    let (st, j) = w
        .call("POST", &sign, Some(&w.admin.clone()), Some(tutor), None)
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{j}");
    assert_eq!(j["code"], "command.subject_only");
    // The author (the command's subject) is fixed at create, even for the author.
    let tutor_ctx = RequestCtx::user(w.tenant, ActorId(tutor));
    let rewrite =
        w.s.kernel
            .update(
                &tutor_ctx,
                "reports",
                RecordId(uuid(&J::String(rid.clone()))),
                Record::from([("author_id".to_string(), Value::Uuid(w.admin_id))]),
            )
            .await;
    assert!(
        matches!(&rewrite, Err(PortError::Invalid(r)) if r.code == "field.immutable"),
        "{rewrite:?}"
    );
    assert_eq!(
        w.call("POST", &sign, Some(&other_tok), None, None).await.0,
        StatusCode::NOT_FOUND
    );
    // Row flags agree with the write path (B38): the author acting as themself may sign their own draft; the
    // coordinator acting for them may not (a subject-only flag used to read false for everyone).
    let rid_ = RecordId(uuid(&J::String(rid.clone())));
    let row = w.s.kernel.get(&tutor_ctx, "reports", rid_).await.unwrap();
    let can =
        w.s.kernel
            .record_permits(&tutor_ctx, "reports", &row)
            .await
            .unwrap();
    assert_eq!(can.get("sign"), Some(&true), "{can:?}");
    let acting = RequestCtx {
        subject: ActorId(tutor),
        ..RequestCtx::user(w.tenant, ActorId(w.admin_id))
    };
    let can =
        w.s.kernel
            .record_permits(&acting, "reports", &row)
            .await
            .unwrap();
    assert_eq!(can.get("sign"), Some(&false), "{can:?}");
    let signed = w.ok("POST", &sign, &tutor_tok, None).await;
    assert_eq!(signed["status"], "signed");
    assert!(signed["signed_at"].is_string());
    // A signed report is visible but its state forbids signing again: 409 with the blueprint's reason.
    let (st, again) = w.call("POST", &sign, Some(&tutor_tok), None, None).await;
    assert_eq!(
        (st, again["code"].as_str()),
        (StatusCode::CONFLICT, Some("report.already_signed")),
        "{again}"
    );
    assert_eq!(
        w.ok("GET", &path, &parent_tok, None).await["status"],
        "signed"
    );

    let last =
        w.db.trail(w.tenant, uuid(&J::String(rid)))
            .await
            .pop()
            .unwrap();
    assert_eq!(last.0, "sign");
    assert_eq!((last.1, last.2), (tutor, tutor));
    assert_eq!(last.3, "user");
    assert_eq!(
        (last.4.as_deref(), last.5.as_deref()),
        (Some("draft"), Some("signed"))
    );
    w.done().await;
}

/// Dev JWT auth, the tenant from the token, the test API refused for production tenants, the reason registry at
/// the edge, and undeclared config keys refused at run time.
#[tokio::test]
async fn auth_tenant_and_reason_codes() {
    let Some(w) = world().await else { return };
    let (st, j) = w.call("GET", "/v1/occurrences", None, None, None).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("auth.missing_token"))
    );
    let (st, j) = w
        .call("GET", "/v1/occurrences", Some("not-a-jwt"), None, None)
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("auth.invalid_token"))
    );
    let forged = DevAuth::generate()
        .issue(w.tenant, ActorId(Uuid::new_v4()), 60)
        .unwrap();
    assert_eq!(
        w.call("GET", "/v1/occurrences", Some(&forged), None, None)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );

    // Another tenant (production): its token never reaches this tenant's rows, and it has no test API.
    let prod = TenantId(Uuid::new_v4());
    w.db.add_tenant(prod, false).await;
    let stranger = w.s.auth.issue(prod, ActorId(Uuid::new_v4()), 60).unwrap();
    let (st, j) = w
        .call(
            "POST",
            "/test/clock",
            Some(&stranger),
            None,
            Some(json!({ "advance_seconds": 1 })),
        )
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("test_api.production_tenant"))
    );

    // Create and read through the API.
    w.clock(at("2026-10-01T08:00:00Z")).await;
    let (tutor, tutor_tok) = w.tutor().await;
    let (_, child, parent_tok) = w.family().await;
    let (_, _, other_parent) = w.family().await;
    let (st, o) = w
        .call(
            "POST",
            "/v1/occurrences",
            Some(&w.admin.clone()),
            None,
            Some(json!({
                "site_id": w.site, "provider_id": tutor, "beneficiary_id": child, "title": "Physics",
                "starts_at": "2026-10-05T15:00:00Z", "ends_at": "2026-10-05T16:00:00Z",
            })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{o}");
    let path = format!("/v1/occurrences/{}", o["id"].as_str().unwrap());
    for tok in [&tutor_tok, &parent_tok] {
        assert_eq!(w.ok("GET", &path, tok, None).await["title"], "Physics");
    }
    assert_eq!(
        w.call("GET", &path, Some(&other_parent), None, None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        w.call("GET", &path, Some(&stranger), None, None).await.0,
        StatusCode::FORBIDDEN
    );
    let (st, j) = w
        .call(
            "POST",
            "/v1/occurrences",
            Some(&w.admin.clone()),
            None,
            Some(json!({
                "site_id": w.site, "provider_id": tutor, "beneficiary_id": child, "title": "x",
                "starts_at": "2026-10-05T15:00:00Z", "ends_at": "2026-10-05T14:00:00Z",
            })),
        )
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("occurrence.ends_before_start")
        )
    );

    // Config: declared keys resolve platform -> pack -> tenant; undeclared keys are refused.
    let admin_ctx = RequestCtx::user(w.tenant, ActorId(Uuid::new_v4()));
    assert!(matches!(
        w.s.kernel.setting(&admin_ctx, ConfigKey("series.max_occurrencez")).await,
        Err(PortError::Invalid(r)) if r.code == "config.undeclared_key"
    ));
    w.done().await;
}

/// The overlay order platform -> pack -> tenant, through the kernel's Settings port, with admin-only writes.
#[tokio::test]
async fn config_overlay_resolution() {
    let Some(w) = world().await else { return };
    let k = w.s.kernel.clone();
    // Pack overlay beats the platform default (registry 200, tutoring pack 120).
    let coord = {
        let j = w
            .scenario("provider_ready", json!({ "site": w.site }))
            .await;
        RequestCtx::user(w.tenant, ActorId(uuid(&j["tutor"])))
    };
    assert_eq!(
        k.setting(&coord, ConfigKey("series.max_occurrences"))
            .await
            .unwrap(),
        json!(120)
    );
    assert_eq!(
        k.setting(&coord, ConfigKey("tenant.time_zone"))
            .await
            .unwrap(),
        json!("UTC")
    );
    // A tutor is not an admin.
    assert!(
        k.set_tenant_setting(&coord, "tenant.time_zone", json!("Europe/Paris"))
            .await
            .is_err()
    );
    // The bootstrap coordinator is (admin.roles = [coordinator]).
    let boss =
        w.s.auth
            .verify_dev(Some(&format!("Bearer {}", w.admin)), None)
            .unwrap();
    k.set_tenant_setting(&boss, "tenant.time_zone", json!("Europe/Paris"))
        .await
        .unwrap();
    assert_eq!(
        k.setting(&coord, ConfigKey("tenant.time_zone"))
            .await
            .unwrap(),
        json!("Europe/Paris")
    );
    // Keys a tenant may not set (who is an admin) and badly typed values are refused.
    let e = k
        .set_tenant_setting(&boss, "admin.roles", json!(["tutor"]))
        .await;
    assert!(
        matches!(&e, Err(PortError::Refused(r)) if r.code == "config.scope_not_allowed"),
        "{e:?}"
    );
    let e = k
        .set_tenant_setting(&boss, "tenant.time_zone", json!(5))
        .await;
    assert!(
        matches!(&e, Err(PortError::Invalid(r)) if r.code == "config.bad_value"),
        "{e:?}"
    );
    w.done().await;
}

/// Review finding C1: "this and following" and "all" carry cancelled and moved occurrences to the new rule's key,
/// so they are neither revived nor duplicated. Fails without the fix: the edit used to skip them, leaving them
/// under the old key, and regeneration added a fresh planned occurrence on the same day.
#[tokio::test]
async fn series_edits_keep_cancelled_and_moved_occurrences() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-10-01T08:00:00Z")).await;
    let period = w.school_year(&[]).await;
    let (tutor, _) = w.tutor().await;
    let (_, child, _) = w.family().await;
    let (st, j) = w
        .series(
            tutor,
            child,
            period,
            "2026-11-02T16:00:00Z",
            "FREQ=WEEKLY;COUNT=6",
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let occ = w.occurrences(&w.admin.clone()).await;
    let id = |i: usize| occ[i]["id"].as_str().unwrap().to_string();
    let admin = w.admin.clone();
    // Cancel the 4th, move the 5th ("this") to 15:00.
    let (st, j) = w
        .edit(
            &admin,
            &id(3),
            json!({ "scope": "this", "cancel": { "reason": "provider_unavailable" } }),
        )
        .await;
    assert!(st.is_success(), "{j}");
    let (st, j) = w
        .edit(
            &admin,
            &id(4),
            json!({ "scope": "this", "local_time": "15:00:00" }),
        )
        .await;
    assert!(st.is_success(), "{j}");

    // "This and following" from the 3rd, to 18:00.
    let (st, j) = w
        .edit(
            &admin,
            &id(2),
            json!({ "scope": "following", "local_time": "18:00:00" }),
        )
        .await;
    assert!(st.is_success(), "{j}");
    let expect = |t: &str| {
        vec![
            ("2026-11-02T17:00".to_string(), "planned".to_string()),
            ("2026-11-09T17:00".into(), "planned".into()),
            (format!("2026-11-16T{t}"), "planned".into()),
            ("2026-11-23T17:00".into(), "cancelled".into()),
            ("2026-11-30T15:00".into(), "planned".into()),
            (format!("2026-12-07T{t}"), "planned".into()),
        ]
    };
    assert_eq!(
        w.shape().await,
        expect("18:00"),
        "same count, the 4th still cancelled, the 5th still moved"
    );

    // "All" from the new part, to 19:00: the same holds for the whole (new) series.
    let (st, j) = w
        .edit(
            &admin,
            &id(5),
            json!({ "scope": "all", "local_time": "19:00:00" }),
        )
        .await;
    assert!(st.is_success(), "{j}");
    // The first two are another series (the part before the split): "all" of the new part leaves them.
    assert_eq!(w.shape().await, expect("19:00"));

    // "All" on the part before the split moves its two occurrences and adds nothing, even though 08:00 on the
    // split day is before the split instant.
    let (st, j) = w
        .edit(
            &admin,
            &id(0),
            json!({ "scope": "all", "local_time": "08:00:00" }),
        )
        .await;
    assert!(st.is_success(), "{j}");
    let shape = w.shape().await;
    assert_eq!(shape.len(), 6, "{shape:?}");
    assert_eq!(shape[0].0, "2026-11-02T08:00");
    assert_eq!(shape[3].1, "cancelled");
    w.done().await;
}

/// Review finding C2 (access): a tutor may edit occurrences but not the series. An "all" edit is refused before
/// anything changes. Fails without the fix: the occurrences were moved first, then the series update failed.
#[tokio::test]
async fn series_edit_without_series_right_changes_nothing() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-10-01T08:00:00Z")).await;
    let period = w.school_year(&[]).await;
    let (tutor, tutor_tok) = w.tutor().await;
    let (_, child, _) = w.family().await;
    w.series(
        tutor,
        child,
        period,
        "2026-11-02T16:00:00Z",
        "FREQ=WEEKLY;COUNT=4",
    )
    .await;
    let before = w.shape().await;
    let first = w.occurrences(&tutor_tok).await[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    for scope in ["all", "following"] {
        let (st, j) = w
            .edit(
                &tutor_tok,
                &first,
                json!({ "scope": scope, "local_time": "18:00:00" }),
            )
            .await;
        assert_eq!(st, StatusCode::FORBIDDEN, "{scope}: {j}");
        assert_eq!(w.shape().await, before, "{scope}: nothing changed");
    }
    assert_eq!(w.db.count(w.tenant, "series").await, 1, "no half split");
    w.done().await;
}

/// Review finding C2 (computation): a new local time that does not exist on one of the days (spring forward) is
/// refused before the first write. Fails without the fix: the series was split and two occurrences moved first.
#[tokio::test]
async fn series_edit_into_a_dst_gap_changes_nothing() {
    let Some(w) = world().await else { return };
    w.clock(at("2027-03-01T08:00:00Z")).await;
    let period = w.school_year(&[]).await;
    let (tutor, _) = w.tutor().await;
    let (_, child, _) = w.family().await;
    // Sundays 01:30 Paris from 14 March 2027; 02:30 does not exist on 28 March (clocks go 02:00 -> 03:00).
    let (st, j) = w
        .series(
            tutor,
            child,
            period,
            "2027-03-14T00:30:00Z",
            "FREQ=WEEKLY;COUNT=4",
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let before = w.shape().await;
    assert_eq!(before.len(), 4);
    let first = w.occurrences(&w.admin.clone()).await[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (st, j) = w
        .edit(
            &w.admin.clone(),
            &first,
            json!({ "scope": "following", "local_time": "02:30:00" }),
        )
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("series.start_nonexistent")
        ),
        "{j}"
    );
    assert_eq!(w.shape().await, before, "nothing moved");
    assert_eq!(w.db.count(w.tenant, "series").await, 1, "no half split");
    w.done().await;
}

/// Review finding S11: acting for someone needs a relationship (guardian) or a live delegation record.
/// Fails without the fix: the header was taken as is.
#[tokio::test]
async fn acting_for_needs_a_relationship_or_delegation() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-10-01T08:00:00Z")).await;
    let (tutor, tutor_tok) = w.tutor().await;
    let (other, _) = w.tutor().await;
    let (_, child, parent_tok) = w.family().await;
    let list = "/v1/occurrences";
    let refused = |r: (StatusCode, J)| {
        assert_eq!(
            (r.0, r.1["code"].as_str()),
            (StatusCode::FORBIDDEN, Some("auth.acting_for_not_allowed")),
            "{}",
            r.1
        );
    };
    // An unrelated user.
    refused(
        w.call("GET", list, Some(&tutor_tok), Some(other), None)
            .await,
    );
    // A guardian acts for their child.
    let (st, j) = w
        .call("GET", list, Some(&parent_tok), Some(child), None)
        .await;
    assert!(st.is_success(), "{j}");
    // A delegation that has ended no longer counts; a live one does.
    w.delegate(tutor, other, Some(at("2026-09-30T00:00:00Z")))
        .await;
    refused(
        w.call("GET", list, Some(&tutor_tok), Some(other), None)
            .await,
    );
    w.delegate(tutor, other, Some(at("2026-10-31T00:00:00Z")))
        .await;
    let (st, j) = w
        .call("GET", list, Some(&tutor_tok), Some(other), None)
        .await;
    assert!(st.is_success(), "{j}");
    w.done().await;
}

/// Review finding S21: the test API mints tokens only for test administrators, and reads the tenant's
/// environment fresh. Fails without the fix: any member could mint a token for anyone, and a tenant switched to
/// production kept its test API until the placement cache expired.
#[tokio::test]
async fn test_api_tokens_need_a_test_admin_on_a_live_test_tenant() {
    let Some(w) = world().await else { return };
    let (_, tutor_tok) = w.tutor().await;
    let body = json!({ "actor": w.admin_id });
    let (st, j) = w
        .call(
            "POST",
            "/test/tokens",
            Some(&tutor_tok),
            None,
            Some(body.clone()),
        )
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("test_api.not_test_admin")),
        "{j}"
    );
    let (st, j) = w
        .call(
            "POST",
            "/test/scenarios/provider_ready",
            Some(&tutor_tok),
            None,
            Some(json!({ "site": w.site })),
        )
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{j}");
    w.ok("POST", "/test/tokens", &w.admin.clone(), Some(body.clone()))
        .await;
    // Switched to production: refused at once, not after the cache TTL.
    w.db.set_test(w.tenant, false).await;
    let (st, j) = w
        .call(
            "POST",
            "/test/tokens",
            Some(&w.admin.clone()),
            None,
            Some(body),
        )
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("test_api.production_tenant")),
        "{j}"
    );
    w.done().await;
}

/// Planning T5a (command inputs and guards, step 3a): cancel needs a reason from the declared list and a detail
/// for "other"; `?dry_run=true` answers like the real command and writes nothing; a session whose end has passed
/// (the end-of-session timer has not run yet) cannot be cancelled; a second cancel is a 409.
#[tokio::test]
async fn t5a_cancel_with_declared_inputs_guard_and_dry_run() {
    let Some(w) = world().await else {
        return;
    };
    let (tutor, _) = w.tutor().await;
    let (_, child, _) = w.family().await;
    w.clock(at("2026-12-01T10:00:00Z")).await;
    let admin = w.admin.clone();
    let create = |start: &str, end: &str| {
        json!({ "site_id": w.site, "provider_id": tutor, "beneficiary_id": child, "title": "Maths",
                "starts_at": start, "ends_at": end })
    };
    let o = w
        .ok(
            "POST",
            "/v1/occurrences",
            &admin,
            Some(create("2026-12-08T16:00:00Z", "2026-12-08T17:00:00Z")),
        )
        .await;
    let id = uuid(&o["id"]);
    let cancel = |q: &str| format!("/v1/commands/occurrences/{id}/cancel{q}");
    let status = || async {
        w.ok("GET", &format!("/v1/occurrences/{id}"), &admin, None)
            .await["status"]
            .clone()
    };
    for (body, st, code, input) in [
        (
            json!({ "inputs": {} }),
            422,
            "command.input_required",
            Some("reason"),
        ),
        (
            json!({ "inputs": { "reason": "other" } }),
            422,
            "command.input_required",
            Some("detail"),
        ),
        (
            json!({ "inputs": { "reason": "rain" } }),
            422,
            "field.not_an_option",
            None,
        ),
        (
            json!({ "inputs": { "reason": "other", "detail": "x", "note": 1 } }),
            422,
            "command.input_unknown",
            Some("note"),
        ),
        (
            json!({ "inputs": { "reason": 7 } }),
            422,
            "field.wrong_type",
            None,
        ),
    ] {
        let (s, j) = w
            .call("POST", &cancel(""), Some(&admin), None, Some(body.clone()))
            .await;
        assert_eq!(
            (s.as_u16(), j["code"].as_str()),
            (st, Some(code)),
            "{body}: {j}"
        );
        if let Some(i) = input {
            assert_eq!(j["params"]["input"], i, "{j}");
        }
    }
    let good = json!({ "inputs": { "reason": "other", "detail": "the room is flooded" } });
    // Dry run: the would-be record, nothing written; the same refusals as the real command.
    let (s, j) = w
        .call(
            "POST",
            &cancel("?dry_run=true"),
            Some(&admin),
            None,
            Some(good.clone()),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(
        (j["dry_run"].clone(), j["record"]["status"].clone()),
        (json!(true), json!("cancelled"))
    );
    assert_eq!(status().await, "planned", "a dry run writes nothing");
    assert!(
        w.db.trail(w.tenant, id)
            .await
            .iter()
            .all(|t| t.0 != "cancel")
    );
    let (s, j) = w
        .call(
            "POST",
            &cancel("?dry_run=true"),
            Some(&admin),
            None,
            Some(json!({ "inputs": {} })),
        )
        .await;
    assert_eq!(
        (s.as_u16(), j["code"].clone()),
        (422, json!("command.input_required"))
    );
    // The real command, then a second one.
    let (s, j) = w
        .call("POST", &cancel(""), Some(&admin), None, Some(good.clone()))
        .await;
    assert_eq!(
        (s, j["record"]["status"].clone()),
        (StatusCode::OK, json!("cancelled")),
        "{j}"
    );
    assert_eq!(status().await, "cancelled");
    let (s, j) = w
        .call("POST", &cancel(""), Some(&admin), None, Some(good.clone()))
        .await;
    assert_eq!(
        (s.as_u16(), j["code"].clone()),
        (409, json!("lifecycle.transition_not_allowed"))
    );

    // The guard: a second session has ended, but no timer has run, so it is still "planned".
    let o2 = w
        .ok(
            "POST",
            "/v1/occurrences",
            &admin,
            Some(create("2026-12-01T08:00:00Z", "2026-12-01T09:00:00Z")),
        )
        .await;
    let id2 = uuid(&o2["id"]);
    let path2 = format!("/v1/commands/occurrences/{id2}/cancel");
    let (s, j) = w
        .call("POST", &path2, Some(&admin), None, Some(good.clone()))
        .await;
    assert_eq!(
        (s.as_u16(), j["code"].clone()),
        (409, json!("occurrence.already_ended")),
        "{j}"
    );
    let (s, j) = w
        .call(
            "POST",
            &format!("{path2}?dry_run=true"),
            Some(&admin),
            None,
            Some(good.clone()),
        )
        .await;
    assert_eq!(
        (s.as_u16(), j["code"].clone()),
        (409, json!("occurrence.already_ended")),
        "{j}"
    );
    // The series edit route cancels through the same command and the same rules.
    let (s, j) = w
        .call(
            "POST",
            &format!("/v1/occurrences/{id2}/edit"),
            Some(&admin),
            None,
            Some(json!({ "scope": "this", "cancel": {} })),
        )
        .await;
    assert_eq!(
        (s.as_u16(), j["code"].clone()),
        (409, json!("series.not_in_series")),
        "{j}"
    );
    let (s, j) = w
        .call(
            "POST",
            "/v1/commands/occurrences/nope/cancel",
            Some(&admin),
            None,
            Some(good.clone()),
        )
        .await;
    assert_eq!(
        (s.as_u16(), j["code"].clone()),
        (422, json!("field.wrong_type"))
    );
    let (s, j) = w
        .call(
            "POST",
            &format!("/v1/commands/occurrences/{id2}/delete"),
            Some(&admin),
            None,
            Some(good),
        )
        .await;
    assert_eq!(
        (s.as_u16(), j["code"].clone()),
        (422, json!("command.unknown"))
    );
    w.db.drop_db().await;
}

impl W {
    /// The bootstrap coordinator's own context (an admin: `admin.roles` = [coordinator]).
    fn boss(&self) -> RequestCtx {
        self.s
            .auth
            .verify_dev(Some(&format!("Bearer {}", self.admin)), None)
            .unwrap()
    }

    /// The network unit above `site` (the world's root).
    fn network(&self) -> Uuid {
        self.network
    }

    async fn create_series(&self, body: J) -> (StatusCode, J) {
        let mut b = json!({
            "site_id": self.site, "title": "Maths", "time_zone": "Europe/Paris", "duration_minutes": 60,
        });
        for (k, v) in body.as_object().unwrap() {
            b[k] = v.clone();
        }
        self.call(
            "POST",
            "/v1/series",
            Some(&self.admin.clone()),
            None,
            Some(b),
        )
        .await
    }

    async fn extend(&self, series: Uuid, until: &str) -> (StatusCode, J) {
        self.call(
            "POST",
            &format!("/v1/series/{series}/extend"),
            Some(&self.admin.clone()),
            None,
            Some(json!({ "until_on": until })),
        )
        .await
    }

    /// Local start days of every occurrence, oldest first.
    async fn days(&self) -> Vec<String> {
        self.shape()
            .await
            .into_iter()
            .map(|(d, _)| d[..10].to_string())
            .collect()
    }
}

/// T1 (planning step 7): closed days come from the site's calendar, inherited down the org tree (network and
/// site values combined), and from the period; a series skips them unless it allows them; it stops at its own
/// last day (`until_on`, a commitment's end); a set with every date closed is `series.no_occurrence`; one-offs and
/// "this" moves follow the same holiday rule.
#[tokio::test]
async fn t1_closed_days_are_inherited_and_the_series_stops_at_its_last_day() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-10-01T08:00:00Z")).await;
    let k = w.s.kernel.clone();
    let boss = w.boss();
    k.set_org_unit_setting(
        &boss,
        "calendar.closed_days",
        w.network(),
        json!(["2026-11-11"]),
    )
    .await
    .unwrap();
    k.set_org_unit_setting(&boss, "calendar.closed_days", w.site, json!(["2026-11-18"]))
        .await
        .unwrap();
    let period = w.school_year(&["2026-12-02"]).await;
    let (tutor, _) = w.tutor().await;
    let (_, child, _) = w.family().await;
    let who = json!({ "provider_id": tutor, "beneficiary_id": child, "period_id": period });
    let mut body = who.clone();
    body["starts_at"] = json!("2026-11-04T16:00:00Z");
    body["rrule"] = json!("FREQ=WEEKLY");
    body["until_on"] = json!("2026-12-16");
    let (st, j) = w.create_series(body).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    assert_eq!(
        j["series"]["closed_day_policy"], "skip",
        "the site's default"
    );
    let series = uuid(&j["series"]["id"]);
    assert_eq!(
        w.days().await,
        ["2026-11-04", "2026-11-25", "2026-12-09", "2026-12-16"],
        "network, site and period closed days skipped; nothing after until_on"
    );

    // A "this" move onto a closed day is refused; onto an open day it is fine.
    let occ = w.occurrences(&w.admin.clone()).await;
    let first = occ[0]["id"].as_str().unwrap().to_string();
    let (st, j) = w
        .edit(
            &w.admin.clone(),
            &first,
            json!({ "scope": "this", "date": "2026-11-11" }),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT, "{j}");
    assert_eq!(j["code"], "occurrence.closed_day");
    assert_eq!(j["params"]["day"], "2026-11-11");

    // Every date of the set closed: refused before anything is stored.
    let mut body = who.clone();
    body["starts_at"] = json!("2026-11-11T16:00:00Z");
    body["rrule"] = json!("FREQ=WEEKLY;COUNT=2");
    let (st, j) = w.create_series(body.clone()).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{j}");
    assert_eq!(j["code"], "series.no_occurrence");
    // The same series allowing closed days runs on them, flagged.
    body["closed_day_policy"] = json!("allow");
    let (st, j) = w.create_series(body.clone()).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let made = j["occurrences"].as_array().unwrap();
    assert_eq!(made.len(), 2);
    assert!(made.iter().all(|o| o["closed_day_allowed"] == true), "{j}");
    body["closed_day_policy"] = json!("sometimes");
    let (st, j) = w.create_series(body).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{j}");
    assert_eq!(j["code"], "series.closed_day_policy_unknown");

    // One-offs: the same calendar, unless allowed on purpose.
    let one = |allow: bool| {
        json!({
            "site_id": w.site, "provider_id": tutor, "beneficiary_id": child, "title": "Extra",
            "starts_at": "2026-11-11T09:00:00Z", "ends_at": "2026-11-11T10:00:00Z", "allow_closed_day": allow,
        })
    };
    let (st, j) = w
        .call(
            "POST",
            "/v1/occurrences",
            Some(&w.admin.clone()),
            None,
            Some(one(false)),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT, "{j}");
    assert_eq!(j["code"], "occurrence.closed_day");
    let (st, j) = w
        .call(
            "POST",
            "/v1/occurrences",
            Some(&w.admin.clone()),
            None,
            Some(one(true)),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    assert_eq!(j["closed_day_allowed"], true);
    let _ = series;
    w.done().await;
}

/// T2 (planning step 7): extending a series to a commitment's new end adds only the missing dates: none on a day
/// whose occurrence was moved or cancelled, none twice when two extensions run at once, none on a replay.
#[tokio::test]
async fn t2_extension_adds_only_missing_dates_once() {
    // Concurrent extensions are about the series, not the edge: its rate keys at their declared maximum.
    let Some(w) = world_with(&server::edge::widest_rates(manifest::tutoring())).await else {
        return;
    };
    w.clock(at("2026-10-01T08:00:00Z")).await;
    let period = w.school_year(&[]).await;
    let (tutor, _) = w.tutor().await;
    let (_, child, _) = w.family().await;
    let (st, j) = w
        .create_series(json!({
            "provider_id": tutor, "beneficiary_id": child, "period_id": period,
            "starts_at": "2026-11-02T16:00:00Z", "rrule": "FREQ=WEEKLY", "until_on": "2026-11-16",
        }))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let series = uuid(&j["series"]["id"]);
    assert_eq!(w.days().await, ["2026-11-02", "2026-11-09", "2026-11-16"]);
    let occ = w.occurrences(&w.admin.clone()).await;
    let id = |i: usize| occ[i]["id"].as_str().unwrap().to_string();
    let admin = w.admin.clone();
    // Move the 2nd to the Tuesday, cancel the 3rd.
    let (st, j) = w
        .edit(
            &admin,
            &id(1),
            json!({ "scope": "this", "date": "2026-11-10" }),
        )
        .await;
    assert!(st.is_success(), "{j}");
    let (st, j) = w
        .edit(
            &admin,
            &id(2),
            json!({ "scope": "this", "cancel": { "reason": "provider_unavailable" } }),
        )
        .await;
    assert!(st.is_success(), "{j}");

    // Two extensions to the same new end at once: three dates added in all, once each.
    let (a, b) = tokio::join!(
        w.extend(series, "2026-12-07"),
        w.extend(series, "2026-12-07")
    );
    assert!(a.0.is_success() && b.0.is_success(), "{a:?} {b:?}");
    let added = a.1["items"].as_array().unwrap().len() + b.1["items"].as_array().unwrap().len();
    assert_eq!(added, 3, "{a:?} {b:?}");
    assert_eq!(
        w.shape().await,
        [
            ("2026-11-02T17:00".to_string(), "planned".to_string()),
            ("2026-11-10T17:00".into(), "planned".into()),
            ("2026-11-16T17:00".into(), "cancelled".into()),
            ("2026-11-23T17:00".into(), "planned".into()),
            ("2026-11-30T17:00".into(), "planned".into()),
            ("2026-12-07T17:00".into(), "planned".into()),
        ],
        "nothing on the moved or cancelled days"
    );
    // A replay adds nothing.
    let (st, j) = w.extend(series, "2026-12-07").await;
    assert!(st.is_success(), "{j}");
    assert_eq!(j["items"], json!([]));
    let s = w
        .ok("GET", &format!("/v1/series/{series}"), &admin, None)
        .await;
    assert_eq!(s["until_on"], "2026-12-07");
    w.done().await;
}

/// Planning step 7: rule sets. A/B weeks are two fortnightly rules a week apart, plus an explicit date; every
/// generated occurrence gets the series' roster; a "this and following" split and an "all" edit of the part
/// before keep exactly one occurrence per date (each extra rule and date belongs to one part).
#[tokio::test]
async fn series_rule_sets_split_without_duplicates_and_carry_the_roster() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-10-01T08:00:00Z")).await;
    let period = w.school_year(&[]).await;
    let (tutor, _) = w.tutor().await;
    let (parent, child, _) = w.family().await;
    // Nobody is on a session as something it has no word for.
    let (st, j) = w
        .create_series(json!({
            "provider_id": tutor, "beneficiary_id": child, "period_id": period,
            "starts_at": "2026-11-02T16:00:00Z", "rrule": "FREQ=WEEKLY;BYDAY=MO", "until_on": "2026-11-30",
            "roster": [{ "party_id": parent, "role": "coach" }],
        }))
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("field.not_an_option")
        ),
        "a role without words is written: {j}"
    );
    let (st, j) = w
        .create_series(json!({
            "provider_id": tutor, "beneficiary_id": child, "period_id": period,
            "starts_at": "2026-11-02T16:00:00Z", "rrule": "FREQ=WEEKLY;INTERVAL=2;BYDAY=MO",
            "rules": [{ "rrule": "FREQ=WEEKLY;INTERVAL=2;BYDAY=TU", "starts_on": "2026-11-10" }],
            "rdates": ["2026-11-20"], "until_on": "2026-11-30",
            "roster": [{ "party_id": parent, "role": "observer" }],
        }))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let expect = [
        "2026-11-02",
        "2026-11-10",
        "2026-11-16",
        "2026-11-20",
        "2026-11-24",
        "2026-11-30",
    ];
    assert_eq!(
        w.days().await,
        expect,
        "week A Monday, week B Tuesday, one Friday"
    );

    // The roster: one observer participation per occurrence.
    let ctx = w.boss();
    for o in j["occurrences"].as_array().unwrap() {
        let q = kernel_api::ListQuery::default()
            .filter(
                "occurrence_id",
                kernel_api::Op::Eq,
                Value::Uuid(uuid(&o["id"])),
            )
            .limit(10);
        let p = w.s.kernel.list(&ctx, "participations", q).await.unwrap();
        assert_eq!(p.len(), 1, "{o}");
        assert_eq!(p[0].get("party_id"), Some(&Value::Uuid(parent)));
        assert_eq!(p[0].get("role"), Some(&Value::Text("observer".into())));
    }

    // Split at the third (Monday 16 Nov) to 18:00: the Friday date and the week B Tuesday follow the new part.
    let occ = w.occurrences(&w.admin.clone()).await;
    let id = |i: usize| occ[i]["id"].as_str().unwrap().to_string();
    let admin = w.admin.clone();
    let (st, j) = w
        .edit(
            &admin,
            &id(2),
            json!({ "scope": "following", "local_time": "18:00:00" }),
        )
        .await;
    assert!(st.is_success(), "{j}");
    let shape: Vec<String> = w.shape().await.into_iter().map(|(d, _)| d).collect();
    assert_eq!(
        shape,
        [
            "2026-11-02T17:00",
            "2026-11-10T17:00",
            "2026-11-16T18:00",
            "2026-11-20T18:00",
            "2026-11-24T18:00",
            "2026-11-30T18:00",
        ]
    );
    // "All" on the part before, to 08:00: its two occurrences move, nothing is added on the later days.
    let (st, j) = w
        .edit(
            &admin,
            &id(0),
            json!({ "scope": "all", "local_time": "08:00:00" }),
        )
        .await;
    assert!(st.is_success(), "{j}");
    assert_eq!(
        w.days().await,
        expect,
        "one occurrence per date after both edits"
    );
    w.done().await;
}

/// Planning step 7: an occurrence that has started may be edited on its own back to the site's
/// `series.retro_edit_days` (org-unit config, nearest unit first), never before its period's start; a series-wide
/// edit from the past stays refused.
#[tokio::test]
async fn retro_edit_window_is_per_site_and_floored_at_the_period_start() {
    // The host allows 30 days; the tenant keeps a week. A ceiling key: no level below the platform can raise it.
    let Some(w) = world_with(&[("series.retro_edit_days", json!(30))]).await else {
        return;
    };
    w.clock(at("2026-09-03T08:00:00Z")).await;
    let period = w.school_year(&[]).await;
    let (tutor, _) = w.tutor().await;
    let (_, child, _) = w.family().await;
    let (st, j) = w
        .create_series(json!({
            "provider_id": tutor, "beneficiary_id": child, "period_id": period,
            "starts_at": "2026-09-07T15:00:00Z", "rrule": "FREQ=WEEKLY;COUNT=4",
        }))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let occ = w.occurrences(&w.admin.clone()).await;
    let id = |i: usize| occ[i]["id"].as_str().unwrap().to_string();
    let admin = w.admin.clone();
    w.clock(at("2026-09-16T08:00:00Z")).await;
    let title = |t: &str| json!({ "scope": "this", "title": t });
    let k = w.s.kernel.clone();
    let boss = w.boss();
    k.set_tenant_setting(&boss, "series.retro_edit_days", json!(7))
        .await
        .unwrap();
    // A week of site-local days: from the start of 9 Sep; 14 Sep is editable, 7 Sep is not.
    let (st, j) = w.edit(&admin, &id(1), title("Late notes")).await;
    assert!(st.is_success(), "{j}");
    let (st, j) = w.edit(&admin, &id(0), title("Too late")).await;
    assert_eq!(st, StatusCode::CONFLICT, "{j}");
    assert_eq!(j["code"], "series.edit_past");
    assert_eq!(j["params"]["earliest"], "2026-09-09T00:00:00");

    // The network allows 30 days; the site closes it to today: the site, nearest, answers.
    k.set_org_unit_setting(&boss, "series.retro_edit_days", w.network(), json!(30))
        .await
        .unwrap();
    k.set_org_unit_setting(&boss, "series.retro_edit_days", w.site, json!(0))
        .await
        .unwrap();
    let (st, j) = w.edit(&admin, &id(1), title("Closed")).await;
    assert_eq!(st, StatusCode::CONFLICT, "{j}");
    // The site takes 30 too: 30 days back reaches before the period start, which is the floor.
    k.set_org_unit_setting(&boss, "series.retro_edit_days", w.site, json!(30))
        .await
        .unwrap();
    let (st, j) = w.edit(&admin, &id(0), title("Fixed")).await;
    assert!(st.is_success(), "{j}");
    let (st, j) = w
        .edit(
            &admin,
            &id(0),
            json!({ "scope": "this", "date": "2026-08-31" }),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT, "{j}");
    assert_eq!(j["code"], "series.edit_past");
    assert_eq!(j["params"]["earliest"], "2026-09-01T00:00:00");
    // A series-wide edit from a past occurrence stays refused.
    let (st, j) = w
        .edit(
            &admin,
            &id(1),
            json!({ "scope": "following", "local_time": "18:00:00" }),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT, "{j}");
    assert_eq!(j["code"], "series.edit_past");
    w.done().await;
}

/// Review F1: a series whose last day is the day before a change that skips midnight (Chile, 6 Sep 2026) is
/// created and extended; the day boundary is the first valid instant, never a refusal, and an extension is one
/// unit of work.
#[tokio::test]
async fn a_last_day_before_a_midnight_change_is_not_refused() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-08-20T08:00:00Z")).await;
    let period = w.school_year(&[]).await;
    let (tutor, _) = w.tutor().await;
    let (_, child, _) = w.family().await;
    let (st, j) = w
        .create_series(json!({
            "provider_id": tutor, "beneficiary_id": child, "period_id": period, "time_zone": "America/Santiago",
            "starts_at": "2026-09-01T21:00:00Z", "rrule": "FREQ=DAILY", "until_on": "2026-09-05",
        }))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    assert_eq!(j["occurrences"].as_array().unwrap().len(), 5, "1 to 5 Sep");
    let series = uuid(&j["series"]["id"]);
    let (st, j) = w.extend(series, "2026-09-07").await;
    assert!(st.is_success(), "{j}");
    assert_eq!(j["items"].as_array().unwrap().len(), 2, "6 and 7 Sep");
    w.done().await;
}

/// Review F2: an extra rule starting on a DST gap day and an explicit date on one follow the gap policy (02:30
/// does not exist on 28 Mar 2027 in Paris: 03:30), and a gap date far outside the horizon refuses nothing.
#[tokio::test]
async fn extra_rules_and_dates_on_a_dst_gap_day_follow_the_gap_policy() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-10-01T08:00:00Z")).await;
    let period = w.school_year(&[]).await;
    // Each series has its own tutor and child: the three would otherwise book the same people at once (step 4).
    let base = |(tutor, child): (Uuid, Uuid), extra: J| {
        let mut b = json!({
            "provider_id": tutor, "beneficiary_id": child, "period_id": period,
            "starts_at": "2027-03-20T01:30:00Z", "rrule": "FREQ=WEEKLY", "until_on": "2027-04-04",
        });
        for (k, v) in extra.as_object().unwrap() {
            b[k] = v.clone();
        }
        b
    };
    let starts = |j: &J| -> Vec<String> {
        let mut v: Vec<String> = j["occurrences"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["local_start"].as_str().unwrap()[..16].to_string())
            .collect();
        v.sort();
        v
    };
    let (st, j) = w
        .create_series(base(
            w.pair().await,
            json!({
                "rules": [{ "rrule": "FREQ=WEEKLY", "starts_on": "2027-03-28" }],
            }),
        ))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    assert_eq!(
        starts(&j),
        [
            "2027-03-20T02:30",
            "2027-03-27T02:30",
            "2027-03-28T03:30",
            "2027-04-03T02:30",
            "2027-04-04T02:30",
        ]
    );
    let (st, j) = w
        .create_series(base(w.pair().await, json!({ "rdates": ["2027-03-28"] })))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    assert_eq!(
        starts(&j),
        [
            "2027-03-20T02:30",
            "2027-03-27T02:30",
            "2027-03-28T03:30",
            "2027-04-03T02:30"
        ]
    );
    // The gap date is after the series' last day: ignored, not refused.
    let (st, j) = w
        .create_series(base(
            w.pair().await,
            json!({ "rdates": ["2027-03-28"], "until_on": "2027-03-27" }),
        ))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    assert_eq!(starts(&j), ["2027-03-20T02:30", "2027-03-27T02:30"]);
    w.done().await;
}

/// Review F4: a sub-daily rule is refused with its own code (it used to be thinned to one session a day).
#[tokio::test]
async fn sub_daily_series_are_refused() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-10-01T08:00:00Z")).await;
    let period = w.school_year(&[]).await;
    let (tutor, _) = w.tutor().await;
    let (_, child, _) = w.family().await;
    let (st, j) = w
        .create_series(json!({
            "provider_id": tutor, "beneficiary_id": child, "period_id": period, "time_zone": "Europe/Berlin",
            "starts_at": "2026-10-05T07:00:00Z", "rrule": "FREQ=HOURLY;COUNT=4",
        }))
        .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{j}");
    assert_eq!(j["code"], "series.frequency_unsupported");
    assert_eq!(j["params"]["freq"], "HOURLY");
    w.done().await;
}

/// Review round 2: an extension is one unit of work. When one of its writes is refused (here a roster that
/// names the same party twice, so the second participation breaks the one-per-party key), the new last day is
/// not stored and no occurrence is added.
#[tokio::test]
async fn a_refused_extension_changes_nothing() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-10-01T08:00:00Z")).await;
    let period = w.school_year(&[]).await;
    let (tutor, _) = w.tutor().await;
    let (parent, child, _) = w.family().await;
    let (st, j) = w
        .create_series(json!({
            "provider_id": tutor, "beneficiary_id": child, "period_id": period,
            "starts_at": "2026-11-02T16:00:00Z", "rrule": "FREQ=WEEKLY", "until_on": "2026-11-16",
        }))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let series = uuid(&j["series"]["id"]);
    let version = j["series"]["version"].as_i64().unwrap();
    let twice = json!([
        { "party_id": parent.to_string(), "role": "observer" },
        { "party_id": parent.to_string(), "role": "observer" },
    ]);
    w.s.kernel
        .update(
            &w.boss(),
            "series",
            RecordId(series),
            Record::from([
                ("roster".to_string(), Value::Json(twice)),
                ("version".to_string(), Value::Int(version)),
            ]),
        )
        .await
        .unwrap();
    let (st, j) = w.extend(series, "2026-12-07").await;
    assert!(
        !st.is_success(),
        "the duplicate participation must refuse the run: {j}"
    );
    let s = w
        .ok(
            "GET",
            &format!("/v1/series/{series}"),
            &w.admin.clone(),
            None,
        )
        .await;
    assert_eq!(
        s["until_on"], "2026-11-16",
        "the last day was stored without its additions"
    );
    assert_eq!(w.days().await, ["2026-11-02", "2026-11-09", "2026-11-16"]);
    w.done().await;
}

/// Review round 2: `series.retro_edit_days` is a ceiling. A tenant and a site asking for 30 days under the
/// platform's 7 get 7: a session 9 days back stays fixed.
#[tokio::test]
async fn retro_window_cannot_be_raised_above_the_platform_value() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-09-03T08:00:00Z")).await;
    let period = w.school_year(&[]).await;
    let (tutor, _) = w.tutor().await;
    let (_, child, _) = w.family().await;
    let (st, j) = w
        .create_series(json!({
            "provider_id": tutor, "beneficiary_id": child, "period_id": period,
            "starts_at": "2026-09-07T15:00:00Z", "rrule": "FREQ=WEEKLY;COUNT=2",
        }))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let first = w.occurrences(&w.admin.clone()).await[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (k, boss) = (w.s.kernel.clone(), w.boss());
    k.set_tenant_setting(&boss, "series.retro_edit_days", json!(30))
        .await
        .unwrap();
    k.set_org_unit_setting(&boss, "series.retro_edit_days", w.site, json!(30))
        .await
        .unwrap();
    w.clock(at("2026-09-16T08:00:00Z")).await;
    let (st, j) = w
        .edit(
            &w.admin.clone(),
            &first,
            json!({ "scope": "this", "title": "Late" }),
        )
        .await;
    assert_eq!(
        st,
        StatusCode::CONFLICT,
        "a site raised the window past the platform's: {j}"
    );
    assert_eq!(j["code"], "series.edit_past");
    assert_eq!(j["params"]["earliest"], "2026-09-09T00:00:00");
    w.done().await;
}

/// Contract v1 (`docs/contract-v1.md` §3, `contract-v1-5`): the answers of the scheduling module's routes
/// (periods, series, occurrences, reports), frozen as shapes in `contracts/v<n>/http-modules.json`. Their bodies
/// are the module's own documents (fixed keys, not a blueprint's fields), so every key and JSON type counts.
#[tokio::test]
async fn contract_v1_module_route_envelopes_are_unchanged_or_bumped() {
    use fitness::contract::http::{answer, shape};
    let Some(w) = world().await else { return };
    let admin = w.admin.clone();
    let mut out = std::collections::BTreeMap::new();
    let mut put = |name: &str, (st, j): (StatusCode, J)| {
        assert!(st.is_success(), "{name}: {st} {j}");
        out.insert(name.to_string(), answer(st.as_u16(), shape(&j)));
        j
    };
    w.clock(at("2026-12-01T08:00:00Z")).await;
    let body = json!({
        "org_unit_id": w.site, "kind": "school_year", "name": "2026-2027",
        "starts_on": "2026-09-01", "ends_on": "2027-06-30", "time_zone": "Europe/Paris", "closed_days": [],
    });
    let p = put(
        "periods.create",
        w.call("POST", "/v1/periods", Some(&admin), None, Some(body))
            .await,
    );
    let period = uuid(&p["id"]);
    put(
        "periods.list",
        w.call("GET", "/v1/periods", Some(&admin), None, None).await,
    );
    let (tutor, tutor_tok) = w.tutor().await;
    let (_, child, _) = w.family().await;

    let s = put(
        "series.create",
        w.series(
            tutor,
            child,
            period,
            "2026-12-07T16:00:00Z",
            "FREQ=WEEKLY;COUNT=1",
        )
        .await,
    );
    let sid = s["series"]["id"].as_str().unwrap().to_string();
    let occ = uuid(&s["occurrences"][0]["id"]);
    put(
        "series.list",
        w.call("GET", "/v1/series", Some(&admin), None, None).await,
    );
    put(
        "series.detail",
        w.call(
            "GET",
            &format!("/v1/series/{sid}"),
            Some(&admin),
            None,
            None,
        )
        .await,
    );
    let open = w
        .series(tutor, child, period, "2027-01-04T16:00:00Z", "FREQ=WEEKLY")
        .await
        .1;
    put(
        "series.extend",
        w.call(
            "POST",
            &format!(
                "/v1/series/{}/extend",
                open["series"]["id"].as_str().unwrap()
            ),
            Some(&admin),
            None,
            Some(json!({ "until_on": "2027-06-30" })),
        )
        .await,
    );

    let one = json!({
        "site_id": w.site, "provider_id": tutor, "beneficiary_id": child, "title": "Visit",
        "starts_at": "2026-12-09T10:00:00Z", "ends_at": "2026-12-09T11:00:00Z",
    });
    let o = put(
        "occurrences.create",
        w.call("POST", "/v1/occurrences", Some(&admin), None, Some(one))
            .await,
    );
    let oid = o["id"].as_str().unwrap().to_string();
    put(
        "occurrences.list",
        w.call("GET", "/v1/occurrences", Some(&admin), None, None)
            .await,
    );
    put(
        "occurrences.detail",
        w.call(
            "GET",
            &format!("/v1/occurrences/{oid}"),
            Some(&admin),
            None,
            None,
        )
        .await,
    );
    put(
        "occurrences.edit",
        w.call(
            "POST",
            &format!(
                "/v1/occurrences/{}/edit",
                open["occurrences"][0]["id"].as_str().unwrap()
            ),
            Some(&admin),
            None,
            Some(json!({ "scope": "this", "title": "Visit (moved)" })),
        )
        .await,
    );
    // Previews (`?dry_run=true`): the write's own envelope, marked `dry_run`, nothing kept.
    put(
        "occurrences.create.preview",
        w.call(
            "POST",
            "/v1/occurrences?dry_run=true",
            Some(&admin),
            None,
            Some(json!({
                "site_id": w.site, "provider_id": tutor, "beneficiary_id": child, "title": "Visit",
                "starts_at": "2026-12-10T10:00:00Z", "ends_at": "2026-12-10T11:00:00Z",
            })),
        )
        .await,
    );
    put(
        "occurrences.edit.preview",
        w.call(
            "POST",
            &format!(
                "/v1/occurrences/{}/edit?dry_run=true",
                open["occurrences"][1]["id"].as_str().unwrap()
            ),
            Some(&admin),
            None,
            Some(json!({ "scope": "this", "title": "Visit (preview)" })),
        )
        .await,
    );
    put(
        "series.create.preview",
        w.call(
            "POST",
            "/v1/series?dry_run=true",
            Some(&admin),
            None,
            Some(json!({
                "site_id": w.site, "provider_id": tutor, "beneficiary_id": child, "period_id": period,
                "title": "Preview", "starts_at": "2027-01-05T08:00:00Z", "time_zone": "Europe/Paris",
                "rrule": "FREQ=WEEKLY;COUNT=2", "duration_minutes": 60,
            })),
        )
        .await,
    );
    put(
        "series.extend.preview",
        w.call(
            "POST",
            &format!(
                "/v1/series/{}/extend?dry_run=true",
                open["series"]["id"].as_str().unwrap()
            ),
            Some(&admin),
            None,
            Some(json!({ "until_on": "2027-06-30" })),
        )
        .await,
    );

    // A report is drafted when the occurrence is done; its author signs it. An in-person session settles once the
    // declared overrun grace after its end has passed (#47), so the clock goes past end plus grace.
    let start = at("2026-12-07T16:00:00Z");
    w.clock(start + TimeDelta::minutes(1)).await;
    w.joined(occ, tutor, start + TimeDelta::minutes(1)).await;
    w.joined(occ, child, start + TimeDelta::minutes(1)).await;
    let grace = kernel_api::settings::int(
        &*w.s.kernel,
        &RequestCtx::user(w.tenant, ActorId(w.admin_id)),
        ConfigKey("occurrence.overrun_grace_minutes"),
    )
    .await
    .unwrap();
    w.clock(start + TimeDelta::minutes(61 + grace)).await;
    w.run_timers().await;
    let r = put(
        "occurrences.report",
        w.call(
            "GET",
            &format!("/v1/occurrences/{occ}/report"),
            Some(&tutor_tok),
            None,
            None,
        )
        .await,
    );
    let rid = r["id"].as_str().unwrap().to_string();
    put(
        "reports.sign",
        w.call(
            "POST",
            &format!("/v1/reports/{rid}/sign"),
            Some(&tutor_tok),
            None,
            None,
        )
        .await,
    );

    let text = serde_json::to_string_pretty(&out).unwrap() + "\n";
    if let Ok(p) = std::env::var("CONTRACT_DUMP_MODULES") {
        std::fs::write(p, &text).unwrap();
    }
    let bless = std::env::var("CONTRACT_BLESS").as_deref() == Ok("1");
    if let Err(e) = fitness::contract::check(&fitness::root(), "http-modules.json", &text, bless) {
        panic!("{e}");
    }
    w.done().await;
}
