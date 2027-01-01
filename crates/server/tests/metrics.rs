//! Measures (ADR 025, `packs/tutoring/metrics.yaml`): each equals a hand count of the records its reader may see, and
//! never counts one they may not, nor a value a list would hide from them.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

struct W {
    s: Shared,
    db: TestDb,
    tenant: TenantId,
    site_a: Uuid,
    site_b: Uuid,
    child: Uuid,
    manager: String,
    manager_id: ActorId,
    parent: String,
    outsider: String,
    coord_a: String,
    remote: String,
    other_manager: String,
    admin: String,
    other_admin: String,
}

async fn world() -> Option<W> {
    world_on(manifest::tutoring()).await
}

/// The tutoring pack with more measures; two more spans a report section offers: between its deadline and the day it was
/// sent back, which is an internal field, in each direction; one of its two ratings open to everybody who reads it; and
/// two numbers of a person, one of them in the summary.
fn pack_with(measures: &str) -> &'static manifest::Manifest {
    let src = manifest::tutoring_sources();
    let edits = [
        ("packs/tutoring/metrics.yaml", "\nmetrics:\n", format!("\nmetrics:\n{measures}")),
        (
            "packs/tutoring/blueprints/report_section.yaml",
            "  measure: [rating_overall]\n",
            "  measure:
    - rating_overall
    - rating_attention
    - { name: after_deadline, from: due_at, to: returned_at, unit: hours, label: measure.occurrence.duration_hours }
    - { name: before_deadline, from: returned_at, to: due_at, unit: hours, label: measure.occurrence.duration_hours }
"
                .to_string(),
        ),
        (
            "packs/tutoring/blueprints/individual.yaml",
            "  measure: [engagement_months, attendance_rate, days_to_pair]\n",
            "  measure: [hours_target, engagement_months, attendance_rate, days_to_pair]\n".to_string(),
        ),
        (
            "packs/tutoring/blueprints/individual.yaml",
            "  summary: [first_name,",
            "  summary: [hours_target, first_name,".to_string(),
        ),
    ];
    let files: Vec<(&str, String)> = src
        .files
        .iter()
        .map(|(p, t)| {
            let mut text = t.to_string();
            for (_, from, to) in edits.iter().filter(|(path, _, _)| p == path) {
                assert!(text.contains(from), "{p} has no {from:?}");
                text = text.replacen(from, to, 1);
            }
            // the rating leaves the internal list, whatever other fields the list names
            if p.ends_with("/report_section.yaml") {
                let line = (text.lines().find(|l| l.starts_with("  internal: [")))
                    .expect("the internal list");
                let open = line.replacen(" rating_attention,", "", 1);
                assert_ne!(line, open, "rating_attention is not internal any more");
                text = text.replacen(line, &open, 1);
            }
            (*p, text)
        })
        .collect();
    let m = manifest::Manifest::from_sources(&manifest::Sources {
        files: files.iter().map(|(p, t)| (*p, t.as_str())).collect(),
    })
    .expect("patched pack");
    Box::leak(Box::new(m))
}

