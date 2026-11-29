//! Reports (docs/planning-module.md step 13) over HTTP on a real database: a section per participant of an
//! occurrence's report, score rows per beneficiary (a child table), validation and correction, section reminders
//! and the daily site staff report through the automations, and the hand-listed scope probes of who may read or
//! correct a section, per role and org unit. Every refusal is asserted after the positive case on the same data
//! (GQ1).
#![cfg(feature = "testkit")]

use std::collections::BTreeMap;
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use chrono::{DateTime, Utc};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Cause, Clock, Record, Records, RequestCtx, TenantId, Uuid, Value};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

struct W {
    s: Shared,
    db: TestDb,
    tenant: TenantId,
    site_a: Uuid,
    site_b: Uuid,
    tok: BTreeMap<&'static str, String>,
    id: BTreeMap<&'static str, Uuid>,
}

fn at(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

fn uuid(j: &J) -> Uuid {
    Uuid::parse_str(j.as_str().unwrap_or_else(|| panic!("not a uuid: {j}"))).unwrap()
}

fn code(j: &J) -> &str {
    j["code"].as_str().unwrap_or("")
}

/// The people of the world: (key, membership unit, role, scope). `tutor`, `tutor2` and `coord_a` are at site A;
/// `tutor_b` at site B; the manager and the test admin over the network.
const PEOPLE: [&str; 11] = [
    "manager", "coord_a", "referent", "tutor", "tutor2", "tutor_b", "parent", "child", "child2",
    "admin", "other",
];

/// The tutoring pack without the occurrence's overlap rule (step 4): these tests are about reports, and their
/// sessions book one tutor and child several times at once. The rule is tested in `conflicts.rs`.
fn without_conflicts() -> &'static manifest::Manifest {
    let src = manifest::tutoring_sources();
    let occ = "packs/tutoring/blueprints/occurrence.yaml";
    let block = "conflicts:\n  starts: starts_at\n  ends: ends_at\n  over: [classroom_id, provider_id, beneficiary_id]\n  ignore_states: [cancelled, archived]\n  refused: occurrence.conflict\n  group: parent_id\n  group_shares: [classroom_id]\n";
    let patched: Vec<(&str, String)> = src
        .files
        .iter()
        .map(|(p, t)| {
            assert!(
                *p != occ || t.contains(block),
                "{occ} has no conflicts block"
            );
            (
                *p,
                if *p == occ {
                    t.replacen(block, "", 1)
                } else {
                    t.to_string()
                },
            )
        })
        .collect();
    let m = manifest::Manifest::from_sources(&manifest::Sources {
        files: patched.iter().map(|(p, t)| (*p, t.as_str())).collect(),
    })
    .expect("patched pack");
    Box::leak(Box::new(m))
}