async fn world_on(man: &'static manifest::Manifest) -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site_a, site_b) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_org_named(
        tenant,
        &[
            (net, None, "Network"),
            (site_a, Some(net), "North site"),
            (site_b, Some(net), "South site"),
        ],
    )
    .await;
    let (m, c, rc) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.bootstrap_member(tenant, ActorId(m), net, "manager", &[net, site_a, site_b])
        .await;
    db.bootstrap_member(tenant, ActorId(c), site_a, "coordinator", &[site_a])
        .await;
    db.bootstrap_member(tenant, ActorId(rc), net, "remote_coordinator", &[net])
        .await;
    let (par, out, child) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.bootstrap_member(tenant, ActorId(par), site_a, "parent", &[])
        .await;
    db.exec(&format!(
        "UPDATE memberships SET children = '[\"{child}\"]' WHERE actor_id = '{par}';"
    ))
    .await;
    // a role no rule lets view a session
    db.bootstrap_member(tenant, ActorId(out), net, "test_admin", &[])
        .await;
    let other = TenantId(Uuid::new_v4());
    db.add_tenant(other, true).await;
    let (other_site, om) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org(other, &[(other_site, None)]).await;
    db.bootstrap_member(other, ActorId(om), other_site, "manager", &[other_site])
        .await;
    // the settings are for the roles of `admin.roles`: the pack's managers, who coordinate the network too
    let (adm, other_adm) = (Uuid::new_v4(), Uuid::new_v4());
    for (t, a, unit) in [(tenant, adm, net), (other, other_adm, other_site)] {
        db.bootstrap_admin(t, ActorId(a), unit, &[unit]).await;
    }
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let kernel = Arc::new(
        server::edge::widest_rates(man)
            .into_iter()
            .fold(db.kernel_on(clock.clone(), man), |k, (key, v)| {
                k.with_platform_setting(key, v).unwrap()
            }),
    );
    let s = Arc::new(AppState {
        kernel,
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    let tok = |t: TenantId, a: Uuid| s.auth.issue(t, ActorId(a), 3600).unwrap();
    let (manager, coord_a, remote, other_manager) = (
        tok(tenant, m),
        tok(tenant, c),
        tok(tenant, rc),
        tok(other, om),
    );
    let (admin, other_admin) = (tok(tenant, adm), tok(other, other_adm));
    let (parent, outsider) = (tok(tenant, par), tok(tenant, out));
    Some(W {
        s,
        db,
        tenant,
        child,
        parent,
        outsider,
        site_a,
        site_b,
        manager,
        manager_id: ActorId(m),
        coord_a,
        remote,
        other_manager,
        admin,
        other_admin,
    })
}

impl W {
    async fn call(&self, path: &str, tok: &str) -> (StatusCode, J) {
        let req = Request::builder()
            .method("GET")
            .uri(path)
            .header("authorization", format!("Bearer {tok}"))
            .body(Body::empty())
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    /// The agency's own measures, set through its settings: the answer.
    async fn set_own(&self, tok: &str, version: i64, own: J) -> (StatusCode, J) {
        self.set(tok, version, json!({ "metrics.own": own })).await
    }

    async fn set(&self, tok: &str, version: i64, values: J) -> (StatusCode, J) {
        let body = json!({ "version": version, "values": values });
        let req = Request::builder()
            .method("PATCH")
            .uri("/v1/settings")
            .header("authorization", format!("Bearer {tok}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    async fn figure(&self, tok: &str, path: &str) -> J {
        let (st, j) = self.call(&format!("/v1/metrics/{path}"), tok).await;
        assert_eq!(st, StatusCode::OK, "{path}: {j}");
        j
    }

    /// `(value, by site_id)` of a session measure.
    async fn by_site(&self, tok: &str, id: &str) -> (J, J, J) {
        let j = self
            .figure(tok, &format!("occurrence/{id}?by=site_id"))
            .await;
        let at = |s: Uuid| j["by"]["site_id"][s.to_string()]["value"].clone();
        (j["value"].clone(), at(self.site_a), at(self.site_b))
    }

    /// Eight sessions, five at North and three at South; S and T are series.
    async fn sessions(&self) {
        let (p1, p2, p3) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let (s, t) = (Some(Uuid::new_v4()), Some(Uuid::new_v4()));
        let (a, b) = (self.site_a, self.site_b);
        for (site, status, mode, minutes, pupil, series) in [
            (a, "done", "in_person", 60, p1, s),
            (a, "done", "in_person", 90, p1, s),
            (a, "done", "remote", 30, p2, None),
            (a, "planned", "in_person", 40, p3, None),
            (a, "missed", "in_person", 50, p3, s),
            (b, "done", "remote", 120, p1, t),
            (b, "beneficiary_absent", "remote", 60, p3, t),
            (b, "cancelled", "in_person", 10, p2, None),
        ] {
            let series = series.map_or("NULL".to_string(), |x| format!("'{x}'"));
            self.db
                .exec(&format!(
                    "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, status, \
                     delivery_mode, title, starts_at, ends_at, series_id) VALUES ('{}', '{}', '{site}', '{}', \
                     '{pupil}', '{status}', '{mode}', 'Session', now(), now() + interval '{minutes} minutes', {series});",
                    self.tenant.0,
                    Uuid::new_v4(),
                    Uuid::new_v4(),
                ))
                .await;
        }
    }

    /// A validated report section about the parent's child.
    async fn section(&self, rating: Option<i64>) {
        let rating = rating.map_or("NULL".to_string(), |r| r.to_string());
        let id = Uuid::new_v4;
        self.db
            .exec(&format!(
                "INSERT INTO report_sections (tenant_id, id, report_id, occurrence_id, site_id, author_id, \
                 beneficiary_id, role, status, due_at, validated_at, occurrence_kind, occurrence_mode, \
                 rating_overall) VALUES ('{}', '{}', '{}', '{}', \
                 '{}', '{}', '{}', 'provider', 'validated', now(), now(), 'tutorial', 'remote', {rating});",
                self.tenant.0,
                id(),
                id(),
                id(),
                self.site_a,
                id(),
                self.child,
            ))
            .await;
    }
}

/// Every measure equals a hand count of the eight sessions, for four readers: the manager (all of them), the North
/// coordinator (five), the remote coordinator (the three remote ones) and another agency's manager (none).
#[tokio::test]
async fn each_measure_equals_a_hand_count_under_the_readers_view() {
    let Some(w) = world().await else { return };
    w.sessions().await;
    let none = J::Null;
    // (measure, reader, all, North, South)
    for (id, who, tok, all, north, south) in [
        (
            "sessions",
            "manager",
            &w.manager,
            json!(8),
            json!(5),
            json!(3),
        ),
        (
            "sessions",
            "coordinator",
            &w.coord_a,
            json!(5),
            json!(5),
            none.clone(),
        ),
        (
            "sessions",
            "remote",
            &w.remote,
            json!(3),
            json!(1),
            json!(2),
        ),
        (
            "sessions",
            "other agency",
            &w.other_manager,
            json!(0),
            none.clone(),
            none.clone(),
        ),
        // S, T and the three sessions outside a series
        (
            "sessions_series_once",
            "manager",
            &w.manager,
            json!(5),
            json!(3),
            json!(2),
        ),
        (
            "sessions_series_once",
            "coordinator",
            &w.coord_a,
            json!(3),
            json!(3),
            none.clone(),
        ),
        (
            "sessions_series_once",
            "remote",
            &w.remote,
            json!(2),
            json!(1),
            json!(1),
        ),
        // 60 + 90 + 30 + 120 minutes done
        (
            "hours_done",
            "manager",
            &w.manager,
            json!("5.00"),
            json!("3.00"),
            json!("2.00"),
        ),
        (
            "hours_done",
            "coordinator",
            &w.coord_a,
            json!("3.00"),
            json!("3.00"),
            none.clone(),
        ),
        (
            "hours_done",
            "remote",
            &w.remote,
            json!("2.50"),
            json!("0.50"),
            json!("2.00"),
        ),
        (
            "hours_done",
            "other agency",
            &w.other_manager,
            json!("0.00"),
            none.clone(),
            none.clone(),
        ),
        // 10 30 40 50 | 60 60 90 120
        (
            "session_length",
            "manager",
            &w.manager,
            json!("55.00"),
            json!("50.00"),
            json!("60.00"),
        ),
        (
            "session_length",
            "coordinator",
            &w.coord_a,
            json!("50.00"),
            json!("50.00"),
            none.clone(),
        ),
        (
            "session_length",
            "other agency",
            &w.other_manager,
            none.clone(),
            none.clone(),
            none.clone(),
        ),
        (
            "learners_met",
            "manager",
            &w.manager,
            json!(2),
            json!(2),
            json!(1),
        ),
        (
            "learners_met",
            "remote",
            &w.remote,
            json!(2),
            json!(1),
            json!(1),
        ),
        // done over done, absent and missed: 4 of 6, 3 of 4, 1 of 2
        (
            "sessions_held_share",
            "manager",
            &w.manager,
            json!("0.6667"),
            json!("0.7500"),
            json!("0.5000"),
        ),
        (
            "sessions_held_share",
            "coordinator",
            &w.coord_a,
            json!("0.7500"),
            json!("0.7500"),
            none.clone(),
        ),
        (
            "sessions_held_share",
            "other agency",
            &w.other_manager,
            none.clone(),
            none.clone(),
            none.clone(),
        ),
    ] {
        assert_eq!(
            w.by_site(tok, id).await,
            (all, north, south),
            "measure {id} as {who} is not the hand count of the sessions they may see"
        );
    }
    // a share keeps both its counts
    let j = w.figure(&w.manager, "occurrence/sessions_held_share").await;
    assert_eq!((&j["part"], &j["whole"]), (&json!(4), &json!(6)), "{j}");
}

/// The dashboard's figures over reports, attendance, feedback, sites and tutors equal a hand count of what each reader
/// may see: the manager both sites, the North coordinator North only, another agency's manager nothing.
#[tokio::test]
async fn the_dashboard_figures_equal_a_hand_count() {
    let Some(w) = world().await else { return };
    w.sessions().await;
    let (t, a, b) = (w.tenant.0, w.site_a, w.site_b);
    let id = Uuid::new_v4;
    for (site, status) in [
        (a, "draft"),
        (a, "submitted"),
        (a, "validated"),
        (a, "deleted"),
        (b, "draft"),
    ] {
        w.db.exec(&format!(
            "INSERT INTO report_sections (tenant_id, id, report_id, occurrence_id, site_id, author_id, beneficiary_id,
               role, status, due_at) VALUES ('{t}', '{}', '{}', '{}', '{site}', '{}', '{}', 'provider', '{status}', now())",
            id(), id(), id(), id(), id()
        ))
        .await;
    }
    for (site, role, status, attendance) in [
        (a, "beneficiary", "active", "'present'"),
        (a, "beneficiary", "active", "'late'"),
        (a, "beneficiary", "active", "'absent_excused'"),
        (a, "beneficiary", "active", "NULL"),
        (a, "beneficiary", "removed", "'absent_excused'"),
        (a, "provider", "active", "'absent_excused'"),
        (b, "beneficiary", "active", "'absent_unexcused'"),
    ] {
        w.db.exec(&format!(
            "INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role, status, attendance)
             VALUES ('{t}', '{}', '{}', '{site}', '{}', '{role}', '{status}', {attendance})",
            id(),
            id(),
            id()
        ))
        .await;
    }
    // Of North's three sessions held, one has its feedback and one a draft; South's one has it, and so has one missed.
    for (site, held, status) in [
        (a, "status = 'done' ORDER BY ends_at LIMIT 1", "complete"),
        (a, "status = 'done' ORDER BY ends_at DESC LIMIT 1", "draft"),
        (b, "status = 'done' LIMIT 1", "complete"),
        (a, "status = 'missed' LIMIT 1", "complete"),
    ] {
        w.db.exec(&format!(
            "INSERT INTO session_feedback (tenant_id, id, occurrence_id, site_id, provider_id, beneficiary_id, status)
             SELECT '{t}', '{}', id, '{site}', '{}', '{}', '{status}' FROM occurrences WHERE site_id = '{site}' AND {held}",
            id(),
            id(),
            id()
        ))
        .await;
    }
    for (site, volunteers, pupils, service) in [(a, "10", "40", "2"), (b, "5", "NULL", "1")] {
        w.db.exec(&format!(
            "INSERT INTO site_profiles (tenant_id, id, org_unit_id, target_volunteers, target_pupils,
               target_service_volunteers)
             VALUES ('{t}', '{}', '{site}', {volunteers}, {pupils}, {service})",
            id()
        ))
        .await;
    }
    for (site, kind, status, months) in [
        (a, "tutor", "active", "12"),
        (a, "tutor", "active", "6"),
        (a, "tutor", "active", "NULL"),
        (a, "tutor", "archived", "3"),
        (a, "staff", "active", "3"),
        (b, "tutor", "active", "3"),
    ] {
        w.db.exec(&format!(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, status, engagement_months)
             VALUES ('{t}', '{}', '{site}', 'Ann', 'Doe', '{kind}', '{status}', {months})",
            id()
        ))
        .await;
    }
    let none = J::Null;
    for (path, all, north, elsewhere) in [
        // the one planned session, 40 minutes at North
        (
            "occurrence/hours_planned",
            json!("0.67"),
            json!("0.67"),
            json!("0.00"),
        ),
        // handed in over asked for: 2 of 4, 2 of 3
        (
            "report_section/reports_written_share",
            json!("0.5000"),
            json!("0.6667"),
            none.clone(),
        ),
        // came over taken: 2 of 4, 2 of 3
        (
            "participation/attendance_share",
            json!("0.5000"),
            json!("0.6667"),
            none.clone(),
        ),
        // 2 of 4, 1 of 3
        (
            "occurrence/feedback_complete_share",
            json!("0.5000"),
            json!("0.3333"),
            none.clone(),
        ),
        (
            "site_profile/volunteers_target",
            json!(15),
            json!(10),
            json!(0),
        ),
        ("site_profile/pupils_target", json!(40), json!(40), json!(0)),
        (
            "site_profile/service_volunteers_target",
            json!(3),
            json!(2),
            json!(0),
        ),
        ("individual/tutors", json!(4), json!(3), json!(0)),
        // 12, 6 and 3; 12 and 6
        (
            "individual/commitment_months",
            json!("7.00"),
            json!("9.00"),
            none.clone(),
        ),
    ] {
        for (who, tok, want) in [
            ("manager", &w.manager, &all),
            ("North coordinator", &w.coord_a, &north),
            ("other agency", &w.other_manager, &elsewhere),
        ] {
            let j = w.figure(tok, path).await;
            assert_eq!(&j["value"], want, "HAND COUNT of {path} as {who}: {j}");
        }
    }
    // A site that is closed no longer counts in what the agency aims for.
    w.db.exec(&format!(
        "UPDATE site_profiles SET status = 'closed' WHERE org_unit_id = '{b}'"
    ))
    .await;
    let j = w.figure(&w.manager, "site_profile/volunteers_target").await;
    assert_eq!(j["value"], json!(10), "A CLOSED SITE still counts: {j}");
    // Feedback is not for a remote coordinator, nor for anyone once its module is off: the share is not known, where 0 %
    // would say that none was sent.
    let share = "occurrence/feedback_complete_share?by=site_id";
    let unknown = |who: &str, j: J| {
        assert_eq!(j["value"], J::Null, "A SHARE NOT KNOWN to {who}: {j}");
        assert_eq!(j["by"]["site_id"][a.to_string()], J::Null, "{who}: {j}");
    };
    let j = w.figure(&w.remote, "occurrence/sessions").await;
    assert_ne!(j["value"], json!(0), "they do see sessions: {j}");
    unknown("a remote coordinator", w.figure(&w.remote, share).await);
    // The same of a share told by a count: the tutors free for a pupil without a pair, once pairs are off.
    w.db.exec(&format!(
        "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, status, actor_id)
         VALUES ('{t}', '{}', '{a}', 'Ann', 'Waiting', 'learner', 'active', '{}')",
        id(),
        id()
    ))
    .await;
    let free = "individual/pupils_tutor_free?by=site_id";
    let j = w.figure(&w.manager, free).await;
    assert_eq!(j["value"], json!("0.0000"), "no tutor is free: {j}");
    w.db.exec(&format!(
        "INSERT INTO config_values (tenant_id, id, key, value)
         VALUES ('{t}', '{}', 'modules.enabled', '[\"scheduling\"]'::jsonb)",
        id()
    ))
    .await;
    unknown(
        "a manager, its module off",
        w.figure(&w.manager, share).await,
    );
    unknown(
        "a manager, by a count of a module off",
        w.figure(&w.manager, free).await,
    );
}

/// A figure over numbers worked out per reader (counts, a ratio of two): each is what the reader's own list shows, so an
/// attendance taken at a site they do not see bends neither the person's rate nor the average.
#[tokio::test]
async fn a_figure_over_counts_reads_them_as_its_reader_does() {
    let Some(w) = world().await else { return };
    let (t, a, b) = (w.tenant.0, w.site_a, w.site_b);
    let id = Uuid::new_v4;
    let (ann, bea, cid, dan, old) = (id(), id(), id(), id(), id());
    for (who, site, status) in [
        (ann, a, "active"),
        (bea, a, "active"),
        (dan, a, "active"),
        (old, a, "archived"),
        (cid, b, "active"),
    ] {
        w.db.exec(&format!(
            "INSERT INTO individuals (tenant_id, id, site_id, actor_id, first_name, last_name, kind, status)
             VALUES ('{t}', '{}', '{site}', '{who}', 'Ann', 'Doe', 'learner', '{status}')",
            id()
        ))
        .await;
    }
    // Ann: 1 of 2 at North, and absent once at South; Bea always came; Cid never; Dan's was never taken.
    for (who, site, attendance) in [
        (ann, a, "present"),
        (ann, a, "absent_excused"),
        (ann, b, "absent_excused"),
        (bea, a, "late"),
        (cid, b, "absent_unexcused"),
        (old, a, "absent_unexcused"),
    ] {
        w.db.exec(&format!(
            "INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role, status, attendance)
             VALUES ('{t}', '{}', '{}', '{site}', '{who}', 'beneficiary', 'active', '{attendance}')",
            id(),
            id()
        ))
        .await;
    }
    for (site, pupils) in [(a, "6"), (b, "NULL")] {
        w.db.exec(&format!(
            "INSERT INTO site_profiles (tenant_id, id, org_unit_id, target_pupils)
             VALUES ('{t}', '{}', '{site}', {pupils})",
            id()
        ))
        .await;
    }
    for (site, status) in [(a, "planned"), (a, "done"), (a, "cancelled"), (b, "done")] {
        w.db.exec(&format!(
            "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, kind, status, delivery_mode,
               title, starts_at, ends_at)
             VALUES ('{t}', '{}', '{site}', '{}', '{}', 'meeting', '{status}', 'in_person', 'Visit', now(),
               now() + interval '1 hour')",
            id(),
            id(),
            id()
        ))
        .await;
    }
    let none = J::Null;
    let rate = "individual/attendance_per_person";
    for (path, who, tok, want, part, whole) in [
        // 33, 100 and 0; 50 and 100
        (rate, "manager", &w.manager, json!("44.33"), None, Some(3)),
        (
            rate,
            "North coordinator",
            &w.coord_a,
            json!("75.00"),
            None,
            Some(2),
        ),
        (
            rate,
            "other agency",
            &w.other_manager,
            none.clone(),
            None,
            Some(0),
        ),
        // 3 pupils of 6 wanted at North; South has no target, so its pupil is left out too
        (
            "site_profile/pupils_against_target",
            "manager",
            &w.manager,
            json!("0.5000"),
            Some(3),
            Some(6),
        ),
        (
            "site_profile/pupils_against_target",
            "other agency",
            &w.other_manager,
            none,
            Some(0),
            Some(0),
        ),
        (
            "site_profile/site_meetings",
            "manager",
            &w.manager,
            json!(3),
            None,
            None,
        ),
        (
            "site_profile/site_meetings",
            "North coordinator",
            &w.coord_a,
            json!(2),
            None,
            None,
        ),
    ] {
        let j = w.figure(tok, path).await;
        assert_eq!(
            (&j["value"], j["part"].as_i64(), j["whole"].as_i64()),
            (&want, part, whole),
            "COUNTED FIGURE {path} as {who}: {j}"
        );
    }
    let j = w.figure(&w.manager, &format!("{rate}?by=site_id")).await;
    assert_eq!(
        (
            &j["by"]["site_id"][a.to_string()]["value"],
            &j["by"]["site_id"][b.to_string()]["value"]
        ),
        (&json!("66.50"), &json!("0.00")),
        "PER SITE: {j}"
    );
    // The sum of percentages says nothing: refused, for the agency's own measures too.
    let sum = json!({ "id": "rates", "labels": { "en": "Rates" }, "entity": "individual",
        "measure": "sum", "of": "attendance_rate" });
    let (st, j) = w.set_own(&w.admin, 0, json!([sum])).await;
    assert_eq!(
        st,
        StatusCode::UNPROCESSABLE_ENTITY,
        "PERCENTAGES SUMMED: {j}"
    );
}

/// The list's own filters narrow a measure, beside the definition's filter and never in its place.
#[tokio::test]
async fn a_request_narrows_a_measure_and_cannot_widen_it() {
    let Some(w) = world().await else { return };
    w.sessions().await;
    for (q, value) in [
        ("f.delivery_mode=remote", "2.50"),
        ("f.status=planned", "0.00"),
        // the two filters both hold: hours of done sessions, whatever the request adds
        (
            "filter=%7B%22field%22%3A%22status%22%2C%22op%22%3A%22in%22%2C%22values%22%3A%5B%22done%22%2C%22missed%22%5D%7D",
            "5.00",
        ),
    ] {
        let j = w
            .figure(&w.manager, &format!("occurrence/hours_done?{q}"))
            .await;
        assert_eq!(
            j["value"],
            json!(value),
            "the definition's filter still holds ({q})"
        );
    }
}

/// A field the reader may not see in a list adds nothing to a measure: a parent reads their child's validated section
/// without its ratings, so their average is empty, while the coordinator's is the hand-made one.
#[tokio::test]
async fn a_measure_reads_a_field_through_the_readers_mask() {
    let Some(w) = world().await else { return };
    for r in [Some(4), Some(5), None] {
        w.section(r).await;
    }
    let (st, j) = w.call("/v1/records/report_section/count", &w.parent).await;
    assert_eq!(
        (st, &j["total"]),
        (StatusCode::OK, &json!(3)),
        "the parent sees the sections: {j}"
    );
    let path = "report_section/report_rating";
    assert_eq!(
        w.figure(&w.coord_a, path).await["value"],
        json!("4.50"),
        "4 and 5; no rating adds nothing"
    );
    let middle = json!({ "id": "middle", "labels": { "en": "Middle" }, "entity": "report_section",
        "measure": "median", "of": "rating_overall" });
    let (st, j) = w.set_own(&w.admin, 0, json!([middle])).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    for id in ["report_rating", "middle"] {
        for (tok, value, whole) in [(&w.coord_a, json!("4.50"), 2), (&w.parent, J::Null, 0)] {
            let j = w.figure(tok, &format!("report_section/{id}")).await;
            let got = (&j["value"], &j["part"], &j["whole"]);
            assert_eq!(
                got,
                (&value, &J::Null, &json!(whole)),
                "OF HOW MANY ({id}): {j}"
            );
        }
    }
    assert_eq!(
        w.figure(&w.parent, path).await["value"],
        J::Null,
        "a measure shows a parent the average of ratings hidden from them"
    );
    // the fields it is cut by are internal too: staff get the categories, a parent one empty category without a figure
    let cut = format!("{path}?by=occurrence_kind,occurrence_mode");
    let by = w.figure(&w.coord_a, &cut).await["by"].clone();
    assert_eq!(by["occurrence_kind"]["tutorial"]["value"], json!("4.50"));
    assert_eq!(by["occurrence_mode"]["remote"]["value"], json!("4.50"));
    let by = w.figure(&w.parent, &cut).await["by"].clone();
    for f in ["occurrence_kind", "occurrence_mode"] {
        assert_eq!(
            by[f],
            json!({ "": { "value": null, "whole": 0 } }),
            "a measure cut by {f} shows a parent categories hidden from them: {by}"
        );
    }
    // nor do they tell them apart by filtering on one
    for q in ["f.occurrence_mode=remote", "f.occurrence_mode=in_person"] {
        let j = w.figure(&w.parent, &format!("{path}?{q}")).await;
        assert_eq!(j["value"], J::Null, "{q}: {j}");
    }
}