async fn world() -> Option<W> {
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
    let id: BTreeMap<&'static str, Uuid> = PEOPLE.iter().map(|k| (*k, Uuid::new_v4())).collect();
    let members: [(&str, Uuid, &str, Vec<Uuid>); 11] = [
        ("manager", net, "manager", vec![]),
        ("coord_a", site_a, "coordinator", vec![site_a]),
        ("referent", site_a, "referent", vec![]),
        ("tutor", site_a, "tutor", vec![]),
        ("tutor2", site_a, "tutor", vec![]),
        ("tutor_b", site_b, "tutor", vec![]),
        ("parent", site_a, "parent", vec![]),
        ("child", site_a, "learner", vec![]),
        ("child2", site_a, "learner", vec![]),
        ("admin", net, "coordinator", vec![net]),
        ("admin", net, "test_admin", vec![]),
    ];
    for (who, unit, role, scope) in &members {
        db.bootstrap_member(tenant, ActorId(id[who]), *unit, role, scope)
            .await;
    }
    db.exec(&format!(
        "UPDATE memberships SET children = '[\"{}\"]' WHERE tenant_id = '{}' AND actor_id = '{}'",
        id["child"], tenant.0, id["parent"]
    ))
    .await;
    let other_tenant = TenantId(Uuid::new_v4());
    db.add_tenant(other_tenant, true).await;
    let other_site = Uuid::new_v4();
    db.add_org(other_tenant, &[(other_site, None)]).await;
    db.bootstrap_member(
        other_tenant,
        ActorId(id["other"]),
        other_site,
        "manager",
        &[],
    )
    .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let man = without_conflicts();
    let s = Arc::new(AppState {
        // Reports, not the edge: rate keys at their widest (the P7 probe previews many writes per actor).
        kernel: Arc::new(
            server::edge::widest_rates(man)
                .into_iter()
                .fold(db.kernel_on(clock.clone(), man), |k, (key, v)| {
                    k.with_platform_setting(key, v).unwrap()
                }),
        ),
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
        let t = if who == "other" { other_tenant } else { tenant };
        tok.insert(who, s.auth.issue(t, ActorId(id[who]), 3600).unwrap());
    }
    Some(W {
        s,
        db,
        tenant,
        site_a,
        site_b,
        tok,
        id,
    })
}

impl W {
    fn ctx(&self, who: &str) -> RequestCtx {
        RequestCtx::user(self.tenant, ActorId(self.id[who]))
    }

    async fn call(&self, method: &str, path: &str, who: &str, body: Option<J>) -> (StatusCode, J) {
        let b = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {}", self.tok[who]));
        let req = match body {
            Some(j) => b
                .header("content-type", "application/json")
                .body(Body::from(j.to_string()))
                .unwrap(),
            None => b.body(Body::empty()).unwrap(),
        };
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    async fn ok(&self, method: &str, path: &str, who: &str, body: Option<J>) -> J {
        let (st, j) = self.call(method, path, who, body).await;
        assert!(st.is_success(), "{who} {method} {path}: {st} {j}");
        j
    }

    async fn clock(&self, t: DateTime<Utc>) {
        self.ok("POST", "/test/clock", "admin", Some(json!({ "set": t })))
            .await;
    }

    async fn run_timers(&self) -> J {
        let j = self.ok("POST", "/test/timers/run", "admin", None).await;
        assert_eq!(
            (&j["jobs"]["dead"], &j["jobs"]["retried"]),
            (&json!(0), &json!(0)),
            "job failures: {j}"
        );
        j
    }

    /// Captured messages of a template: (recipient, params).
    async fn sent(&self, template: &str) -> Vec<(Uuid, J)> {
        let j = self.ok("GET", "/test/messages", "admin", None).await;
        j["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["template"] == template)
            .map(|m| (uuid(&m["to"]), m["params"].clone()))
            .collect()
    }

    /// An occurrence at `site` delivered by `provider` for `beneficiary`, with one participation per
    /// (party, role), and its draft report, written through the kernel as the people who write them (the
    /// coordinator plans, the derivation's timer principal drafts the report, as on entering `done`).
    async fn session(
        &self,
        site: Uuid,
        provider: &str,
        beneficiary: &str,
        parts: &[(&str, &str)],
        ends_at: &str,
    ) -> (Uuid, Uuid) {
        let planner = self.ctx("admin");
        let ends = at(ends_at);
        let occ = self
            .s
            .kernel
            .create(
                &planner,
                "occurrences",
                Record::from([
                    ("site_id".into(), Value::Uuid(site)),
                    ("provider_id".into(), Value::Uuid(self.id[provider])),
                    ("beneficiary_id".into(), Value::Uuid(self.id[beneficiary])),
                    ("title".into(), Value::Text("Maths".into())),
                    (
                        "starts_at".into(),
                        Value::Time(ends - chrono::TimeDelta::hours(1)),
                    ),
                    ("ends_at".into(), Value::Time(ends)),
                    ("time_zone".into(), Value::Text("Europe/Paris".into())),
                ]),
            )
            .await
            .expect("occurrence");
        let occ = match occ["id"] {
            Value::Uuid(u) => u,
            _ => unreachable!(),
        };
        for (who, role) in parts {
            self.part(occ, site, who, role).await;
        }
        let timer = RequestCtx::system(self.tenant, Cause::Timer);
        let rep = self
            .s
            .kernel
            .create(
                &timer,
                "reports",
                Record::from([
                    ("occurrence_id".into(), Value::Uuid(occ)),
                    ("site_id".into(), Value::Uuid(site)),
                    ("author_id".into(), Value::Uuid(self.id[provider])),
                    ("beneficiary_id".into(), Value::Uuid(self.id[beneficiary])),
                ]),
            )
            .await
            .expect("report");
        let rep = match rep["id"] {
            Value::Uuid(u) => u,
            _ => unreachable!(),
        };
        (occ, rep)
    }

    async fn part(&self, occ: Uuid, site: Uuid, who: &str, role: &str) -> Uuid {
        let r = self
            .s
            .kernel
            .create(
                &self.ctx("admin"),
                "participations",
                Record::from([
                    ("occurrence_id".into(), Value::Uuid(occ)),
                    ("site_id".into(), Value::Uuid(site)),
                    ("party_id".into(), Value::Uuid(self.id[who])),
                    ("role".into(), Value::Text(role.into())),
                ]),
            )
            .await
            .expect("participation");
        match r["id"] {
            Value::Uuid(u) => u,
            _ => unreachable!(),
        }
    }

    async fn open(&self, report: Uuid, who: &str) -> (StatusCode, J) {
        self.call("POST", &format!("/v1/reports/{report}/sections"), who, None)
            .await
    }

    /// Sections of a report, as `who` lists them, by author key.
    async fn sections(&self, report: Uuid, who: &str) -> BTreeMap<String, J> {
        let (st, j) = self
            .call(
                "GET",
                &format!("/v1/records/report_section?f.report_id={report}&limit=100"),
                who,
                None,
            )
            .await;
        assert_eq!(st, StatusCode::OK, "{who}: {j}");
        j["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| (self.key_of(uuid(&r["author_id"])), r.clone()))
            .collect()
    }

    async fn scores(&self, section: &J, who: &str) -> Vec<J> {
        let (st, j) = self
            .call(
                "GET",
                &format!(
                    "/v1/records/report_score?f.section_id={}&limit=100",
                    section["id"].as_str().unwrap()
                ),
                who,
                None,
            )
            .await;
        assert_eq!(st, StatusCode::OK, "{who}: {j}");
        j["items"].as_array().unwrap().clone()
    }

    fn key_of(&self, u: Uuid) -> String {
        self.id
            .iter()
            .find(|(_, v)| **v == u)
            .map(|(k, _)| k.to_string())
            .unwrap_or_else(|| u.to_string())
    }

    async fn get(&self, entity: &str, id: &J, who: &str) -> (StatusCode, J) {
        self.call(
            "GET",
            &format!("/v1/records/{entity}/{}", id.as_str().unwrap()),
            who,
            None,
        )
        .await
    }

    async fn patch(&self, entity: &str, id: &J, who: &str, mut body: J) -> (StatusCode, J) {
        let (st, cur) = self.get(entity, id, who).await;
        body["version"] = if st == StatusCode::OK {
            cur["version"].clone()
        } else {
            json!(0)
        };
        self.call(
            "PATCH",
            &format!("/v1/records/{entity}/{}", id.as_str().unwrap()),
            who,
            Some(body),
        )
        .await
    }

    async fn command(&self, id: &J, command: &str, who: &str, inputs: J) -> (StatusCode, J) {
        self.call(
            "POST",
            &format!(
                "/v1/records/report_section/{}/{command}",
                id.as_str().unwrap()
            ),
            who,
            Some(json!({ "inputs": inputs })),
        )
        .await
    }

    /// Writes a complete section (summary and every score) as its author.
    async fn complete(&self, section: &J, who: &str) {
        let (st, j) = self
            .patch(
                "report_section",
                &section["id"],
                who,
                json!({ "summary": "Fractions", "progress": "on_track" }),
            )
            .await;
        assert_eq!(st, StatusCode::OK, "{j}");
        for s in self.scores(section, who).await {
            let (st, j) = self
                .patch(
                    "report_score",
                    &s["id"],
                    who,
                    json!({ "score": "secure", "attitude": "engaged" }),
                )
                .await;
            assert_eq!(st, StatusCode::OK, "{j}");
        }
    }

    async fn done(self) {
        let W { db, s, .. } = self;
        drop(s);
        db.drop_db().await;
    }
}

/// G13, G19: one section per provider of the occurrence, one score row per beneficiary in each; opening again adds
/// only what is missing (a later roster addition gets its rows); the deadline is the end plus the declared local
/// days in the occurrence's zone (across the autumn change), fixed when a section opens.
#[tokio::test]
async fn sections_per_participant_with_score_rows() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-10-24T17:00:00Z")).await;
    // A group: two providers and two pupils, ending 18:00 Paris (CEST) on Saturday 24 Oct 2026.
    let (occ, rep) = w
        .session(
            w.site_a,
            "tutor",
            "child",
            &[
                ("tutor", "provider"),
                ("tutor2", "provider"),
                ("child", "beneficiary"),
                ("child2", "beneficiary"),
            ],
            "2026-10-24T16:00:00Z",
        )
        .await;
    let (st, j) = w.open(rep, "tutor").await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // The caller gets the sections they may see: a tutor only their own.
    let mine: Vec<String> = j["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| w.key_of(uuid(&r["author_id"])))
        .collect();
    assert_eq!(mine, ["tutor"]);
    let all = w.sections(rep, "coord_a").await;
    assert_eq!(all.keys().collect::<Vec<_>>(), ["tutor", "tutor2"]);
    for (who, s) in &all {
        assert_eq!(
            (s["status"].as_str(), s["role"].as_str()),
            (Some("draft"), Some("provider")),
            "{who}"
        );
        // Two local days after 18:00 CEST on Saturday is 18:00 CET on Monday: 49 hours, not 48.
        assert_eq!(s["due_at"], json!("2026-10-26T17:00:00Z"), "{who}");
        let mut scored: Vec<String> = w
            .scores(s, "coord_a")
            .await
            .iter()
            .map(|r| w.key_of(uuid(&r["beneficiary_id"])))
            .collect();
        scored.sort();
        assert_eq!(scored, ["child", "child2"], "{who}");
    }
    // Opening again adds nothing.
    assert_eq!(w.open(rep, "coord_a").await.0, StatusCode::OK);
    assert_eq!(w.sections(rep, "coord_a").await.len(), 2);
    assert_eq!(w.scores(&all["tutor"], "coord_a").await.len(), 2);

    // A settings change moves no open deadline: the tenant asks for 5 days; a provider added to the roster gets a
    // section due 5 local days after the end, the two open ones keep theirs (their reminders are keyed by them).
    w.s.kernel
        .set_tenant_setting(&w.ctx("admin"), "report.section_due_days", json!(5))
        .await
        .unwrap();
    w.part(occ, w.site_a, "referent", "provider").await;
    w.part(occ, w.site_a, "parent", "guardian").await;
    assert_eq!(w.open(rep, "coord_a").await.0, StatusCode::OK);
    let now = w.sections(rep, "coord_a").await;
    assert_eq!(
        now.keys().collect::<Vec<_>>(),
        ["referent", "tutor", "tutor2"]
    );
    assert_eq!(now["referent"]["due_at"], json!("2026-10-29T17:00:00Z"));
    assert_eq!(now["tutor"]["due_at"], json!("2026-10-26T17:00:00Z"));
    // A role in neither list (a guardian) gets no row.
    assert_eq!(w.scores(&now["referent"], "coord_a").await.len(), 2);
    w.done().await;
}

/// Opening needs the report visible (404 otherwise, as for a report that does not exist) and still a draft; a
/// roster without a section role is refused with its code.
#[tokio::test]
async fn opening_sections_refusals() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-11-02T17:00:00Z")).await;
    let parts = [("tutor", "provider"), ("child", "beneficiary")];
    let (_, rep) = w
        .session(w.site_a, "tutor", "child", &parts, "2026-11-02T16:00:00Z")
        .await;
    for who in ["tutor_b", "parent", "child", "referent", "other"] {
        let (st, j) = w.open(rep, who).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{who}: {j}");
    }
    assert!(
        w.sections(rep, "manager").await.is_empty(),
        "a refused open writes nothing"
    );
    assert_eq!(w.open(rep, "tutor").await.0, StatusCode::OK);
    // A roster with no party in a section role.
    let (_, lonely) = w
        .session(
            w.site_a,
            "tutor",
            "child",
            &[("child", "beneficiary")],
            "2026-11-02T16:00:00Z",
        )
        .await;
    let (st, j) = w.open(lonely, "coord_a").await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::CONFLICT, "report_section.no_participant"),
        "{j}"
    );
    // A signed report takes no new section (positive case above: its draft took one).
    let (_, signed) = w
        .session(w.site_a, "tutor", "child", &parts, "2026-11-02T16:00:00Z")
        .await;
    w.ok("POST", &format!("/v1/reports/{signed}/sign"), "tutor", None)
        .await;
    let (st, j) = w.open(signed, "tutor").await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::CONFLICT, "report_section.not_open"),
        "{j}"
    );
    assert_eq!(j["params"]["status"], "signed");
    w.done().await;
}

/// G14–G16: the author hands in a complete section (their own act), staff validate it or send it back with a
/// reason, a validated section is reopened for a correction; nobody validates, sends back or reopens their own
/// section; handed in, the section and its score rows are frozen for every writer.
#[tokio::test]
async fn validation_and_correction() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-11-03T17:00:00Z")).await;
    let parts = [("tutor", "provider"), ("child", "beneficiary")];
    let (_, rep) = w
        .session(w.site_a, "tutor", "child", &parts, "2026-11-03T16:00:00Z")
        .await;
    w.open(rep, "tutor").await;
    let sec = w.sections(rep, "tutor").await["tutor"].clone();
    let sid = sec["id"].clone();

    // Incomplete: no summary, then a summary but an empty score.
    let (st, j) = w.command(&sid, "hand_in", "tutor", json!({})).await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::CONFLICT, "report_section.incomplete"),
        "{j}"
    );
    w.patch(
        "report_section",
        &sid,
        "tutor",
        json!({ "summary": "Fractions" }),
    )
    .await;
    let (st, j) = w.command(&sid, "hand_in", "tutor", json!({})).await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::CONFLICT, "report_section.incomplete"),
        "{j}"
    );
    w.complete(&sec, "tutor").await;
    // Handing in is the author's own act: staff who may edit the section cannot do it for them.
    let (st, j) = w.command(&sid, "hand_in", "coord_a", json!({})).await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::FORBIDDEN, "command.not_subject"),
        "{j}"
    );
    let (st, j) = w.command(&sid, "hand_in", "tutor", json!({})).await;
    assert_eq!(
        (st, j["record"]["status"].as_str().or(j["status"].as_str())),
        (StatusCode::OK, Some("submitted")),
        "{j}"
    );

    // Frozen once handed in, for the author and for staff, section and score rows alike (positive case: the
    // same writes went through while it was a draft).
    for who in ["tutor", "coord_a"] {
        let (st, j) = w
            .patch("report_section", &sid, who, json!({ "summary": "Changed" }))
            .await;
        assert_eq!(
            (st, code(&j)),
            (StatusCode::CONFLICT, "report_section.locked"),
            "{who}: {j}"
        );
        let score = &w.scores(&sec, who).await[0];
        let (st, j) = w
            .patch(
                "report_score",
                &score["id"],
                who,
                json!({ "comment": "late" }),
            )
            .await;
        assert_eq!(
            (st, code(&j)),
            (StatusCode::CONFLICT, "report_section.locked"),
            "{who}: {j}"
        );
    }

    // The author cannot validate or send back their own section; staff can.
    let (st, j) = w.command(&sid, "approve", "tutor", json!({})).await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::CONFLICT, "report_section.own_section"),
        "{j}"
    );
    let (st, j) = w
        .command(
            &sid,
            "send_back",
            "tutor",
            json!({ "reason": "incomplete" }),
        )
        .await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::CONFLICT, "report_section.own_section"),
        "{j}"
    );
    // "other" needs a detail.
    let (st, j) = w
        .command(&sid, "send_back", "coord_a", json!({ "reason": "other" }))
        .await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::UNPROCESSABLE_ENTITY, "command.input_required"),
        "{j}"
    );
    let (st, j) = w
        .command(
            &sid,
            "send_back",
            "coord_a",
            json!({ "reason": "other", "detail": "Add the homework" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (_, back) = w.get("report_section", &sid, "tutor").await;
    assert_eq!(
        (back["status"].as_str(), back["returned_reason"].as_str()),
        (Some("draft"), Some("other")),
        "{back}"
    );
    // Back with its author: writable again, handed in again, validated by staff.
    let (st, j) = w
        .patch(
            "report_section",
            &sid,
            "tutor",
            json!({ "homework": "Exercise 4" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        w.command(&sid, "hand_in", "tutor", json!({})).await.0,
        StatusCode::OK
    );
    let (st, j) = w.command(&sid, "approve", "coord_a", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (_, v) = w.get("report_section", &sid, "coord_a").await;
    assert_eq!(v["status"], "validated");
    assert!(v["validated_at"].is_string(), "{v}");
    // Validation is from handed in only: a validated section is refused by its lifecycle.
    let (st, j) = w.command(&sid, "approve", "manager", json!({})).await;
    assert_eq!(st, StatusCode::CONFLICT, "{j}");

    // A correction after validation: never by the author, with a detail, back to draft.
    let (st, j) = w
        .command(&sid, "reopen", "tutor", json!({ "detail": "Typo" }))
        .await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::CONFLICT, "report_section.own_section"),
        "{j}"
    );
    // Managers read every section but correct none (403: they see it, may not act); site coordinators do.
    let (st, j) = w
        .command(
            &sid,
            "reopen",
            "manager",
            json!({ "detail": "Wrong pupil level" }),
        )
        .await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::FORBIDDEN, "access.forbidden"),
        "{j}"
    );
    let (st, j) = w.command(&sid, "reopen", "coord_a", json!({})).await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::UNPROCESSABLE_ENTITY, "command.input_required"),
        "{j}"
    );
    let (st, j) = w
        .command(
            &sid,
            "reopen",
            "coord_a",
            json!({ "detail": "Wrong pupil level" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (_, r) = w.get("report_section", &sid, "tutor").await;
    assert_eq!(
        (
            r["status"].as_str(),
            r["returned_reason"].as_str(),
            r["validated_at"].is_null()
        ),
        (Some("draft"), Some("correction"), true),
        "{r}"
    );
    w.done().await;
}

/// Hand-listed scope probes (§6.2 style) for sections, score rows, the open route and the daily report: each role
/// family's positive case, then 404 outside the view on read and on every command, and nothing for families.
#[tokio::test]
async fn who_reads_and_corrects_sections() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-11-04T17:00:00Z")).await;
    let (_, rep_a) = w
        .session(
            w.site_a,
            "tutor",
            "child",
            &[("tutor", "provider"), ("child", "beneficiary")],
            "2026-11-04T16:00:00Z",
        )
        .await;
    let (_, rep_b) = w
        .session(
            w.site_b,
            "tutor_b",
            "child2",
            &[("tutor_b", "provider"), ("child2", "beneficiary")],
            "2026-11-04T16:00:00Z",
        )
        .await;
    assert_eq!(w.open(rep_a, "tutor").await.0, StatusCode::OK);
    assert_eq!(w.open(rep_b, "tutor_b").await.0, StatusCode::OK);
    // The network coordinator fetches the rows: a manager sees every section but no report (the pack gives managers
    // no report rights), so their `f.report_id` filter matches nothing, like any hidden reference.
    let a = w.sections(rep_a, "admin").await["tutor"].clone();
    let b = w.sections(rep_b, "admin").await["tutor_b"].clone();
    let ids = |who: &'static str| {
        let w = &w;
        async move {
            let (st, j) = w
                .call("GET", "/v1/records/report_section?limit=100", who, None)
                .await;
            assert_eq!(st, StatusCode::OK, "{who}: {j}");
            let mut v: Vec<String> = j["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| w.key_of(uuid(&r["author_id"])))
                .collect();
            v.sort();
            v
        }
    };
    let expect: [(&str, Vec<&str>); 8] = [
        ("manager", vec!["tutor", "tutor_b"]),
        ("coord_a", vec!["tutor"]),
        ("tutor", vec!["tutor"]),
        ("tutor_b", vec!["tutor_b"]),
        ("tutor2", vec![]),
        ("referent", vec![]),
        ("parent", vec![]),
        ("child", vec![]),
    ];
    for (who, want) in &expect {
        assert_eq!(ids(who).await, *want, "{who} lists sections");
    }
    // Score rows follow the same scope.
    for (who, sec, n) in [
        ("coord_a", &a, 1),
        ("tutor", &a, 1),
        ("manager", &b, 1),
        ("tutor_b", &b, 1),
        ("coord_a", &b, 0),
        ("tutor", &b, 0),
        ("parent", &a, 0),
    ] {
        assert_eq!(w.scores(sec, who).await.len(), n, "{who}");
    }
    // Outside the view: 404 on get, on a write and on every command; another tenant sees nothing at all.
    let foreign: [(&str, &J); 7] = [
        ("coord_a", &b),
        ("tutor", &b),
        ("tutor_b", &a),
        ("tutor2", &a),
        ("parent", &a),
        ("child", &a),
        ("other", &a),
    ];
    for (who, sec) in foreign {
        assert_eq!(
            w.get("report_section", &sec["id"], who).await.0,
            StatusCode::NOT_FOUND,
            "{who} get"
        );
        let (st, j) = w
            .patch("report_section", &sec["id"], who, json!({ "summary": "x" }))
            .await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{who} patch: {j}");
        for (cmd, inputs) in [
            ("hand_in", json!({})),
            ("approve", json!({})),
            ("send_back", json!({ "reason": "incomplete" })),
            ("reopen", json!({ "detail": "probe" })),
        ] {
            let (st, j) = w.command(&sec["id"], cmd, who, inputs).await;
            assert_eq!(st, StatusCode::NOT_FOUND, "{who} {cmd}: {j}");
        }
    }
    // Opening: the reader of another site's report gets 404 (positive cases above).
    for (who, rep) in [("coord_a", rep_b), ("tutor", rep_b), ("tutor_b", rep_a)] {
        assert_eq!(
            w.open(rep, who).await.0,
            StatusCode::NOT_FOUND,
            "{who} opens"
        );
    }
    // Nobody creates a section or a score row by hand (positive: the flow principal opened them above).
    for who in ["manager", "coord_a", "tutor"] {
        let (st, j) = w
            .call(
                "POST",
                "/v1/records/report_section",
                who,
                Some(json!({ "report_id": rep_a, "occurrence_id": a["occurrence_id"], "site_id": w.site_a,
                             "author_id": w.id["tutor2"], "beneficiary_id": w.id["child"], "role": "provider",
                             "due_at": "2026-11-06T16:00:00Z" })),
            )
            .await;
        assert_eq!(st, StatusCode::FORBIDDEN, "{who} creates a section: {j}");
    }
    // Families read no section of their child either, even validated (until author and review fields can be masked
    // per reader); the section names the child it is about, for that permit.
    assert_eq!(a["beneficiary_id"], json!(w.id["child"]), "{a}");
    w.complete(&a, "tutor").await;
    w.command(&a["id"], "hand_in", "tutor", json!({})).await;
    assert_eq!(
        w.command(&a["id"], "approve", "coord_a", json!({})).await.0,
        StatusCode::OK
    );
    assert!(ids("parent").await.is_empty());

    // The daily report counts only what its reader may see.
    let sites = |j: &J| -> BTreeMap<String, J> {
        j["sites"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| (s["site_id"].as_str().unwrap().to_string(), s.clone()))
            .collect()
    };
    let (sa, sb) = (w.site_a.to_string(), w.site_b.to_string());
    let m = sites(
        &w.ok("GET", "/v1/report-digest?day=2026-11-04", "manager", None)
            .await,
    );
    assert_eq!(m.keys().cloned().collect::<Vec<_>>(), {
        let mut v = vec![sa.clone(), sb.clone()];
        v.sort();
        v
    });
    assert_eq!(m[&sa]["cleared_today"], 1);
    assert_eq!(m[&sb]["due_today"], 0);
    let c = sites(
        &w.ok("GET", "/v1/report-digest?day=2026-11-04", "coord_a", None)
            .await,
    );
    assert_eq!(c.keys().collect::<Vec<_>>(), [&sa], "coord_a digest sites");
    let t = sites(
        &w.ok("GET", "/v1/report-digest?day=2026-11-04", "tutor_b", None)
            .await,
    );
    assert_eq!(t.keys().collect::<Vec<_>>(), [&sb], "tutor_b digest sites");
    for who in ["parent", "child", "referent"] {
        assert!(
            sites(&w.ok("GET", "/v1/report-digest", who, None).await).is_empty(),
            "{who}"
        );
    }
    let (st, j) = w
        .call("GET", "/v1/report-digest?day=2026-02-30", "manager", None)
        .await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::UNPROCESSABLE_ENTITY, "report_digest.bad_day"),
        "{j}"
    );
    let (st, j) = w
        .call("GET", "/v1/report-digest?site=x", "manager", None)
        .await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::UNPROCESSABLE_ENTITY, "field.unknown"),
        "{j}"
    );
    w.done().await;
}