/// A joint session is a parent occurrence with one child per tutor. Two weeks of a one-hour joint session with two
/// tutors, in one series, are four sessions and four hours of delivered work, and one series. Beside them, four
/// sessions of one learner.
#[tokio::test]
async fn a_joint_session_counts_once_per_tutor_or_once() {
    let Some(w) = world().await else { return };
    let (series, solo, p1, p2) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let add = async |kind: &str,
                     status: &str,
                     minutes: i64,
                     pupil: Option<Uuid>,
                     parent: Option<Uuid>,
                     series: Option<Uuid>| {
        let id = Uuid::new_v4();
        let sql = |x: Option<Uuid>| x.map_or("NULL".to_string(), |x| format!("'{x}'"));
        w.db.exec(&format!(
            "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, kind, status, \
             delivery_mode, title, starts_at, ends_at, parent_id, series_id) VALUES ('{}', '{id}', '{}', '{}', {}, \
             '{kind}', '{status}', 'in_person', 'Session', now(), now() + interval '{minutes} minutes', {}, {});",
            w.tenant.0,
            w.site_a,
            Uuid::new_v4(),
            sql(pupil),
            sql(parent),
            sql(series),
        ))
        .await;
        id
    };
    for _ in 0..2 {
        let j = add("joint", "done", 60, Some(p1), None, Some(series)).await;
        for p in [p1, p2] {
            add("tutorial", "done", 60, Some(p), Some(j), None).await;
        }
    }
    for (minutes, status) in [(10, "done"), (20, "done"), (30, "missed"), (40, "done")] {
        add("tutorial", status, minutes, Some(solo), None, None).await;
    }
    for (id, hand) in [
        ("sessions", json!(8)),
        // four hours, and 10 + 20 + 40 minutes
        ("hours_done", json!("5.17")),
        // 10 20 30 40 | 60 60 60 60
        ("session_length", json!("50.00")),
        // 7 of 8
        ("sessions_held_share", json!("0.8750")),
        ("learners_met", json!(3)),
        // the series, and the four sessions outside one
        ("sessions_series_once", json!(5)),
    ] {
        assert_eq!(
            w.figure(&w.manager, &format!("occurrence/{id}")).await["value"],
            hand,
            "{id} counts a joint session more often than its reading says"
        );
    }
}

/// An unknown measure, another entity's and one over records the reader may never see answer the same, and the
/// catalogue lists none of the last.
#[tokio::test]
async fn an_unseen_measure_answers_like_an_unknown_one() {
    let Some(w) = world().await else { return };
    w.sessions().await;
    for (tok, path, id) in [
        (&w.manager, "occurrence/nope", "nope"),
        (&w.manager, "occurrence/report_rating", "report_rating"),
        (&w.outsider, "occurrence/sessions", "sessions"),
    ] {
        let (st, j) = w.call(&format!("/v1/metrics/{path}"), tok).await;
        assert_eq!(
            (st, j["code"].as_str(), j["params"]["metric"].as_str()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Some("metric.unknown"),
                Some(id)
            ),
            "a measure the reader may not see is told apart from an unknown one ({path}): {j}"
        );
    }
    let ids = |j: J| -> Vec<String> {
        j["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["id"].as_str().unwrap().into())
            .collect()
    };
    assert!(ids(w.figure(&w.outsider, "occurrence").await).is_empty());
    let j = w.figure(&w.manager, "occurrence?locale=fr").await;
    assert_eq!(j["items"][2]["label"], json!("Heures réalisées"), "{j}");
    assert_eq!(j["items"][2]["unit"], json!("hours"));
    assert_eq!(ids(j).len(), 8);
}

/// A measure is cut by its declared fields only.
#[tokio::test]
async fn a_measure_is_cut_by_its_declared_fields_only() {
    let Some(w) = world().await else { return };
    // filterable, so a count takes it; not declared by the measure
    let (st, j) = w
        .call(
            "/v1/metrics/occurrence/sessions?by=site_id,beneficiary_id",
            &w.manager,
        )
        .await;
    assert_eq!(
        (st, j["code"].as_str(), j["params"]["field"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("metric.not_a_dimension"),
            Some("beneficiary_id")
        ),
        "a measure is cut by a field it does not declare: {j}"
    );
}

/// A reader who has some records as a summary only measures and splits nothing on a field outside it: the figure would
/// tell them the hidden value.
#[tokio::test]
async fn a_reader_of_summaries_measures_summary_fields_only() {
    let Some(w) = world_on(pack_with(
        "  - { id: people, label: metric.sessions, entity: individual, measure: count }
  - { id: in_groups, label: metric.sessions, entity: individual, measure: share, part: { field: support_kind, op: eq, value: collective } }
  - { id: supports, label: metric.sessions, entity: individual, measure: distinct, of: support_kind }
  - { id: per_support, label: metric.sessions, entity: individual, measure: count, once_per: support_kind }
  - { id: per_month, label: metric.sessions, entity: individual, measure: ratio, of: hours_target, over: engagement_months }
",
    ))
    .await
    else {
        return;
    };
    w.db.exec(&format!(
        "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id, support_kind, \
         hours_target, engagement_months) \
         VALUES ('{}', '{}', '{}', 'Lea', 'Home', 'learner', '{}', 'collective', 12, 6);",
        w.tenant.0,
        Uuid::new_v4(),
        w.site_a,
        w.child
    ))
    .await;
    assert_eq!(
        w.figure(&w.parent, "individual/people").await["value"],
        json!(1),
        "the parent has their child's summary"
    );
    for (id, staff) in [
        ("in_groups", json!("1.0000")),
        ("supports", json!(1)),
        ("per_support", json!(1)),
        ("per_month", json!("2.0000")),
    ] {
        let path = format!("individual/{id}");
        assert_eq!(w.figure(&w.coord_a, &path).await["value"], staff, "{id}");
        let (st, j) = w.call(&format!("/v1/metrics/{path}"), &w.parent).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some("list.summary_only")),
            "{id} tells a reader of summaries a field outside the summary: {j}"
        );
    }
}