/// The daily report's day is the tenant's local day: 25 hours on the autumn change, starting at the local
/// midnight (22:00Z the day before in summer time), not the UTC day; overdue and due today follow the deadline.
#[tokio::test]
async fn daily_report_counts_the_local_day_across_dst() {
    let Some(w) = world().await else { return };
    w.s.kernel
        .set_tenant_setting(&w.ctx("admin"), "tenant.time_zone", json!("Europe/Paris"))
        .await
        .unwrap();
    w.s.kernel
        .set_tenant_setting(&w.ctx("admin"), "report.section_due_days", json!(1))
        .await
        .unwrap();
    w.clock(at("2026-10-23T17:00:00Z")).await;
    let parts = [("tutor", "provider"), ("child", "beneficiary")];
    // Three sections handed in, validated at 00:30 local on 25 Oct (22:30Z on the 24th, summer time), at 23:59
    // local on 25 Oct (22:59Z, winter time: the 25th hour) and at 00:30 local on 26 Oct (23:30Z on the 25th).
    let mut secs = vec![];
    for _ in 0..3 {
        let (_, rep) = w
            .session(w.site_a, "tutor", "child", &parts, "2026-10-23T16:00:00Z")
            .await;
        w.open(rep, "tutor").await;
        let s = w.sections(rep, "tutor").await["tutor"].clone();
        w.complete(&s, "tutor").await;
        assert_eq!(
            w.command(&s["id"], "hand_in", "tutor", json!({})).await.0,
            StatusCode::OK
        );
        secs.push(s);
    }
    for (s, t) in secs.iter().zip([
        "2026-10-24T22:30:00Z",
        "2026-10-25T22:59:00Z",
        "2026-10-25T23:30:00Z",
    ]) {
        w.clock(at(t)).await;
        assert_eq!(
            w.command(&s["id"], "approve", "coord_a", json!({})).await.0,
            StatusCode::OK
        );
    }
    // Two drafts: one due 24 Oct 18:00 local (ends 23 Oct + 1 day), one due 26 Oct 01:30 local... the second
    // ends 25 Oct 00:30 local, so it is due 26 Oct 00:30 local (23:30Z on the 25th): not due on the 25th.
    let (_, d1) = w
        .session(w.site_a, "tutor", "child", &parts, "2026-10-23T16:00:00Z")
        .await;
    w.open(d1, "tutor").await;
    let (_, d2) = w
        .session(w.site_a, "tutor", "child", &parts, "2026-10-24T22:30:00Z")
        .await;
    w.open(d2, "tutor").await;
    let (_, d3) = w
        .session(w.site_a, "tutor", "child", &parts, "2026-10-24T07:00:00Z")
        .await;
    w.open(d3, "tutor").await;
    w.clock(at("2026-10-25T12:00:00Z")).await;
    let j = w
        .ok("GET", "/v1/report-digest?day=2026-10-25", "coord_a", None)
        .await;
    assert_eq!(
        (j["from"].as_str(), j["to"].as_str()),
        (Some("2026-10-24T22:00:00Z"), Some("2026-10-25T23:00:00Z")),
        "{j}"
    );
    let site = &j["sites"][0];
    assert_eq!(
        site["cleared_today"], 2,
        "00:30 local on the 25th and its 25th hour count, 00:30 on the 26th does not: {j}"
    );
    assert_eq!(site["awaiting_validation"], 0, "{j}");
    // d1 was due on the 24th (overdue at noon on the 25th); d3 ends 09:00 local on the 24th, due 09:00 on the 25th
    // (overdue at noon, due today); d2 is due at 00:30 local on the 26th.
    assert_eq!(
        (site["overdue"].clone(), site["due_today"].clone()),
        (json!(2), json!(1)),
        "{j}"
    );
    // The default day is today in the tenant's zone: at 23:30Z on the 25th it is already the 26th in Paris.
    w.clock(at("2026-10-25T23:30:00Z")).await;
    let j = w.ok("GET", "/v1/report-digest", "coord_a", None).await;
    assert_eq!(j["day"], "2026-10-26", "{j}");
    assert_eq!(j["sites"][0]["cleared_today"], 1, "{j}");
    assert_eq!(j["sites"][0]["due_today"], 1, "{j}");
    w.done().await;
}

/// Reminders go through the automations: a section still a draft at its deadline reminds its author once (a
/// handed-in one does not, after the positive case); the daily notice reaches coordinators and managers only,
/// once per firing.
#[tokio::test]
async fn reminders_and_the_daily_notice_are_automations() {
    let Some(w) = world().await else { return };
    w.s.kernel
        .set_tenant_setting(&w.ctx("admin"), "tenant.time_zone", json!("Europe/Paris"))
        .await
        .unwrap();
    // Thursday 5 Nov 2026, 17:30 local.
    w.clock(at("2026-11-05T16:30:00Z")).await;
    let parts = [("tutor", "provider"), ("child", "beneficiary")];
    let (_, late) = w
        .session(w.site_a, "tutor", "child", &parts, "2026-11-05T16:00:00Z")
        .await;
    let (_, on_time) = w
        .session(
            w.site_b,
            "tutor_b",
            "child2",
            &[("tutor_b", "provider"), ("child2", "beneficiary")],
            "2026-11-05T16:00:00Z",
        )
        .await;
    w.open(late, "tutor").await;
    w.open(on_time, "tutor_b").await;
    let s = w.sections(on_time, "tutor_b").await["tutor_b"].clone();
    w.complete(&s, "tutor_b").await;
    assert_eq!(
        w.command(&s["id"], "hand_in", "tutor_b", json!({})).await.0,
        StatusCode::OK
    );
    w.run_timers().await;
    assert!(
        w.sent("message.report.section_overdue").await.is_empty(),
        "nothing before the deadline"
    );
    // Past both deadlines (7 Nov 17:00 local): only the draft's author is reminded, once.
    w.clock(at("2026-11-07T16:01:00Z")).await;
    w.run_timers().await;
    w.run_timers().await;
    let sent = w.sent("message.report.section_overdue").await;
    assert_eq!(
        sent.iter().map(|(to, _)| w.key_of(*to)).collect::<Vec<_>>(),
        ["tutor"],
        "{sent:?}"
    );
    assert_eq!(
        at(sent[0].1["due_at"].as_str().unwrap()),
        at("2026-11-07T16:00:00Z")
    );

    // Monday 9 Nov 07:40 local: the daily notice to every coordinator and manager, nobody else. The runner plans
    // the next firing each round, so one round before it is due and one after.
    w.clock(at("2026-11-09T06:00:00Z")).await;
    w.run_timers().await;
    w.clock(at("2026-11-09T06:41:00Z")).await;
    w.run_timers().await;
    w.run_timers().await;
    // Two firings ran: Friday's (it was due while the clock jumped to Saturday) and Monday's; each sent one
    // notice per staff membership and nothing to anyone else.
    let mut to: Vec<String> = w
        .sent("message.report.daily_digest")
        .await
        .iter()
        .map(|(t, _)| w.key_of(*t))
        .collect();
    to.sort();
    assert_eq!(
        to,
        ["admin", "admin", "coord_a", "coord_a", "manager", "manager"]
    );
    w.done().await;
}