/// The field a count takes once, and both ends of a span, are read through the reader's masks like every other.
#[tokio::test]
async fn once_per_and_spans_read_through_the_readers_masks() {
    let Some(w) = world_on(pack_with(
        "  - { id: per_mode, label: metric.sessions, entity: report_section, measure: count, once_per: occurrence_mode }
  - { id: sent_back, label: metric.sessions, entity: report_section, measure: average, of: after_deadline }
  - { id: sent_back_from, label: metric.sessions, entity: report_section, measure: average, of: before_deadline }
",
    ))
    .await
    else {
        return;
    };
    for _ in 0..3 {
        w.section(None).await;
    }
    w.db.exec("UPDATE report_sections SET returned_at = due_at + interval '6 hours';")
        .await;
    for (id, staff, parent, what) in [
        // one mode for staff; for the parent each section counts for itself
        ("per_mode", json!(1), json!(3), "how many modes there are"),
        (
            "sent_back",
            json!("6.00"),
            J::Null,
            "when a section was sent back",
        ),
        (
            "sent_back_from",
            json!("-6.00"),
            J::Null,
            "when a section was sent back",
        ),
    ] {
        let path = format!("report_section/{id}");
        assert_eq!(w.figure(&w.coord_a, &path).await["value"], staff, "{id}");
        assert_eq!(
            w.figure(&w.parent, &path).await["value"],
            parent,
            "{id} tells a parent {what}, hidden from them"
        );
    }
}

/// A pack whose measure does not fit its table stops the host at start.
#[tokio::test]
async fn a_measure_that_does_not_fit_stops_start_up() {
    let Some(w) = world().await else { return };
    w.s.kernel
        .check_metrics()
        .expect("the pack's measures check");
    let head = "id: misfit, label: metric.sessions, entity: occurrence";
    for part in [
        "measure: count, time: title",
        "measure: count, by: [title]",
        "measure: count, once_per: title",
        "measure: distinct, of: title",
        "measure: sum, of: title",
        "measure: sum, of: nope",
        "measure: count, filter: { field: title, op: eq, value: x }",
        "measure: count, filter: { field: status, op: eq, value: someday }",
    ] {
        let Some(w) = world_on(pack_with(&format!("  - {{ {head}, {part} }}\n"))).await else {
            return;
        };
        let e = w.s.kernel.check_metrics();
        assert!(
            e.as_ref()
                .is_err_and(|e| e.to_string().contains("metric misfit")),
            "the host starts with a measure that does not fit its table ({part}): {e:?}"
        );
    }
}

/// A request that reads nothing gets the figure of no record: zero for a count or a sum, nothing for a share.
#[tokio::test]
async fn no_record_is_zero_and_no_share() {
    let Some(w) = world().await else { return };
    w.sessions().await;
    for (id, value, part) in [
        ("sessions", json!(0), J::Null),
        ("hours_done", json!("0.00"), J::Null),
        ("session_length", J::Null, J::Null),
        ("sessions_held_share", J::Null, json!(0)),
    ] {
        let j = w
            .figure(&w.manager, &format!("occurrence/{id}?f.site_id="))
            .await;
        assert_eq!(
            (&j["value"], &j["part"]),
            (&value, &part),
            "{id} of no record: {j}"
        );
    }
}

/// With the module of its entity off, an agency has neither the figure nor the catalogue.
#[tokio::test]
async fn a_module_that_is_off_has_no_measures() {
    let Some(w) = world().await else { return };
    let (st, on) = w.call("/v1/records/occurrence/count", &w.manager).await;
    assert_eq!(st, StatusCode::OK, "{on}");
    w.db.exec(&format!(
        "INSERT INTO config_values (tenant_id, id, key, value) VALUES ('{}', '{}', 'modules.enabled', '[]'::jsonb);",
        w.tenant.0,
        Uuid::new_v4(),
    ))
    .await;
    let list = w.call("/v1/records/occurrence/count", &w.manager).await;
    assert_ne!(list.0, StatusCode::OK, "{}", list.1);
    for path in ["occurrence", "occurrence/sessions"] {
        let (st, j) = w.call(&format!("/v1/metrics/{path}"), &w.manager).await;
        assert_eq!(
            (st, &j["code"]),
            (list.0, &list.1["code"]),
            "a measure of a module that is off is served ({path}): {j}"
        );
    }
    // the kernel refuses by itself, before any route does
    let ctx = RequestCtx::user(w.tenant, w.manager_id);
    let r = w.s.kernel.metrics(&ctx, "occurrences").await;
    assert!(
        r.is_err(),
        "the kernel lists the measures of a module that is off: {} of them",
        r.unwrap().len()
    );
}

/// The whole catalogue is what each entity's own list answers, entity by entity and in the pack's order, for each
/// reader: nothing of an entity they may not see, nothing of a module that is off.
#[tokio::test]
async fn the_whole_catalogue_is_each_entitys_own_list() {
    let of_pack = "label: metric.sessions, entity: occurrence, measure: count";
    let Some(w) = world_on(pack_with(&format!(
        "  - {{ id: packs_goal, {of_pack}, goal: {{ value: 30, better: more }} }}\n"
    )))
    .await
    else {
        return;
    };
    let goal = json!({ "value": 40.0, "warn": 30.0, "better": "more" });
    let mine = own(json!({ "goal": { "value": 2.0, "better": "less" } }));
    let set = json!({ "metrics.goals": { "sessions": goal }, "metrics.own": [mine] });
    let (st, j) = w.set(&w.admin, 0, set).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let mut entities: Vec<&str> = vec![];
    for d in &w.s.manifest.metrics {
        if !entities.contains(&d.entity.as_str()) {
            entities.push(&d.entity);
        }
    }
    let mut seen: Vec<Vec<String>> = vec![];
    for tok in [&w.admin, &w.manager, &w.coord_a, &w.parent, &w.outsider] {
        let (st, all) = w.call("/v1/metrics?locale=fr", tok).await;
        assert_eq!(st, StatusCode::OK, "{all}");
        let all = all["items"].as_array().unwrap().clone();
        for e in &entities {
            let alone = w.figure(tok, &format!("{e}?locale=fr")).await;
            let here = all.iter().filter(|m| m["entity"] == **e);
            assert!(
                here.clone().count() == 0 || alone["items"] != json!([]),
                "A MEASURE OF RECORDS THEY MAY NOT SEE: {e}"
            );
            let here: Vec<J> = here
                .map(|m| {
                    let mut m = m.clone();
                    let own_goal = m["id"] == "sessions";
                    let fields = m.as_object_mut().unwrap();
                    fields.remove("entity");
                    assert_eq!(
                        fields.remove("goal_own"),
                        Some(json!(own_goal)),
                        "WHOSE GOAL"
                    );
                    m
                })
                .collect();
            assert_eq!(json!(here), alone["items"], "NOT THE LIST OF {e}");
        }
        seen.push(
            all.iter()
                .map(|m| m["id"].as_str().unwrap().into())
                .collect(),
        );
    }
    // which of them each reader has is held above, entity by entity: here only their order
    let read = w.s.manifest.metrics.iter().map(|d| d.id.clone());
    let mut every: Vec<String> = read.filter(|id| seen[1].contains(id)).collect();
    every.push("own_missed".into());
    assert_eq!(seen[1], every, "the pack's order, then the agency's own");
    assert!(
        !seen[3].is_empty(),
        "a parent reads their children's sessions"
    );
    // whoever has no record may still be offered a measure of records anybody may have, their own seats for one: it counts none
    for d in &w.s.manifest.metrics {
        if !seen[4].contains(&d.id) {
            continue;
        }
        assert_ne!(d.entity, "occurrence", "OF NO SESSION AT ALL: {}", d.id);
        let j = w
            .figure(&w.outsider, &format!("{}/{}", d.entity, d.id))
            .await;
        assert!(
            j["value"].is_null() || j["value"] == 0,
            "A FIGURE OF NO RECORD AT ALL: {j}"
        );
    }
    assert!(
        !seen[4].contains(&"own_missed".to_string()),
        "the agency's own measure of sessions"
    );
    // another agency reads neither the goal nor the measure
    let (_, j) = w.call("/v1/metrics", &w.other_manager).await;
    let theirs = j["items"].as_array().unwrap();
    assert!(
        theirs
            .iter()
            .all(|m| m["goal_own"] == false && m["own"] == false),
        "{j}"
    );
    w.db.exec(&format!(
        "INSERT INTO config_values (tenant_id, id, key, value) VALUES ('{}', '{}', 'modules.enabled', '[]'::jsonb);",
        w.tenant.0,
        Uuid::new_v4(),
    ))
    .await;
    let (st, j) = w.call("/v1/metrics", &w.manager).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let left = j["items"].as_array().unwrap();
    assert!(
        left.iter().all(|m| m["entity"] != "occurrence"),
        "OF A MODULE THAT IS OFF: {j}"
    );
}

fn own(over: J) -> J {
    let mut d = json!({ "id": "own_missed", "labels": { "en": "Missed", "fr": "Manquées" }, "entity": "occurrence",
        "measure": "count", "filter": { "field": "status", "op": "eq", "value": "missed" }, "by": ["site_id"] });
    for (k, v) in over.as_object().unwrap() {
        d[k] = v.clone();
    }
    d
}

/// Two agencies add different measures: each reads its own beside the pack's, under each reader's own view, and never
/// the other's.
#[tokio::test]
async fn an_agency_adds_its_own_measures() {
    let Some(w) = world().await else { return };
    w.sessions().await;
    let median = json!({ "id": "own_median", "labels": { "en": "Usual length" }, "entity": "occurrence",
        "measure": "median", "of": "duration_minutes" });
    for (tok, set) in [
        (&w.admin, json!([own(json!({}))])),
        (&w.other_admin, json!([median])),
    ] {
        let (st, j) = w.set_own(tok, 0, set).await;
        assert_eq!(st, StatusCode::OK, "{j}");
    }
    assert_eq!(
        w.by_site(&w.manager, "own_missed").await,
        (json!(1), json!(1), J::Null)
    );
    assert_eq!(
        w.by_site(&w.remote, "own_missed").await.0,
        json!(0),
        "an agency's own measure counts a session its reader may not see"
    );
    assert_eq!(
        w.figure(&w.other_manager, "occurrence/own_median").await["value"],
        J::Null
    );
    for (tok, id) in [(&w.manager, "own_median"), (&w.other_manager, "own_missed")] {
        let (st, j) = w.call(&format!("/v1/metrics/occurrence/{id}"), tok).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some("metric.unknown")),
            "{j}"
        );
    }
    let j = w.figure(&w.manager, "occurrence?locale=fr-CA").await;
    let last = j["items"].as_array().unwrap().last().unwrap();
    assert_eq!(
        (&last["id"], &last["label"], &last["own"]),
        (&json!("own_missed"), &json!("Manquées"), &json!(true)),
        "{j}"
    );
    assert_eq!(j["items"][0]["own"], json!(false));
    // what the settings form offers to measure
    let (_, meta) = w.call("/v1/meta/occurrence", &w.manager).await;
    assert_eq!(
        meta["list"]["measure"][1],
        json!({ "name": "duration_hours", "label": meta["list"]["measure"][1]["label"], "unit": "hours" })
    );
}

/// An own measure reads only what its entity's list offers and never takes a pack measure's id; a refused set
/// changes nothing.
#[tokio::test]
async fn an_agencys_own_measure_must_fit() {
    let Some(w) = world().await else { return };
    w.sessions().await;
    let many: Vec<J> = (0..51)
        .map(|i| own(json!({ "id": format!("own_{i}") })))
        .collect();
    let hidden = json!({ "field": "no_such_field", "op": "eq", "value": "x" });
    for (set, code, at) in [
        (
            json!([own(json!({ "id": "sessions" }))]),
            "metric.invalid",
            "id",
        ),
        (
            json!([own(json!({ "entity": "nope" }))]),
            "metric.invalid",
            "entity",
        ),
        (
            json!([own(json!({ "measure": "sum", "of": "budget_other" }))]),
            "metric.invalid",
            "of",
        ),
        (
            json!([own(json!({ "by": ["title"] }))]),
            "metric.invalid",
            "by",
        ),
        (
            json!([own(
                json!({ "goal": { "value": 5, "warn": 9, "better": "more" } })
            )]),
            "metric.invalid",
            "goal",
        ),
        (
            json!([own(json!({ "filter": hidden }))]),
            "list.not_filterable",
            "",
        ),
        (
            // one character over the declared limit of a screen's label
            json!([own(json!({ "labels": { "en": "x".repeat(121) } }))]),
            "metric.invalid",
            "labels",
        ),
        (
            json!([own(json!({ "labels": { "fr": "Manquées" } }))]),
            "config.bad_value",
            "",
        ),
        (
            json!([own(json!({})), own(json!({}))]),
            "config.bad_value",
            "",
        ),
        (json!(many), "config.bad_value", ""),
    ] {
        let (st, j) = w.set_own(&w.admin, 0, set.clone()).await;
        let text = j.to_string();
        assert!(
            st == StatusCode::UNPROCESSABLE_ENTITY && text.contains(&format!("\"{code}\"")),
            "an own measure that does not fit is stored ({code} {at}): {st} {j}"
        );
        assert!(
            at.is_empty() || text.contains(&format!("\"at\":\"{at}\"")),
            "{at}: {j}"
        );
    }
    let j = w.figure(&w.manager, "occurrence").await;
    assert_eq!(j["items"].as_array().unwrap().len(), 8);
    // one stored by an older build, whose id the pack has taken since: left out, the pack's answers
    w.db.exec(&format!(
        "INSERT INTO config_values (tenant_id, id, key, value) VALUES ('{}', '{}', 'metrics.own', '{}'::jsonb);",
        w.tenant.0,
        Uuid::new_v4(),
        json!([own(json!({ "id": "sessions" })), own(json!({}))]),
    ))
    .await;
    let j = w.figure(&w.manager, "occurrence").await;
    assert_eq!(
        j["items"].as_array().unwrap().len(),
        9,
        "an own measure that no longer fits is offered: {j}"
    );
    assert_eq!(
        w.figure(&w.manager, "occurrence/sessions").await["value"],
        json!(8)
    );
}