/// GK5 on the generic list: a parameter the route does not read is refused, never dropped. Found here: a test that
/// filtered with `report_id=` (for `f.report_id=`) got every section the caller sees, so a client filtering a list
/// or an export by a mistyped name would show or export more than it asked for.
#[tokio::test]
async fn a_mistyped_list_parameter_is_refused() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-11-04T17:00:00Z")).await;
    let parts = [("tutor", "provider"), ("child", "beneficiary")];
    let (_, r1) = w
        .session(w.site_a, "tutor", "child", &parts, "2026-11-04T16:00:00Z")
        .await;
    let (_, r2) = w
        .session(w.site_a, "tutor", "child", &parts, "2026-11-04T16:00:00Z")
        .await;
    w.open(r1, "tutor").await;
    w.open(r2, "tutor").await;
    // The declared filter narrows the list.
    assert_eq!(w.sections(r1, "coord_a").await.len(), 1);
    for path in [
        format!("/v1/records/report_section?report_id={r1}"),
        format!("/v1/records/report_section/count?report_id={r1}"),
        format!("/v1/records/report_section/export.csv?report_id={r1}"),
    ] {
        let (st, j) = w.call("GET", &path, "coord_a", None).await;
        assert_eq!(
            (st, code(&j), j["params"]["field"].as_str()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                "field.unknown",
                Some("report_id")
            ),
            "{path}: {j}"
        );
    }
    let (st, j) = w
        .call(
            "GET",
            "/v1/records/report_section?limit=ten",
            "coord_a",
            None,
        )
        .await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::UNPROCESSABLE_ENTITY, "field.wrong_type"),
        "{j}"
    );
    // Each route's own parameters still pass.
    let (st, j) = w
        .call(
            "GET",
            "/v1/records/report_section/count?by=status",
            "coord_a",
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, _) = w
        .call(
            "GET",
            "/v1/records/report_section/export.csv?fields=status",
            "coord_a",
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    w.done().await;
}