/// A ratio divides one sum by the other, over the records its reader may see: a provider with ten places weighs ten
/// times one with a single place.
#[tokio::test]
async fn a_ratio_divides_the_sums_its_reader_sees() {
    let Some(w) = world().await else { return };
    for (site, slots, left, status) in [
        (w.site_a, 10, 4, "active"),
        (w.site_a, 1, 1, "active"),
        (w.site_b, 1, 0, "active"),
        (w.site_b, 8, 0, "archived"),
    ] {
        w.db.exec(&format!(
            "INSERT INTO capacities (tenant_id, id, site_id, party_id, slots, remaining, status) \
             VALUES ('{}', '{}', '{site}', '{}', {slots}, {left}, '{status}');",
            w.tenant.0,
            Uuid::new_v4(),
            Uuid::new_v4(),
        ))
        .await;
    }
    let path = "capacity/capacity_used?by=site_id";
    let figure = |j: &J| (j["value"].clone(), j["part"].clone(), j["whole"].clone());
    let j = w.figure(&w.manager, path).await;
    assert_eq!(
        figure(&j),
        (json!("0.5833"), json!(7), json!(12)),
        "A RATIO OF SUMS: {j}"
    );
    let south = &j["by"]["site_id"][w.site_b.to_string()];
    assert_eq!(figure(south), (json!("1.0000"), json!(1), json!(1)), "{j}");
    let j = w.figure(&w.coord_a, path).await;
    assert_eq!(
        figure(&j),
        (json!("0.5455"), json!(6), json!(11)),
        "a coordinator's ratio counts places of a site they do not see: {j}"
    );
    let j = w.figure(&w.other_manager, path).await;
    assert_eq!(figure(&j), (J::Null, json!(0), json!(0)), "{j}");
    let j = w.figure(&w.manager, "capacity").await;
    assert_eq!(j["items"][0]["unit"], J::Null, "a ratio has no unit: {j}");
    // The places taken are a whole number, like the two they are the difference of.
    let taken = json!([own(
        json!({ "id": "taken", "entity": "capacity", "measure": "sum", "of": "places_taken",
        "filter": { "field": "status", "op": "eq", "value": "active" } })
    )]);
    let (st, j) = w.set_own(&w.admin, 0, taken).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let sum = w.figure(&w.manager, "capacity/taken").await;
    assert_eq!(sum["value"], json!(7), "A SUM OF WHOLE NUMBERS: {sum}");
    let none = w
        .figure(
            &w.manager,
            "capacity/taken?f.site_id=00000000-0000-0000-0000-000000000001",
        )
        .await;
    assert_eq!(none["value"], json!(0), "{none}");
    // Sums past an integer's reach: the ratio is still exact, and says no part it cannot write.
    w.db.exec(
        "UPDATE capacities SET slots = 9000000000000000000, remaining = 0 WHERE status = 'active';",
    )
    .await;
    let j = w.figure(&w.manager, "capacity/capacity_used").await;
    assert_eq!(
        figure(&j),
        (json!("1.0000"), J::Null, J::Null),
        "PAST AN INTEGER: {j}"
    );
}

/// A record missing one of the two numbers adds to neither sum, and a number hidden from the reader is missing.
#[tokio::test]
async fn a_ratio_leaves_out_half_a_record() {
    let Some(w) = world_on(pack_with(
        "  - { id: rated, label: metric.sessions, entity: report_section, measure: ratio, of: rating_overall, over: rating_attention }
  - { id: turned, label: metric.sessions, entity: report_section, measure: ratio, of: rating_attention, over: rating_overall }
",
    ))
    .await
    else {
        return;
    };
    for r in [Some(4), Some(5), None] {
        w.section(r).await;
    }
    w.db.exec(
        "UPDATE report_sections SET rating_attention = CASE WHEN rating_overall = 4 THEN 2 WHEN rating_overall IS NULL \
         THEN 3 END;",
    )
    .await;
    // A parent reads the attention and not the overall rating: neither way round tells the hidden sum.
    let hidden = json!([null, 0, 0]);
    for (id, staff) in [
        ("rated", json!(["2.0000", 4, 2])),
        ("turned", json!(["0.5000", 2, 4])),
    ] {
        for (tok, want, what) in [
            (&w.coord_a, &staff, "HALF A RECORD"),
            (&w.parent, &hidden, "A HIDDEN SIDE IS TOLD"),
        ] {
            let j = w.figure(tok, &format!("report_section/{id}")).await;
            let got = json!([j["value"], j["part"], j["whole"]]);
            assert_eq!(&got, want, "{what} ({id}): {j}");
        }
    }
}