/// Review F1: a signed report freezes its sections and score rows whole, for every writer and every command,
/// including reopening; the same writes went through before the report was signed.
#[tokio::test]
async fn a_signed_report_freezes_its_sections_and_scores() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-11-06T17:00:00Z")).await;
    let parts = [
        ("tutor", "provider"),
        ("tutor2", "provider"),
        ("child", "beneficiary"),
    ];
    let (_, rep) = w
        .session(w.site_a, "tutor", "child", &parts, "2026-11-06T16:00:00Z")
        .await;
    assert_eq!(w.open(rep, "tutor").await.0, StatusCode::OK);
    let all = w.sections(rep, "coord_a").await;
    let (mine, theirs) = (all["tutor"].clone(), all["tutor2"].clone());
    w.complete(&mine, "tutor").await;
    assert_eq!(
        w.command(&mine["id"], "hand_in", "tutor", json!({}))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        w.command(&mine["id"], "approve", "coord_a", json!({}))
            .await
            .0,
        StatusCode::OK
    );
    // Positive cases before the signature: a correction reopens, the co-provider writes their draft.
    let (st, j) = w
        .command(
            &mine["id"],
            "reopen",
            "coord_a",
            json!({ "detail": "Level" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        w.command(&mine["id"], "hand_in", "tutor", json!({}))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        w.command(&mine["id"], "approve", "coord_a", json!({}))
            .await
            .0,
        StatusCode::OK
    );
    // The co-provider's draft is complete (so handing it in would pass its guards) but not handed in.
    w.complete(&theirs, "tutor2").await;
    let score = w.scores(&theirs, "tutor2").await[0].clone();
    let (st, j) = w
        .patch(
            "report_score",
            &score["id"],
            "tutor2",
            json!({ "comment": "ok" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");

    w.ok("POST", &format!("/v1/reports/{rep}/sign"), "tutor", None)
        .await;
    let signed = "report_section.report_signed";
    let (st, j) = w
        .command(
            &mine["id"],
            "reopen",
            "coord_a",
            json!({ "detail": "Level" }),
        )
        .await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::CONFLICT, signed),
        "reopen: {j}"
    );
    let (st, j) = w
        .patch(
            "report_section",
            &theirs["id"],
            "tutor2",
            json!({ "summary": "Late" }),
        )
        .await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::CONFLICT, signed),
        "draft section: {j}"
    );
    let (st, j) = w
        .command(&theirs["id"], "hand_in", "tutor2", json!({}))
        .await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::CONFLICT, signed),
        "hand in: {j}"
    );
    for who in ["tutor2", "coord_a"] {
        let (st, j) = w
            .patch(
                "report_score",
                &score["id"],
                who,
                json!({ "comment": "late" }),
            )
            .await;
        assert_eq!(
            (st, code(&j)),
            (StatusCode::CONFLICT, signed),
            "{who} score: {j}"
        );
    }
    w.done().await;
}

/// Review F2: the second provider of a group writes and hands in their own section and scores although they may
/// not see the report (the first provider's): the section's and the score rows' links to their parents are read
/// with the kernel's rights. They still cannot see the report, nor open the sections themselves.
#[tokio::test]
async fn a_co_provider_writes_and_hands_in_their_own_section() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-11-06T17:00:00Z")).await;
    let parts = [
        ("tutor", "provider"),
        ("tutor2", "provider"),
        ("child", "beneficiary"),
        ("child2", "beneficiary"),
    ];
    let (_, rep) = w
        .session(w.site_a, "tutor", "child", &parts, "2026-11-06T16:00:00Z")
        .await;
    assert_eq!(w.open(rep, "tutor").await.0, StatusCode::OK);
    let (st, j) = w
        .call(
            "GET",
            "/v1/records/report_section?limit=100",
            "tutor2",
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let items = j["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{j}");
    let sec = items[0].clone();
    assert_eq!(uuid(&sec["author_id"]), w.id["tutor2"]);
    assert_eq!(w.scores(&sec, "tutor2").await.len(), 2);
    w.complete(&sec, "tutor2").await;
    let (st, j) = w.command(&sec["id"], "hand_in", "tutor2", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        w.command(&sec["id"], "approve", "coord_a", json!({}))
            .await
            .0,
        StatusCode::OK
    );
    // The report stays the first provider's: hidden from the co-provider, who cannot open its sections either.
    let (st, _) = w
        .call(
            "GET",
            &format!("/v1/records/report_section/{}", sec["id"].as_str().unwrap()),
            "tutor2",
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(w.open(rep, "tutor2").await.0, StatusCode::NOT_FOUND);
    w.done().await;
}

/// Review F3: a section follows its report and a score row its section, whoever creates them; a mismatched row
/// is refused with the rules' code (positive case: the rows the module opened above, and the same create with the
/// matching value).
#[tokio::test]
async fn sections_and_score_rows_follow_their_parents() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-11-06T17:00:00Z")).await;
    let parts = [("tutor", "provider"), ("child", "beneficiary")];
    let (occ, rep) = w
        .session(w.site_a, "tutor", "child", &parts, "2026-11-06T16:00:00Z")
        .await;
    let flow = RequestCtx::system(w.tenant, Cause::Flow);
    let section_for = |site: Uuid, author: Uuid, beneficiary: Uuid| {
        Record::from([
            ("report_id".into(), Value::Uuid(rep)),
            ("occurrence_id".into(), Value::Uuid(occ)),
            ("site_id".into(), Value::Uuid(site)),
            ("author_id".into(), Value::Uuid(author)),
            ("beneficiary_id".into(), Value::Uuid(beneficiary)),
            ("role".into(), Value::Text("provider".into())),
            ("due_at".into(), Value::Time(at("2026-11-08T16:00:00Z"))),
        ])
    };
    let section = |site: Uuid, author: Uuid| section_for(site, author, w.id["child"]);
    let mismatch = |r: Result<Record, kernel_api::PortError>| match r {
        Err(e) => assert_eq!(e.reason().code, "report.occurrence_mismatch", "{e:?}"),
        Ok(r) => panic!("accepted: {r:?}"),
    };
    // A section at another site than its report.
    mismatch(
        w.s.kernel
            .create(&flow, "report_sections", section(w.site_b, w.id["tutor"]))
            .await,
    );
    // A section about another child than its report (families read sections by it).
    mismatch(
        w.s.kernel
            .create(
                &flow,
                "report_sections",
                section_for(w.site_a, w.id["tutor"], w.id["child2"]),
            )
            .await,
    );
    let ok =
        w.s.kernel
            .create(&flow, "report_sections", section(w.site_a, w.id["tutor"]))
            .await
            .expect("matching section");
    let sid = match ok["id"] {
        Value::Uuid(u) => u,
        _ => unreachable!(),
    };
    let part = w.part(occ, w.site_a, "child2", "beneficiary").await;
    let score = |author: Uuid| {
        Record::from([
            ("section_id".into(), Value::Uuid(sid)),
            ("report_id".into(), Value::Uuid(rep)),
            ("participation_id".into(), Value::Uuid(part)),
            ("site_id".into(), Value::Uuid(w.site_a)),
            ("author_id".into(), Value::Uuid(author)),
            ("beneficiary_id".into(), Value::Uuid(w.id["child2"])),
        ])
    };
    // A score row whose author is not its section's.
    mismatch(
        w.s.kernel
            .create(&flow, "report_scores", score(w.id["tutor2"]))
            .await,
    );
    w.s.kernel
        .create(&flow, "report_scores", score(w.id["tutor"]))
        .await
        .expect("matching score row");
    w.done().await;
}