/// An agency says what a figure should reach: a pack's measure by its id in `metrics.goals`, its own in the measure
/// itself. It is served beside the definition, to that agency only; a goal of nothing, or one its own warning
/// contradicts, is refused.
#[tokio::test]
async fn an_agency_sets_the_goals_of_its_figures() {
    let measure = "label: metric.sessions, entity: occurrence, measure: count";
    let Some(w) = world_on(pack_with(&format!(
        "  - {{ id: packs_own, {measure}, goal: {{ value: 30, better: more }} }}
  - {{ id: packs_first, {measure}, goal: {{ value: 40, better: less }} }}
"
    )))
    .await
    else {
        return;
    };
    let goal = |value: f64, warn: f64, better: &str| json!({ "value": value, "warn": warn, "better": better });
    let more = goal(0.9, 0.7, "more");
    for (set, code) in [
        (json!({ "nope": more }), "metric.unknown"),
        (
            json!({ "sessions": goal(0.7, 0.9, "more") }),
            "config.bad_value",
        ),
        (
            json!({ "sessions": goal(5.0, 3.0, "less") }),
            "config.bad_value",
        ),
        (
            json!({ "sessions": goal(-1.0, -2.0, "more") }),
            "config.bad_value",
        ),
        (json!({ "sessions": { "value": 5 } }), "config.bad_value"),
    ] {
        let (st, j) = w.set(&w.admin, 0, json!({ "metrics.goals": set })).await;
        assert!(
            st == StatusCode::UNPROCESSABLE_ENTITY
                && j.to_string().contains(&format!("\"{code}\"")),
            "A GOAL THAT MAKES NO SENSE is stored ({code}): {st} {j}"
        );
    }
    let mine = goal(2.0, 5.0, "less");
    let (st, j) = w
        .set(
            &w.admin,
            0,
            json!({ "metrics.goals": { "sessions_held_share": more, "packs_first": more }, "metrics.own": [own(json!({ "goal": mine }))] }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let packs =
        |value: f64, better: &str| json!({ "value": value, "warn": null, "better": better });
    for (tok, held, first, missed) in [
        (&w.manager, more.clone(), more, mine),
        (&w.other_manager, J::Null, packs(40.0, "less"), J::Null),
    ] {
        let j = w.figure(tok, "occurrence").await;
        let of = |id: &str| {
            let mut all = j["items"].as_array().unwrap().iter();
            all.find(|d| d["id"] == id)
                .map_or(J::Null, |d| d["goal"].clone())
        };
        assert_eq!(of("sessions_held_share"), held, "THE GOAL OF A FIGURE: {j}");
        assert_eq!(of("packs_first"), first, "OVER THE PACK'S GOAL: {j}");
        assert_eq!(
            of("packs_own"),
            packs(30.0, "more"),
            "GIVEN BY THE PACK: {j}"
        );
        assert_eq!(of("own_missed"), missed, "{j}");
        assert_eq!(of("sessions"), J::Null, "{j}");
    }
}

/// Who left before the end of their engagement, who holds which role, and sessions by activity: each equals a hand count
/// of what its reader may see.
#[tokio::test]
async fn leavers_members_and_activities_are_counted_by_hand() {
    let Some(w) = world().await else { return };
    let (t, a, b) = (w.tenant.0, w.site_a, w.site_b);
    let id = Uuid::new_v4;
    // Left on 1 June: for (start, months, agreed end), whether it was before the end.
    for (site, left, start, months, agreed, early) in [
        (a, "'2026-06-01'", "'2026-01-10'", "6", "NULL", true),
        (a, "'2026-06-01'", "'2025-12-01'", "6", "NULL", false),
        (
            a,
            "'2026-06-01'",
            "'2026-01-10'",
            "6",
            "'2026-05-01'",
            false,
        ),
        (a, "'2026-06-01'", "NULL", "NULL", "'2026-06-02'", true),
        (a, "'2026-06-01'", "NULL", "6", "NULL", false),
        (a, "NULL", "'2026-01-10'", "6", "NULL", false),
        (b, "'2026-06-01'", "'2026-01-10'", "12", "NULL", true),
    ] {
        let who = id();
        w.db.exec(&format!(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, status, exited_on,
               entered_on, engagement_starts_on, engagement_months, engagement_custom_end_on)
             VALUES ('{t}', '{who}', '{site}', 'Ann', 'Doe', 'tutor', 'archived', {left}, '2025-09-01', {start}, {months},
               {agreed})"
        ))
        .await;
        let is = format!("SELECT count(*) FROM individuals WHERE id = '{who}' AND left_early");
        let is: i64 = w.db.scalar(&is).await;
        assert_eq!(
            is == 1,
            early,
            "LEFT EARLY: {left} {start} {months} {agreed}"
        );
    }
    let (club, trip) = (id(), id());
    for (site, activity) in [
        (a, format!("'{club}'")),
        (a, format!("'{club}'")),
        (a, "NULL".into()),
        (b, format!("'{trip}'")),
    ] {
        w.db.exec(&format!(
            "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, kind, status, delivery_mode,
               title, starts_at, ends_at, activity_id)
             VALUES ('{t}', '{}', '{site}', '{}', '{}', 'meeting', 'done', 'in_person', 'Visit', now(),
               now() + interval '1 hour', {activity})",
            id(),
            id(),
            id()
        ))
        .await;
    }
    for (who, tok, left, clubs, trips) in [
        ("manager", &w.manager, 3, json!(2), json!(1)),
        ("North coordinator", &w.coord_a, 2, json!(2), J::Null),
        ("other agency", &w.other_manager, 0, J::Null, J::Null),
    ] {
        let j = w.figure(tok, "individual/left_early").await;
        assert_eq!(j["value"], json!(left), "LEAVERS as {who}: {j}");
        let j = w.figure(tok, "occurrence/sessions?by=activity_id").await;
        let at = |x: Uuid| j["by"]["activity_id"][x.to_string()]["value"].clone();
        assert_eq!(
            (at(club), at(trip)),
            (clubs, trips),
            "BY ACTIVITY as {who}: {j}"
        );
    }
    // Two coordinators; one of them holds the role twice, then loses both.
    let of = |tok: String| {
        let w = &w;
        async move {
            let j = w.figure(&tok, "membership/members?by=role").await;
            j["by"]["role"]["coordinator"]["value"].clone()
        }
    };
    let twice = id();
    for site in [a, b] {
        w.db.bootstrap_member(w.tenant, ActorId(twice), site, "coordinator", &[site])
            .await;
    }
    assert_eq!(of(w.manager.clone()).await, json!(3), "EACH PERSON ONCE");
    w.db.exec(&format!(
        "UPDATE memberships SET ends_at = now() WHERE tenant_id = '{t}' AND actor_id = '{twice}'"
    ))
    .await;
    assert_eq!(of(w.manager.clone()).await, json!(2), "A ROLE THAT ENDED");
    // Coordinators by their records (kind, status): a closed staff record takes the role away, another kind's does not.
    for (records, n) in [
        (&[("staff", "active")][..], 3),
        (&[("staff", "archived")], 3),
        (&[("staff", "suspended")], 3),
        (&[("tutor", "archived"), ("staff", "active")], 4),
        (&[("tutor", "archived")], 5),
    ] {
        let who = id();
        w.db.bootstrap_member(w.tenant, ActorId(who), a, "coordinator", &[a])
            .await;
        for (kind, status) in records {
            w.db.exec(&format!(
                "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, status, actor_id)
                 VALUES ('{t}', '{}', '{a}', 'Zoe', 'Roe', '{kind}', '{status}', '{who}')",
                id()
            ))
            .await;
        }
        let got = of(w.manager.clone()).await;
        assert_eq!(got, json!(n), "A CLOSED STAFF RECORD: {records:?}");
    }
    w.db.bootstrap_member(w.tenant, ActorId(id()), a, "tutor", &[])
        .await;
    let j = w.figure(&w.manager, "membership/members?by=role").await;
    assert_eq!(j["by"]["role"]["tutor"], J::Null, "ONLY THE TEAM: {j}");
}

/// How long tutors waited for their first pair: their earliest one, whatever became of it, from the day they joined; who
/// still waits is left out, and what a reader may not see is no wait of 0 days.
#[tokio::test]
async fn a_wait_ends_with_the_first_pair_its_reader_sees() {
    let Some(w) = world().await else { return };
    let (t, a, b) = (w.tenant.0, w.site_a, w.site_b);
    let id = Uuid::new_v4;
    // The day they joined, their pairs (site, start, state), the days waited.
    let people = [
        // The first of two, though it ended: 10 days. The other one alone would read 40.
        (
            "'2026-01-01'",
            "active",
            vec![(a, "2026-02-10", "active"), (a, "2026-01-11", "ended")],
            Some(10),
        ),
        // Paired before the day their record says they joined: no negative wait.
        (
            "'2026-03-01'",
            "active",
            vec![(a, "2026-02-01", "paused")],
            Some(0),
        ),
        // At a site the coordinator of North does not see: 20 days.
        (
            "'2026-01-01'",
            "active",
            vec![(b, "2026-01-21", "active")],
            Some(20),
        ),
        ("'2026-01-01'", "active", vec![], None),
        ("NULL", "active", vec![(a, "2026-01-21", "active")], None),
        // Gone since: not of the active tutors.
        (
            "'2026-01-01'",
            "archived",
            vec![(a, "2026-04-11", "ended")],
            Some(100),
        ),
    ];
    for (n, (joined, status, pairs, waited)) in people.iter().enumerate() {
        let (row, who) = (id(), id());
        w.db.exec(&format!(
            "INSERT INTO individuals (tenant_id, id, site_id, actor_id, first_name, last_name, kind, status, entered_on)
             VALUES ('{t}', '{row}', '{a}', '{who}', 'Ann', 'Doe', 'tutor', '{status}', {joined})"
        ))
        .await;
        for (site, start, state) in pairs {
            w.db.exec(&format!(
                "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, delivery_mode, provider_id,
                   beneficiary_id, starts_on, status)
                 VALUES ('{t}', '{}', '{site}', 'Pair', '{}', 'in_person', '{who}', '{}', '{start}', '{state}')",
                id(),
                id(),
                id()
            ))
            .await;
        }
        let (st, j) = w
            .call(&format!("/v1/records/individual/{row}"), &w.manager)
            .await;
        assert_eq!(st, StatusCode::OK, "{j}");
        assert_eq!(j["days_to_pair"], json!(waited), "DAYS WAITED, person {n}");
    }
    let path = "individual/first_pair_days";
    for (who, tok, want, whole) in [
        // 10, 0 and 20
        ("manager", &w.manager, json!("10.00"), 3),
        // 10 and 0
        ("North coordinator", &w.coord_a, json!("5.00"), 2),
        ("other agency", &w.other_manager, J::Null, 0),
    ] {
        let j = w.figure(tok, path).await;
        assert_eq!(
            (&j["value"], j["whole"].as_i64()),
            (&want, Some(whole)),
            "THE WAIT as {who}: {j}"
        );
    }
    // With pairs off nobody has a first one: no wait is known, where 0 would say that nobody waits.
    w.db.exec(&format!(
        "INSERT INTO config_values (tenant_id, id, key, value)
         VALUES ('{t}', '{}', 'modules.enabled', '[]'::jsonb)",
        id()
    ))
    .await;
    let j = w.figure(&w.manager, path).await;
    assert_eq!(
        (&j["value"], j["whole"].as_i64()),
        (&J::Null, Some(0)),
        "A WAIT NOBODY SHOWS: {j}"
    );
}