/// Memberships, read through the kernel: a site coordinator reads every membership under their scope, a family's
/// included (with its children), and none of another site; a manager reads staff memberships only, never a
/// family's. Positive case first in each.
#[tokio::test]
async fn coordinators_read_family_memberships_in_scope_and_managers_never() {
    let Some(w) = world().await else { return };
    let actors = |who: &str| {
        let w = &w;
        let ctx = w.ctx(who);
        async move {
            let rows = kernel_api::Records::list(
                &*w.s.kernel,
                &ctx,
                "memberships",
                kernel_api::ListQuery::default().limit(200),
            )
            .await
            .unwrap();
            let mut v: Vec<(String, String)> = rows
                .iter()
                .map(|r| {
                    let a = match r.get("actor_id") {
                        Some(Value::Uuid(u)) => w.key_of(*u),
                        other => panic!("{other:?}"),
                    };
                    let role = match r.get("role") {
                        Some(Value::Text(t)) => t.clone(),
                        other => panic!("{other:?}"),
                    };
                    (a, role)
                })
                .collect();
            v.sort();
            v.dedup();
            (v, rows)
        }
    };
    let (coord, rows) = actors("coord_a").await;
    let has = |v: &[(String, String)], who: &str, role: &str| {
        v.iter().any(|(a, r)| a == who && r == role)
    };
    assert!(
        has(&coord, "parent", "parent"),
        "coord_a reads the family: {coord:?}"
    );
    assert!(has(&coord, "tutor", "tutor"), "{coord:?}");
    let family = rows
        .iter()
        .find(|r| r.get("actor_id") == Some(&Value::Uuid(w.id["parent"])))
        .unwrap();
    assert!(
        format!("{:?}", family.get("children")).contains(&w.id["child"].to_string()),
        "children link: {family:?}"
    );
    assert!(
        !coord.iter().any(|(a, _)| a == "tutor_b"),
        "coord_a reads no other site's membership: {coord:?}"
    );
    let (manager, _) = actors("manager").await;
    assert!(
        has(&manager, "tutor_b", "tutor"),
        "manager reads staff: {manager:?}"
    );
    assert!(
        !manager.iter().any(|(_, r)| r == "parent" || r == "learner"),
        "manager reads no family membership: {manager:?}"
    );
    w.done().await;
}

/// P7 (§6.2, GA5): a row's flags equal the outcome of the write they stand for, for every reader at every step of
/// a section's lifecycle, and for its score row. Each flag of `_can` is checked against the same write as a dry run
/// (same refusals, nothing written): `edit` against a plain update, each command against a run with valid inputs.
/// Field locks (a handed-in section's text, a score row frozen with its section) and record-only guards (the
/// four-eyes rule, a complete section to hand in) count for the flag as they do for the write.
#[tokio::test]
async fn row_flags_equal_outcomes_across_the_report_lifecycle() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-11-04T17:00:00Z")).await;
    let (_, rep) = w
        .session(
            w.site_a,
            "tutor",
            "child",
            &[("tutor", "provider"), ("child", "beneficiary")],
            "2026-11-04T16:00:00Z",
        )
        .await;
    assert_eq!(w.open(rep, "tutor").await.0, StatusCode::OK);
    let sec = w.sections(rep, "tutor").await["tutor"].clone();
    let score = w.scores(&sec, "tutor").await[0].clone();
    let inputs = |command: &str| match command {
        "send_back" => json!({ "reason": "incomplete" }),
        "reopen" => json!({ "detail": "Fix the dates" }),
        _ => json!({}),
    };
    // Every reader's flags on both rows, each against its dry-run write; returns how many flags were on.
    let check = |step: &'static str| {
        let w = &w;
        let (sec, score) = (&sec, &score);
        async move {
            let mut on = 0;
            for who in ["tutor", "coord_a", "admin", "manager"] {
                for (entity, row, edit_body) in [
                    ("report_section", sec, json!({ "summary": "Checked" })),
                    ("report_score", score, json!({ "comment": "Checked" })),
                ] {
                    let (st, d) = w.get(entity, &row["id"], who).await;
                    assert_eq!(st, StatusCode::OK, "{step} {who} reads {entity}: {d}");
                    let id = row["id"].as_str().unwrap();
                    // The list route gives the row the same flags as its detail (both read-only sessions).
                    let (st, l) = w
                        .call("GET", &format!("/v1/records/{entity}?limit=100"), who, None)
                        .await;
                    assert_eq!(st, StatusCode::OK, "{step} {who} lists {entity}: {l}");
                    let listed = l["items"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|r| r["id"] == row["id"])
                        .unwrap_or_else(|| panic!("{step}: {who} does not list {id}"));
                    assert_eq!(
                        listed["_can"], d["_can"],
                        "{step}: {who}'s list flags on {entity}"
                    );
                    for (flag, can) in d["_can"].as_object().unwrap() {
                        let (st, j) = if flag == "edit" {
                            let mut b = edit_body.clone();
                            b["version"] = d["version"].clone();
                            w.call(
                                "PATCH",
                                &format!("/v1/records/{entity}/{id}?dry_run=true"),
                                who,
                                Some(b),
                            )
                            .await
                        } else {
                            w.call(
                                "POST",
                                &format!("/v1/records/{entity}/{id}/{flag}?dry_run=true"),
                                who,
                                Some(json!({ "inputs": inputs(flag) })),
                            )
                            .await
                        };
                        assert_eq!(
                            can.as_bool().unwrap(),
                            st.is_success(),
                            "{step}: {who}'s `{flag}` flag on {entity} is {can}, the write answers {st} {j}"
                        );
                        on += usize::from(can.as_bool().unwrap());
                    }
                }
            }
            on
        }
    };
    assert!(check("draft, empty").await > 0);
    w.complete(&sec, "tutor").await;
    check("draft, complete").await;
    let run = |command: &'static str, who: &'static str| {
        let w = &w;
        let sec = &sec;
        async move {
            let (st, j) = w.command(&sec["id"], command, who, inputs(command)).await;
            assert_eq!(st, StatusCode::OK, "{command}: {j}");
        }
    };
    run("hand_in", "tutor").await;
    check("handed in").await;
    run("send_back", "coord_a").await;
    check("returned").await;
    run("hand_in", "tutor").await;
    run("approve", "coord_a").await;
    check("validated").await;
    run("reopen", "coord_a").await;
    check("reopened").await;
    // A signed report freezes its sections and score rows whole (`report_section.report_signed`): no flag on.
    run("hand_in", "tutor").await;
    run("approve", "coord_a").await;
    let (st, j) = w
        .call("POST", &format!("/v1/reports/{rep}/sign"), "tutor", None)
        .await;
    assert_eq!(st, StatusCode::OK, "sign: {j}");
    assert_eq!(
        check("signed").await,
        0,
        "every flag off under the whole-record lock"
    );
    w.done().await;
}
