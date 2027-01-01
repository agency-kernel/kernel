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
    /// An active subject of the agency (the in-person form's first subject).
    subject: Uuid,
}

fn at(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

fn uuid(j: &J) -> Uuid {
    Uuid::parse_str(j.as_str().unwrap_or_else(|| panic!("not a uuid: {j}"))).unwrap()
}

fn tutor_id(w: &W) -> J {
    json!(w.id["tutor"].to_string())
}

/// The fields handing in a remote session's section requires (the pack's `hand_in.requires_when`), filled, merged
/// into `extra`.
fn form(mut extra: J) -> J {
    for r in RATINGS {
        extra[r] = json!(4);
    }
    extra["subject"] = json!("Mathematics");
    extra["activities"] = json!(["exercises"]);
    if extra.get("summary").is_none() {
        extra["summary"] = json!("Fractions");
    }
    extra
}

/// What a family never reads on a report section (`access.internal`): the author, the review, the assessment.
const HIDDEN_FROM_FAMILIES: [&str; 34] = [
    "activities_other",
    "confidential_note",
    "author_id",
    "reminded_at",
    "returned_reason",
    "returned_at",
    "summary",
    "progress",
    "homework",
    "next_steps",
    "subject",
    "rating_overall",
    "rating_attention",
    "rating_engagement",
    "rating_participation",
    "rating_understanding",
    "rating_focus",
    "rating_motivation",
    "rating_autonomy",
    "activities",
    "cross_curricular",
    "coordinator_observation",
    // The in-person form and the session's kind and mode (G58, G61, G67).
    "subject_1_id",
    "subject_2_id",
    "subject_3_id",
    "feeling",
    "comment",
    "occurrence_kind",
    "occurrence_mode",
    // The same answers from the agency's own lists.
    "feeling_id",
    "activity_ids",
    // ... and their names.
    "feeling_label",
    "feeling_code",
    "activity_labels",
];

/// The eight ratings of the report form.
const RATINGS: [&str; 8] = [
    "rating_overall",
    "rating_attention",
    "rating_engagement",
    "rating_participation",
    "rating_understanding",
    "rating_focus",
    "rating_motivation",
    "rating_autonomy",
];

fn code(j: &J) -> &str {
    j["code"].as_str().unwrap_or("")
}

/// The people of the world: (key, membership unit, role, scope). `tutor`, `tutor2` and `coord_a` are at site A;
/// `tutor_b` at site B; the manager and the test admin over the network.
const PEOPLE: [&str; 11] = [
    "manager", "coord_a", "referent", "tutor", "tutor2", "tutor_b", "parent", "child", "child2",
    "admin", "other",
];

const PARTICIPATION: &str = "packs/tutoring/blueprints/participation.yaml";
/// The pack's cascades from a roster onto a report, for the packs patched so that the target holds hidden fields they
/// would meet (refused at load, as `cascades_follow_no_hidden_write` shows).
const TO_SECTIONS: &str = "  - { relation: sections, command: take_off, run: reopen_for_roster, run_as: session_roster }\n  - { relation: sections, command: put_back, run: reopen_for_roster, run_as: session_roster }\n";
const TO_SCORES: &str = "  - { relation: scores, fields: [removed_at], run_as: session_roster }\n";

/// The tutoring pack without the occurrence's overlap rule (step 4): these tests are about reports, and their
/// sessions book one tutor and child several times at once. The rule is tested in `conflicts.rs`.
/// `extra` patches more files: (path, text, replacement), each text present exactly where named.
fn without_conflicts(extra: &[(&str, &str, &str)]) -> &'static manifest::Manifest {
    let src = manifest::tutoring_sources();
    let occ = "packs/tutoring/blueprints/occurrence.yaml";
    let block = "conflicts:\n  starts: starts_at\n  ends: ends_at\n  over: [classroom_id, provider_id, beneficiary_id]\n  ignore_states: [cancelled, archived]\n  refused: occurrence.conflict\n  group: parent_id\n  group_shares: [classroom_id]\n  roster: { entity: participation, by: occurrence_id, party: party_id, field: role, values: [organiser], with: [provider_id, substitute_id], ignore_states: [removed] }\n";
    let mut patches = vec![(occ, block, "")];
    patches.extend_from_slice(extra);
    let patched: Vec<(&str, String)> = src
        .files
        .iter()
        // Without the rule nothing says when a session is, so this pack has no calendar (ADR 049).
        .filter(|(p, _)| *p != "packs/tutoring/calendar.yaml")
        .map(|(p, t)| {
            let mut t = t.to_string();
            for (path, from, to) in &patches {
                if p == path {
                    assert!(t.contains(from), "{path} has no {from:?}");
                    t = t.replacen(from, to, 1);
                }
            }
            (*p, t)
        })
        .collect();
    let m = manifest::Manifest::from_sources(&manifest::Sources {
        files: patched.iter().map(|(p, t)| (*p, t.as_str())).collect(),
    })
    .expect("patched pack");
    Box::leak(Box::new(m))
}

async fn world() -> Option<W> {
    world_on(without_conflicts(&[])).await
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
    let id: BTreeMap<&'static str, Uuid> = PEOPLE.iter().map(|k| (*k, Uuid::new_v4())).collect();
    let members: [(&str, Uuid, &str, Vec<Uuid>); 12] = [
        ("manager", net, "manager", vec![]),
        ("coord_a", site_a, "coordinator", vec![site_a]),
        ("referent", site_a, "referent", vec![]),
        ("tutor", site_a, "tutor", vec![]),
        ("tutor2", site_a, "tutor", vec![]),
        ("tutor_b", site_b, "tutor", vec![]),
        ("parent", site_a, "parent", vec![]),
        ("child", site_a, "learner", vec![]),
        ("child2", site_a, "learner", vec![]),
        ("admin", net, "manager", vec![net]),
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
    let subject = Uuid::now_v7();
    db.exec(&format!(
        "INSERT INTO ref_items (tenant_id, id, kind, code, label, status)
         VALUES ('{}', '{subject}', 'subject', 'subject-{subject}', 'Mathematics', 'active')",
        tenant.0
    ))
    .await;
    let w = W {
        s,
        db,
        tenant,
        site_a,
        site_b,
        tok,
        id,
        subject,
    };
    // Nobody is ever seen in this world's sessions; a report out of sight for that is report_rules.rs's.
    let k = &w.s.kernel;
    k.set_tenant_setting(&w.ctx("admin"), "report.withheld_in", json!([]))
        .await
        .unwrap();
    Some(w)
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

    /// A GET answered as text (CSV exports).
    async fn text(&self, path: &str, who: &str) -> (StatusCode, String) {
        let req = Request::builder()
            .uri(path)
            .header("authorization", format!("Bearer {}", self.tok[who]))
            .body(Body::empty())
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, String::from_utf8_lossy(&bytes).into_owned())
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
        self.session_in("in_person", site, provider, beneficiary, parts, ends_at)
            .await
    }

    /// `session` in a delivery mode.
    async fn session_in(
        &self,
        mode: &str,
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
                    ("delivery_mode".into(), Value::Text(mode.into())),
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

    /// The id of a new value `code` of the agency's list `list`.
    async fn option(&self, list: &str, code: &str) -> J {
        self.options(list, &[code]).await.remove(0)
    }

    /// The agency's list `list` with these values.
    async fn options(&self, list: &str, codes: &[&str]) -> Vec<J> {
        let on = json!({ "code": list, "label": list });
        let on = self
            .call("POST", "/v1/records/option_list", "manager", Some(on))
            .await;
        let mut ids = vec![];
        for code in codes {
            let v = json!({ "list_id": on.1["id"], "code": code, "label": code });
            let (st, v) = self
                .call("POST", "/v1/records/option_value", "manager", Some(v))
                .await;
            assert_eq!(st, StatusCode::CREATED, "{list}: {v}");
            ids.push(v["id"].clone());
        }
        ids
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

    /// The fields handing in an in-person session's section requires, filled, merged into `extra`.
    fn in_person(&self, mut extra: J) -> J {
        extra["subject_1_id"] = json!(self.subject.to_string());
        extra["feeling"] = json!("good");
        extra["comment"] = json!("Fractions went well");
        extra
    }

    /// Writes a complete section (both forms and every score) as its author.
    async fn complete(&self, section: &J, who: &str) {
        let (st, j) = self
            .patch(
                "report_section",
                &section["id"],
                who,
                self.in_person(form(
                    json!({ "summary": "Fractions", "progress": "on_track" }),
                )),
            )
            .await;
        assert_eq!(
            st,
            StatusCode::OK,
            "the author writes their own section: {who}: {j}"
        );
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

/// Taking someone off a session (k-session-roster-edit) reopens the sections handed in on its report, which then no
/// longer wait for that person's score; once a section is validated, or the report signed, nobody is added or taken off.
#[tokio::test]
async fn a_roster_change_reopens_a_report_until_it_is_validated() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-11-03T17:00:00Z")).await;
    let parts = [
        ("tutor", "provider"),
        ("child", "beneficiary"),
        ("child2", "beneficiary"),
    ];
    let end = "2026-11-03T16:00:00Z";
    let (occ, rep) = w.session(w.site_a, "tutor", "child", &parts, end).await;
    let change = |path: &'static str, who: &'static str| {
        let w = &w;
        async move {
            let mut b = json!({ "party_id": w.id[who] });
            if path == "participants" {
                b["role"] = json!("beneficiary");
            }
            let path = format!("/v1/occurrences/{occ}/{path}");
            w.call("POST", &path, "coord_a", Some(b)).await
        }
    };
    w.open(rep, "tutor").await;
    let sec = w.sections(rep, "tutor").await["tutor"].clone();
    let state = || async { w.sections(rep, "tutor").await["tutor"]["status"].clone() };
    w.complete(&sec, "tutor").await;
    let (st, j) = w.command(&sec["id"], "hand_in", "tutor", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = change("participants/remove", "child2").await;
    assert_eq!(
        st,
        StatusCode::OK,
        "taking someone off a report handed in: {j}"
    );
    assert_eq!(
        state().await,
        json!("draft"),
        "a report handed in keeps someone taken off"
    );
    // Put back with no score yet: the section waits for it; taken off again, it does not.
    let score = w.scores(&sec, "tutor").await;
    let row = score
        .iter()
        .find(|s| s["beneficiary_id"] == json!(w.id["child2"]))
        .unwrap();
    assert!(row["removed_at"].is_string(), "{row}");
    let (st, _) = change("participants", "child2").await;
    assert_eq!(st, StatusCode::CREATED);
    let (st, j) = w
        .patch(
            "report_score",
            &row["id"],
            "tutor",
            json!({ "score": null }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = w.command(&sec["id"], "hand_in", "tutor", json!({})).await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::CONFLICT, "report_section.incomplete")
    );
    assert_eq!(
        change("participants/remove", "child2").await.0,
        StatusCode::OK
    );
    let (st, j) = w.command(&sec["id"], "hand_in", "tutor", json!({})).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "a report waits for someone taken off: {j}"
    );
    let (st, j) = w.command(&sec["id"], "approve", "coord_a", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let refused = (
        StatusCode::CONFLICT,
        "occurrence.report_validated".to_string(),
    );
    for (path, who) in [
        ("participants", "child2"),
        ("participants/remove", "child2"),
    ] {
        let (st, j) = change(path, who).await;
        if path == "participants" {
            assert_eq!(
                (st, code(&j).to_string()),
                refused,
                "a validated report gains someone"
            );
        } else {
            assert_eq!(st, StatusCode::NOT_FOUND, "{j}");
        }
    }
    assert_eq!(state().await, json!("validated"));
    // Someone on a session with a validated section stays on it.
    let (occ, rep) = w
        .session(
            w.site_a,
            "tutor2",
            "child",
            &parts[1..],
            "2026-11-03T14:00:00Z",
        )
        .await;
    w.db.exec(&format!(
        "UPDATE reports SET status = 'signed' WHERE id = '{rep}'"
    ))
    .await;
    let path = format!("/v1/occurrences/{occ}/participants/remove");
    let b = json!({ "party_id": w.id["child2"] });
    let (st, j) = w.call("POST", &path, "coord_a", Some(b)).await;
    assert_eq!(
        (st, code(&j).to_string()),
        refused,
        "a signed report loses someone"
    );
    w.done().await;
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
    w.part(occ, w.site_a, "parent", "observer").await;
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

/// KD3, D13: reports are on the generic records edge for reads. Each reader gets exactly the reports they may see
/// (the site's coordinator, the author; another site's tutor none of ours), counts by status stay scoped, a hidden
/// report answers like an unknown one, and the edge creates and updates none (the module drafts and the author
/// signs). A section's list row counts its score rows as its reader sees them.
#[tokio::test]
async fn reports_are_read_on_the_records_edge_with_their_counts() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-10-24T17:00:00Z")).await;
    let (_, rep) = w
        .session(
            w.site_a,
            "tutor",
            "child",
            &[
                ("tutor", "provider"),
                ("child", "beneficiary"),
                ("child2", "beneficiary"),
            ],
            "2026-10-24T16:00:00Z",
        )
        .await;
    let (_, rep_b) = w
        .session(
            w.site_b,
            "tutor_b",
            "child2",
            &[("tutor_b", "provider"), ("child2", "beneficiary")],
            "2026-10-24T16:30:00Z",
        )
        .await;
    let ids = |j: &J| -> Vec<String> {
        j["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].as_str().unwrap().to_string())
            .collect()
    };
    let list = |who: &str| {
        let w = &w;
        let who = who.to_string();
        async move { w.ok("GET", "/v1/records/report", &who, None).await }
    };
    assert_eq!(
        ids(&list("coord_a").await),
        [rep.to_string()],
        "the site's coordinator"
    );
    assert_eq!(ids(&list("tutor").await), [rep.to_string()], "the author");
    assert_eq!(
        ids(&list("tutor_b").await),
        [rep_b.to_string()],
        "another site's author"
    );
    assert!(
        ids(&list("parent").await).is_empty(),
        "a guardian sees no draft"
    );
    let count = w
        .ok("GET", "/v1/records/report/count?by=status", "coord_a", None)
        .await;
    assert_eq!(
        (&count["total"], &count["by"]["status"]["draft"]),
        (&json!(1), &json!(1)),
        "{count}"
    );
    // Hidden like unknown.
    let (st_h, j_h) = w
        .call(
            "GET",
            &format!("/v1/records/report/{rep_b}"),
            "coord_a",
            None,
        )
        .await;
    let (st_u, j_u) = w
        .call(
            "GET",
            &format!("/v1/records/report/{}", Uuid::now_v7()),
            "coord_a",
            None,
        )
        .await;
    assert_eq!((st_h, &j_h), (st_u, &j_u), "a hidden report");
    assert_eq!(st_h, StatusCode::NOT_FOUND);
    // The edge writes no report.
    let (st, j) = w
        .call(
            "PATCH",
            &format!("/v1/records/report/{rep}"),
            "coord_a",
            Some(json!({ "summary": "x", "version": 1 })),
        )
        .await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("record.module_only")
        ),
        "the edge updates no report: {j}"
    );
    let (st, j) = w
        .call(
            "POST",
            "/v1/records/report",
            "coord_a",
            Some(json!({ "occurrence_id": Uuid::now_v7() })),
        )
        .await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("record.module_only")
        ),
        "the edge creates no report: {j}"
    );
    // A section counts its score rows (one per pupil) for its readers.
    assert_eq!(w.open(rep, "coord_a").await.0, StatusCode::OK);
    let rows = w
        .ok(
            "GET",
            &format!("/v1/records/report_section?f.report_id={rep}"),
            "coord_a",
            None,
        )
        .await;
    let counts: Vec<&J> = rows["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["score_count"])
        .collect();
    assert_eq!(counts, [&json!(2)], "{rows}");
    // A guardian reads their child's report once signed, and nothing else: not another family's signed report,
    // and another agency lists nothing.
    w.ok("POST", &format!("/v1/reports/{rep}/sign"), "tutor", None)
        .await;
    w.ok(
        "POST",
        &format!("/v1/reports/{rep_b}/sign"),
        "tutor_b",
        None,
    )
    .await;
    assert_eq!(
        ids(&list("parent").await),
        [rep.to_string()],
        "the guardian's signed report"
    );
    let pc = w
        .ok("GET", "/v1/records/report/count?by=status", "parent", None)
        .await;
    assert_eq!(pc["by"]["status"], json!({ "signed": 1 }), "{pc}");
    let (st_g, j_g) = w
        .call(
            "GET",
            &format!("/v1/records/report/{rep_b}"),
            "parent",
            None,
        )
        .await;
    let (st_u, j_u) = w
        .call(
            "GET",
            &format!("/v1/records/report/{}", Uuid::now_v7()),
            "parent",
            None,
        )
        .await;
    assert_eq!((st_g, &j_g), (st_u, &j_u), "another family's signed report");
    assert!(ids(&list("other").await).is_empty(), "another agency");
    w.done().await;
}

/// KD3, D13 review: a section's score count is what its reader sees of the rows. In a pack where coordinators see
/// sections but no score rows, the coordinator counts none of a section's two rows, its author both.
#[tokio::test]
async fn a_section_counts_only_the_score_rows_its_reader_sees() {
    let m = without_conflicts(&[(
        "packs/tutoring/access/policies.cedar",
        "permit (principal in Role::\"coordinator\", action in [Action::\"view\", Action::\"edit\"], resource is ReportScore)",
        "permit (principal in Role::\"coordinator\", action == Action::\"edit\", resource is ReportScore)",
    )]);
    let Some(w) = world_on(m).await else { return };
    w.clock(at("2026-10-24T17:00:00Z")).await;
    let (_, rep) = w
        .session(
            w.site_a,
            "tutor",
            "child",
            &[
                ("tutor", "provider"),
                ("child", "beneficiary"),
                ("child2", "beneficiary"),
            ],
            "2026-10-24T16:00:00Z",
        )
        .await;
    assert_eq!(w.open(rep, "coord_a").await.0, StatusCode::OK);
    // Another open section of the same author, its row unscored too: it never counts on this one.
    let (_, other) = w
        .session(
            w.site_a,
            "tutor",
            "child",
            &[("tutor", "provider"), ("child", "beneficiary")],
            "2026-10-24T14:00:00Z",
        )
        .await;
    assert_eq!(w.open(other, "coord_a").await.0, StatusCode::OK);
    let count = |who: &str| {
        let w = &w;
        let who = who.to_string();
        async move {
            let rows = w
                .ok(
                    "GET",
                    &format!("/v1/records/report_section?f.report_id={rep}"),
                    &who,
                    None,
                )
                .await;
            let r = &rows["items"][0];
            (r["score_count"].clone(), r["unscored_count"].clone())
        }
    };
    let (scored, unscored) = count("tutor").await;
    assert!(
        unscored.as_i64() <= scored.as_i64(),
        "a section counts no unscored row of another section: {unscored} of {scored}"
    );
    assert_eq!(
        count("tutor").await,
        (json!(2), json!(2)),
        "the author counts every row unscored before scoring"
    );
    assert_eq!(
        count("coord_a").await,
        (json!(0), json!(0)),
        "a reader who sees no score row counts none, scored or not"
    );
    // D13 part 2: once the author scores one row, they count one unscored; the coordinator still none.
    let secs = w.sections(rep, "tutor").await;
    let rows = w.scores(&secs["tutor"], "tutor").await;
    let (st, j) = w
        .patch(
            "report_score",
            &rows[0]["id"],
            "tutor",
            json!({ "score": "secure" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        count("tutor").await,
        (json!(2), json!(1)),
        "the author counts one unscored row"
    );
    assert_eq!(
        count("coord_a").await,
        (json!(0), json!(0)),
        "the coordinator"
    );
    w.done().await;
}

/// KD3, D13 part 2 (G58, G61): a section takes up to three subjects of the agency's reference list (kind `subject`,
/// active: another kind or an archived one is refused, another agency's answers like an unknown id), how the session
/// felt (one of its options) and a comment; it carries its session's title as a label and the session's kind,
/// copied when the section opens, which its list filters on. Its unscored count follows the author's scoring.
#[tokio::test]
async fn a_section_names_its_subjects_feeling_and_session() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-10-24T17:00:00Z")).await;
    let (_, rep) = w
        .session(
            w.site_a,
            "tutor",
            "child",
            &[("tutor", "provider"), ("child", "beneficiary")],
            "2026-10-24T16:00:00Z",
        )
        .await;
    assert_eq!(w.open(rep, "coord_a").await.0, StatusCode::OK);
    let item = |tenant: Uuid, kind: &str, status: &str| {
        let (w, kind, status) = (&w, kind.to_string(), status.to_string());
        async move {
            let id = Uuid::now_v7();
            w.db.exec(&format!(
                "INSERT INTO ref_items (tenant_id, id, kind, code, label, status)
                 VALUES ('{tenant}', '{id}', '{kind}', '{kind}-{id}', 'Item {kind} {status}', '{status}')"
            ))
            .await;
            id
        }
    };
    let maths = item(w.tenant.0, "subject", "active").await;
    let french = item(w.tenant.0, "subject", "active").await;
    let level = item(w.tenant.0, "level", "active").await;
    let old = item(w.tenant.0, "subject", "archived").await;
    let other = Uuid::new_v4();
    w.db.add_tenant(TenantId(other), true).await;
    let foreign = item(other, "subject", "active").await;
    let sec = w.sections(rep, "tutor").await["tutor"].clone();
    // Copied at open: the session's kind (its default) and title.
    assert_eq!(
        (&sec["occurrence_kind"], &sec["occurrence_title"]),
        (&json!("tutorial"), &json!("Maths")),
        "copied at open: {sec}"
    );
    assert_eq!(sec["unscored_count"], json!(1), "{sec}");
    // Each slot: another kind or an archived subject is refused by its rule; another agency's subject answers
    // like an unknown id.
    let invalid = (
        StatusCode::UNPROCESSABLE_ENTITY,
        json!("report_section.subject_invalid"),
    );
    let missing = (StatusCode::NOT_FOUND, json!("field.ref_not_found"));
    for slot in ["subject_1_id", "subject_2_id", "subject_3_id"] {
        let answer = async |bad: Uuid| {
            w.patch("report_section", &sec["id"], "tutor", json!({ slot: bad }))
                .await
        };
        let try_set = async |bad: Uuid| {
            let (st, j) = answer(bad).await;
            (st, j["code"].clone())
        };
        assert_eq!(
            try_set(level).await,
            invalid,
            "{slot}: another kind is refused by its rule"
        );
        assert_eq!(
            try_set(old).await,
            invalid,
            "{slot}: an archived subject is refused by its rule"
        );
        // Another agency's subject: the very answer of an unknown id, status and whole body.
        let (st, j) = answer(Uuid::now_v7()).await;
        assert_eq!(
            (st, j["code"].clone()),
            missing,
            "{slot}: an unknown id: {j}"
        );
        assert_eq!(
            answer(foreign).await,
            (st, j),
            "{slot}: another agency's subject answers like an unknown id"
        );
    }
    let (st, j) = w
        .patch(
            "report_section",
            &sec["id"],
            "tutor",
            json!({ "feeling": "great" }),
        )
        .await;
    assert_eq!(
        st,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a feeling not offered: {j}"
    );
    let (st, j) = w
        .patch(
            "report_section",
            &sec["id"],
            "tutor",
            json!({
                "subject_1_id": maths,
                "subject_3_id": french,
                "feeling": "good",
                "comment": "A calm session.",
            }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let got = w.get("report_section", &sec["id"], "coord_a").await.1;
    assert_eq!(
        (
            &got["subject_1_id"],
            &got["subject_2_id"],
            &got["subject_3_id"],
            &got["feeling"],
            &got["comment"]
        ),
        (
            &json!(maths),
            &J::Null,
            &json!(french),
            &json!("good"),
            &json!("A calm session.")
        ),
        "{got}"
    );
    // A subject archived later stays on the section (its link is kept); a write that leaves it alone passes.
    w.db.exec(&format!(
        "UPDATE ref_items SET status = 'archived' WHERE id = '{maths}'"
    ))
    .await;
    let (st, j) = w
        .patch(
            "report_section",
            &sec["id"],
            "tutor",
            json!({ "feeling": "mixed" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "an untouched archived subject: {j}");
    // The list filters on the copied kind and the feeling.
    let n = |q: &str| {
        let (w, q) = (&w, q.to_string());
        async move {
            w.ok(
                "GET",
                &format!("/v1/records/report_section?{q}"),
                "coord_a",
                None,
            )
            .await["items"]
                .as_array()
                .unwrap()
                .len()
        }
    };
    assert_eq!(n("f.occurrence_kind=tutorial").await, 1);
    assert_eq!(n("f.occurrence_kind=meeting").await, 0);
    assert_eq!(n("f.feeling=mixed").await, 1);
    assert_eq!(n("f.feeling=good").await, 0);
    // Scoring the one row leaves none unscored (counts are read on lists).
    w.complete(&sec, "tutor").await;
    let got = w.sections(rep, "tutor").await["tutor"].clone();
    assert_eq!(
        (&got["score_count"], &got["unscored_count"]),
        (&json!(1), &json!(0)),
        "{got}"
    );
    // Handed in, the in-person form is frozen with the rest of the written fields (each went through as a draft).
    let (st, j) = w.command(&sec["id"], "hand_in", "tutor", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let mut seen = Vec::new();
    for body in [
        json!({ "subject_1_id": french }),
        json!({ "subject_2_id": french }),
        json!({ "subject_3_id": maths }),
        json!({ "feeling": "difficult" }),
        json!({ "comment": "Changed." }),
    ] {
        let (st, j) = w.patch("report_section", &sec["id"], "tutor", body).await;
        seen.push((st, j["code"].clone()));
    }
    assert_eq!(
        seen,
        vec![(StatusCode::CONFLICT, json!("report_section.locked")); 5],
        "the in-person form is frozen once handed in"
    );
    let calm = w.option("session_feeling", "calm").await;
    let aloud = w.option("report_work_done", "reading_aloud").await;
    for (f, v) in [("feeling_id", calm), ("activity_ids", json!([aloud]))] {
        let (st, j) = w
            .patch("report_section", &sec["id"], "tutor", json!({ f: v }))
            .await;
        assert_eq!(
            (st, code(&j)),
            (StatusCode::CONFLICT, "report_section.locked"),
            "{f} changes once handed in: {j}"
        );
    }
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
    // Nobody on the roster but the pupil: the session's own tutor writes it. None, where the agency lists a role nobody
    // has in it.
    let (_, lonely) = w
        .session(
            w.site_a,
            "tutor",
            "child",
            &[("child", "beneficiary")],
            "2026-11-02T16:00:00Z",
        )
        .await;
    let list = async |roles: J| {
        let k = &w.s.kernel;
        let admin = w.ctx("admin");
        k.set_tenant_setting(&admin, "report.section_roles", roles)
            .await
            .unwrap();
    };
    list(json!(["organiser"])).await;
    let (st, j) = w.open(lonely, "coord_a").await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::CONFLICT, "report_section.no_participant"),
        "{j}"
    );
    list(json!(["provider"])).await;
    let (st, j) = w.open(lonely, "coord_a").await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(j["items"][0]["author_id"], json!(w.id["tutor"]), "{j}");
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

/// The refused fields of a `command.field_required` answer, sorted.
fn required_fields(j: &J) -> Vec<String> {
    let mut out: Vec<String> = match j["errors"].as_array() {
        Some(es) => es
            .iter()
            .map(|e| e["params"]["field"].as_str().unwrap_or("?").to_string())
            .collect(),
        None => vec![j["params"]["field"].as_str().unwrap_or("?").to_string()],
    };
    out.sort();
    out
}

/// G-PCC-OPTION-FIELDS: what was done and how it felt may come from the agency's own lists. The hand-in takes either
/// answer, an empty list is none, and each field takes its own list only.
#[tokio::test]
async fn a_hand_in_takes_the_answers_of_the_agencys_lists() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-11-03T17:00:00Z")).await;
    let done = &w.option("report_work_done", "reading_aloud").await;
    let calm = &w.option("session_feeling", "calm").await;
    // Live throughout: refused for its list, not for being retired.
    let elsewhere = w.option("pair_end", "moved").await;
    let parts = [("tutor", "provider"), ("child", "beneficiary")];
    for (mode, old, new, left) in [
        (
            "in_person",
            "feeling",
            ("feeling_id", calm.clone()),
            json!(null),
        ),
        (
            "remote",
            "activities",
            ("activity_ids", json!([done])),
            json!([]),
        ),
    ] {
        let start = "2026-11-03T16:00:00Z";
        let (_, rep) = w
            .session_in(mode, w.site_a, "tutor", "child", &parts, start)
            .await;
        w.open(rep, "tutor").await;
        let sec = w.sections(rep, "tutor").await["tutor"].clone();
        w.complete(&sec, "tutor").await;
        let set = |b: J| w.patch("report_section", &sec["id"], "tutor", b);
        let flag = async || w.sections(rep, "tutor").await["tutor"]["_can"]["hand_in"].clone();
        let (st, j) = set(json!({ old: null, new.0: left })).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let (st, j) = w.command(&sec["id"], "hand_in", "tutor", json!({})).await;
        assert_eq!(
            (st, required_fields(&j), flag().await),
            (StatusCode::CONFLICT, vec![old.to_string()], json!(false)),
            "{mode}: neither answer is given: {j}"
        );
        let wrong = if old == "feeling" {
            elsewhere.clone()
        } else {
            json!([elsewhere])
        };
        let (_, j) = set(json!({ new.0: wrong })).await;
        assert_eq!(code(&j), "field.ref_not_found", "{mode}: another list: {j}");
        let again = new.1.clone();
        let (st, j) = set(json!({ new.0: new.1 })).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        assert_eq!(flag().await, json!(true), "{mode}: the flag reads the list");
        // Retired before the hand-in: the section keeps it, and takes it no more.
        let held = if old == "feeling" { calm } else { done };
        let path = format!(
            "/v1/commands/option_values/{}/archive",
            held.as_str().unwrap()
        );
        w.ok("POST", &path, "manager", Some(json!({ "inputs": {} })))
            .await;
        let (st, j) = w.command(&sec["id"], "hand_in", "tutor", json!({})).await;
        assert_eq!(
            st,
            StatusCode::OK,
            "{mode}: the agency's answer hands in: {j}"
        );
        let (_, rep) = w
            .session_in(
                mode,
                w.site_a,
                "tutor",
                "child",
                &parts,
                "2026-11-03T14:00:00Z",
            )
            .await;
        w.open(rep, "tutor").await;
        let next = w.sections(rep, "tutor").await["tutor"].clone();
        let late = json!({ new.0: again });
        let (_, j) = w.patch("report_section", &next["id"], "tutor", late).await;
        assert_eq!(
            code(&j),
            "field.ref_not_found",
            "{mode}: a retired value: {j}"
        );
    }
}

/// What a hand-in requires is each agency's own list per form: another on site leaves the forms by video and of a
/// meeting as they were, a meeting has its own whatever its mode, and the row's flag follows. A rating stays 1 to 5.
#[tokio::test]
async fn an_agency_chooses_what_each_form_requires() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-11-03T17:00:00Z")).await;
    let end = "2026-11-03T16:00:00Z";
    let mut secs = BTreeMap::new();
    for (form, mode, kind) in [
        ("on site", "in_person", "tutorial"),
        ("by video", "remote", "tutorial"),
        ("meeting on site", "in_person", "meeting"),
        ("meeting by video", "remote", "meeting"),
    ] {
        let parts = [("tutor", "provider")];
        let (_, rep) = w
            .session_in(mode, w.site_a, "tutor", "child", &parts, end)
            .await;
        w.open(rep, "tutor").await;
        let sec = w.sections(rep, "tutor").await["tutor"].clone();
        w.db.exec(&format!(
            "UPDATE report_sections SET occurrence_kind = '{kind}' WHERE id = '{}'",
            sec["id"].as_str().unwrap()
        ))
        .await;
        secs.insert(form, (rep, sec));
    }
    let asked = async |form: &str| {
        let (_, j) = w
            .command(&secs[form].1["id"], "hand_in", "tutor", json!({}))
            .await;
        required_fields(&j)
    };
    let today = ["comment", "feeling", "subject_1_id"];
    assert_eq!(asked("on site").await, today);
    assert_eq!(asked("by video").await.len(), 11);
    assert_eq!(asked("meeting on site").await, today);
    assert_eq!(asked("meeting by video").await, today);

    let set = async |key: &str, v: J| {
        let k = &w.s.kernel;
        k.set_tenant_setting(&w.ctx("admin"), key, v).await.unwrap();
    };
    set(
        "report.required_on_site",
        json!(["rating_overall", "subject_1_id", "comment"]),
    )
    .await;
    set(
        "report.required_for_meetings",
        json!(["summary", "rating_engagement"]),
    )
    .await;
    assert_eq!(
        asked("on site").await,
        ["comment", "rating_overall", "subject_1_id"],
        "OWN FORM: the agency's list on site"
    );
    assert_eq!(
        asked("by video").await.len(),
        11,
        "another form is untouched"
    );
    for form in ["meeting on site", "meeting by video"] {
        assert_eq!(
            asked(form).await,
            ["rating_engagement", "summary"],
            "MEETING FORM: {form} follows the meetings' list only"
        );
    }

    // Without how it felt, now optional, the session on site is handed in; a rating of 6 is none.
    let (rep, sec) = &secs["on site"];
    let six = json!({ "rating_overall": 6 });
    let (st, j) = w.patch("report_section", &sec["id"], "tutor", six).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{j}");
    let body = json!({ "rating_overall": 5, "subject_1_id": w.subject, "comment": "Fractions" });
    let (st, j) = w.patch("report_section", &sec["id"], "tutor", body).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let score = w.scores(sec, "tutor").await[0].clone();
    let secure = json!({ "score": "secure" });
    let (st, j) = w.patch("report_score", &score["id"], "tutor", secure).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let row = w.sections(*rep, "tutor").await["tutor"].clone();
    assert_eq!(
        row["_can"]["hand_in"],
        json!(true),
        "the flag follows: {row}"
    );
    let (st, j) = w.command(&sec["id"], "hand_in", "tutor", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
}

/// A pupil who did not come (G-PCW-13): nothing of the lesson is asked and nobody is scored, on site or by video, unless
/// the agency lists an answer for this case. The row's flag says what the write does, for each tutor of the session (the
/// second does not see the report, and their section holds no kind, as those opened before the copy). Settled as done
/// after all, the lesson's form is asked of a draft; a report already handed in stays so until staff send it back.
#[tokio::test]
async fn an_absent_pupils_report_asks_only_what_the_agency_lists() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-11-03T17:00:00Z")).await;
    let parts = [
        ("tutor", "provider"),
        ("tutor2", "provider"),
        ("child", "beneficiary"),
    ];
    let both = ["tutor", "tutor2"];
    let state = async |occ: Uuid, to: &str| {
        w.db.exec(&format!(
            "UPDATE occurrences SET status = '{to}' WHERE id = '{occ}'"
        ))
        .await;
    };
    let list = async |v: J| {
        let k = &w.s.kernel;
        k.set_tenant_setting(&w.ctx("admin"), "report.required_when_absent", v)
            .await
            .unwrap();
    };
    for (mode, end, lesson) in [
        ("in_person", "2026-11-03T12:00:00Z", 3),
        ("remote", "2026-11-03T16:00:00Z", 11),
    ] {
        let (occ, rep) = w
            .session_in(mode, w.site_a, "tutor", "child", &parts, end)
            .await;
        assert_eq!(w.open(rep, "tutor").await.0, StatusCode::OK);
        let all = w.sections(rep, "coord_a").await;
        let second = w.id["tutor2"];
        w.db.exec(&format!(
            "UPDATE report_sections SET occurrence_kind = NULL WHERE author_id = '{second}'"
        ))
        .await;
        let row = async |who: &'static str| {
            let (st, j) = w.get("report_section", &all[who]["id"], who).await;
            assert_eq!(st, StatusCode::OK, "{who}: {j}");
            j
        };
        assert_eq!(w.scores(&row("tutor").await, "tutor").await.len(), 1);
        // What the hand-in is refused for; the flag is off with it.
        let missing = async |who: &'static str| {
            let sec = row(who).await;
            let (_, j) = w.command(&sec["id"], "hand_in", who, json!({})).await;
            let asked = required_fields(&j);
            assert!(!asked.is_empty(), "{mode} {who}: {j}");
            assert_eq!(
                sec["_can"]["hand_in"],
                json!(false),
                "FLAG: {mode} {who} is asked {asked:?}"
            );
            asked
        };

        state(occ, "done").await;
        for who in both {
            assert_eq!(missing(who).await.len(), lesson, "{mode} {who}: the form");
        }

        state(occ, "beneficiary_absent").await;
        list(json!(["comment"])).await;
        for who in both {
            assert_eq!(
                missing(who).await,
                ["comment"],
                "{mode} {who}: the agency's list"
            );
        }

        list(json!([])).await;
        for who in both {
            assert_eq!(
                row(who).await["_can"]["hand_in"],
                json!(true),
                "FLAG: nothing is asked of {who}"
            );
        }
        let id = row("tutor").await["id"].clone();
        let (st, j) = w.command(&id, "hand_in", "tutor", json!({})).await;
        assert_eq!(st, StatusCode::OK, "NOTHING ASKED, {mode}: {j}");

        // It took place after all.
        state(occ, "done").await;
        assert_eq!(missing("tutor2").await.len(), lesson, "{mode}: again");
        assert_eq!(row("tutor").await["status"], "submitted");
        let (st, j) = w
            .command(
                &id,
                "send_back",
                "coord_a",
                json!({ "reason": "incomplete" }),
            )
            .await;
        assert_eq!(st, StatusCode::OK, "{j}");
        assert_eq!(missing("tutor").await.len(), lesson, "{mode}: sent back");
    }
}

/// G67: handing a section in requires the form of its session's delivery mode, copied onto the section when it is
/// opened. In person: a first subject, how it felt and a comment (none of the remote form). Remote: today's
/// ratings, the subject, the summary and the activities (none of the in-person form). A section that holds no mode
/// (opened before the copy) keeps the remote form. The row's `hand_in` flag follows the same fields.
#[tokio::test]
async fn hand_in_requires_the_form_of_the_session_mode() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-11-03T17:00:00Z")).await;
    let parts = [("tutor", "provider"), ("child", "beneficiary")];
    let mut remote_form: Vec<String> = RATINGS.iter().map(|r| r.to_string()).collect();
    remote_form.extend(["activities", "subject", "summary"].map(String::from));
    remote_form.sort();
    let in_person_form: Vec<String> = ["comment", "feeling", "subject_1_id"]
        .map(String::from)
        .to_vec();
    let flag = async |rep: Uuid| w.sections(rep, "tutor").await["tutor"]["_can"]["hand_in"].clone();
    let hand_in = async |sec: &J| w.command(&sec["id"], "hand_in", "tutor", json!({})).await;
    let fill_scores = async |sec: &J| {
        for s in w.scores(sec, "tutor").await {
            let (st, j) = w
                .patch(
                    "report_score",
                    &s["id"],
                    "tutor",
                    json!({ "score": "secure" }),
                )
                .await;
            assert_eq!(st, StatusCode::OK, "{j}");
        }
    };

    // In person: copied at open; the remote form alone is not enough, the in-person form alone is.
    let (_, rep) = w
        .session_in(
            "in_person",
            w.site_a,
            "tutor",
            "child",
            &parts,
            "2026-11-03T16:00:00Z",
        )
        .await;
    w.open(rep, "tutor").await;
    let sec = w.sections(rep, "tutor").await["tutor"].clone();
    assert_eq!(
        sec["occurrence_mode"], "in_person",
        "MODE COPY: the session's mode is copied at open: {sec}"
    );
    fill_scores(&sec).await;
    let (st, j) = hand_in(&sec).await;
    assert_eq!(
        (st, required_fields(&j)),
        (StatusCode::CONFLICT, in_person_form.clone()),
        "IN PERSON FORM: an in-person hand-in requires its own form: {j}"
    );
    assert_eq!(code(&j), "command.field_required", "{j}");
    let (st, j) = w
        .patch("report_section", &sec["id"], "tutor", form(json!({})))
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = hand_in(&sec).await;
    assert_eq!(
        required_fields(&j),
        in_person_form,
        "the remote form does not stand in: {j} ({st})"
    );
    // A blank comment is no comment.
    let (st, j) = w
        .patch("report_section", &sec["id"], "tutor", {
            let mut b = w.in_person(json!({}));
            b["comment"] = json!("  ");
            b
        })
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        flag(rep).await,
        json!(false),
        "FLAG: a blank comment keeps the flag off"
    );
    let (st, j) = hand_in(&sec).await;
    assert_eq!(
        (st, required_fields(&j)),
        (StatusCode::CONFLICT, vec!["comment".to_string()]),
        "IN PERSON COMMENT: a blank comment is handed in: {j}"
    );
    // The in-person form filled, with the remote form emptied again: handed in.
    let mut body = w.in_person(json!({ "subject": null, "summary": null, "activities": null }));
    for r in RATINGS {
        body[r] = J::Null;
    }
    let (st, j) = w.patch("report_section", &sec["id"], "tutor", body).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        flag(rep).await,
        json!(true),
        "the in-person form filled: the flag is on"
    );
    let (st, j) = hand_in(&sec).await;
    assert_eq!(
        (st, j["record"]["status"].as_str().or(j["status"].as_str())),
        (StatusCode::OK, Some("submitted")),
        "IN PERSON: the in-person form alone is handed in: {j}"
    );

    // Remote: the in-person form alone is not enough.
    let (_, rep) = w
        .session_in(
            "remote",
            w.site_a,
            "tutor",
            "child",
            &parts,
            "2026-11-03T16:00:00Z",
        )
        .await;
    w.open(rep, "tutor").await;
    let sec = w.sections(rep, "tutor").await["tutor"].clone();
    assert_eq!(sec["occurrence_mode"], "remote", "copied at open: {sec}");
    fill_scores(&sec).await;
    let (st, j) = w
        .patch(
            "report_section",
            &sec["id"],
            "tutor",
            w.in_person(json!({})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        flag(rep).await,
        json!(false),
        "REMOTE FORM: a remote hand-in skips its own form (the flag is on)"
    );
    let (st, j) = hand_in(&sec).await;
    assert_eq!(
        (st, required_fields(&j)),
        (StatusCode::CONFLICT, remote_form.clone()),
        "REMOTE FORM: a remote hand-in skips its own form: {j}"
    );

    // No mode copied (a section opened before the copy): the remote form, as before.
    let (_, rep) = w
        .session_in(
            "in_person",
            w.site_a,
            "tutor",
            "child",
            &parts,
            "2026-11-03T16:00:00Z",
        )
        .await;
    w.open(rep, "tutor").await;
    let sec = w.sections(rep, "tutor").await["tutor"].clone();
    w.db.exec(&format!(
        "UPDATE report_sections SET occurrence_mode = NULL WHERE id = '{}'",
        sec["id"].as_str().unwrap()
    ))
    .await;
    fill_scores(&sec).await;
    let (st, j) = w
        .patch(
            "report_section",
            &sec["id"],
            "tutor",
            w.in_person(json!({})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = hand_in(&sec).await;
    assert_eq!(
        (st, required_fields(&j)),
        (StatusCode::CONFLICT, remote_form),
        "NO MODE: a section with no mode skips the remote form: {j}"
    );
    w.done().await;
}

/// CR-1, CR-3: a meeting's participants, in the roles the agency lists for its type, each get a light rating row with
/// the report; whoever runs the meeting writes the report and rates nothing. Only the participant fills and completes
/// theirs, staff see that it is open but not what it holds until then, and the report counts those still open.
#[tokio::test]
async fn a_meeting_is_rated_by_the_participants_its_type_names() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-11-04T17:00:00Z")).await;
    let meeting = async |ty: &str, parts: &[(&str, &str)]| {
        let end = "2026-11-04T16:00:00Z";
        let (occ, rep) = w.session(w.site_a, "tutor", "child", parts, end).await;
        w.db.exec(&format!(
            "UPDATE occurrences SET kind = 'meeting', meeting_type = '{ty}' WHERE id = '{occ}'"
        ))
        .await;
        (occ, rep)
    };
    let rows = async |occ: Uuid, who: &str| {
        let path = format!("/v1/records/session_rating?f.occurrence_id={occ}&limit=100");
        let j = w.ok("GET", &path, who, None).await;
        let rows: BTreeMap<String, J> = j["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| (w.key_of(uuid(&r["party_id"])), r.clone()))
            .collect();
        rows
    };
    let complete = async |entity: &str, id: &J, who: &str| {
        let path = format!("/v1/records/{entity}/{}/complete", id.as_str().unwrap());
        w.call("POST", &path, who, Some(json!({ "inputs": {} })))
            .await
    };
    let pupils = [
        ("tutor", "provider"),
        ("child", "beneficiary"),
        ("child2", "beneficiary"),
    ];
    // As shipped nobody rates a meeting.
    let (plain_occ, plain) = meeting("welcome", &pupils).await;
    assert_eq!(w.open(plain, "tutor").await.0, StatusCode::OK);
    assert!(
        rows(plain_occ, "coord_a").await.is_empty(),
        "NONE BY DEFAULT"
    );

    let set = async |key: &str, v: J| {
        let k = &w.s.kernel;
        k.set_tenant_setting(&w.ctx("admin"), key, v).await.unwrap();
    };
    set("report.rated_by_welcome", json!(["beneficiary"])).await;
    set("report.rated_by_information", json!(["provider"])).await;
    let tutors = [
        ("tutor", "provider"),
        ("tutor2", "provider"),
        ("child", "beneficiary"),
    ];
    let (info_occ, info) = meeting("information", &tutors).await;
    let (st, j) = w.open(info, "tutor").await;
    assert_eq!(st, StatusCode::OK, "ANIMATOR rates nothing: {j}");
    let who: Vec<String> = rows(info_occ, "coord_a").await.into_keys().collect();
    assert_eq!(who, ["tutor2"], "ANIMATOR rates nothing");
    let who: Vec<String> = w.sections(info, "coord_a").await.into_keys().collect();
    assert_eq!(who, ["tutor"], "one report, by who runs it");

    let (occ, rep) = meeting("welcome", &pupils).await;
    for _ in 0..2 {
        assert_eq!(w.open(rep, "tutor").await.0, StatusCode::OK);
    }
    let all = rows(occ, "coord_a").await;
    let who: Vec<&String> = all.keys().collect();
    assert_eq!(who, ["child", "child2"], "one row each, once: {all:?}");
    let (own, other) = (all["child"]["id"].clone(), all["child2"]["id"].clone());

    let counts = async || {
        let s = w.sections(rep, "coord_a").await["tutor"].clone();
        let n = |f: &str| s[f].as_i64().unwrap();
        [
            n("rating_count"),
            n("open_rating_count"),
            n("feedback_count"),
        ]
    };
    assert_eq!(counts().await, [2, 2, 0]);
    // Theirs alone: another pupil's row is unknown, and nobody completes it for them, nor empty.
    let four = json!({ "rating": 4, "comment": "Clear" });
    let (st, _) = w.get("session_rating", &own, "child2").await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = w
        .patch("session_rating", &own, "coord_a", four.clone())
        .await;
    assert_ne!(st, StatusCode::OK, "not staff's to fill");
    let (st, j) = complete("session_rating", &own, "child").await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::CONFLICT, "command.field_required")
    );
    let (st, j) = w.patch("session_rating", &own, "child", four.clone()).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, _) = complete("session_rating", &own, "coord_a").await;
    assert_ne!(st, StatusCode::OK, "their own act");
    // Written, not completed: staff see an open row and nothing in it.
    for who in ["coord_a", "manager", "tutor"] {
        let seen = rows(occ, who).await;
        let seen = seen
            .get("child")
            .unwrap_or_else(|| panic!("{who}: {seen:?}"));
        let seen = (&seen["status"], &seen["rating"], &seen["comment"]);
        let open = (&json!("open"), &J::Null, &J::Null);
        assert_eq!(seen, open, "OPEN ROW MASKED for {who}");
    }
    let (st, j) = complete("session_rating", &own, "child").await;
    assert_eq!(st, StatusCode::OK, "{j}");
    for who in ["coord_a", "manager", "tutor"] {
        let seen = rows(occ, who).await["child"].clone();
        assert_eq!(seen["rating"], json!(4), "{who}: {seen}");
    }
    let three = json!({ "rating": 3 });
    let (st, _) = w.patch("session_rating", &own, "child", three).await;
    assert_eq!(st, StatusCode::CONFLICT, "complete is frozen");
    assert_eq!(counts().await, [2, 1, 0], "OPEN ONES COUNTED");
    // A list keeps the reports whose ratings are all in, or not.
    for (count, n) in [
        ("rating_count", 2),
        ("open_rating_count", 1),
        ("feedback_count", 0),
    ] {
        for (n, found) in [(n, 1), (n + 1, 0)] {
            let path = format!("/v1/records/report_section?f.report_id={rep}&f.{count}={n}");
            let j = w.ok("GET", &path, "coord_a", None).await;
            assert_eq!(
                j["items"].as_array().unwrap().len(),
                found,
                "FILTERED BY {count} {n}: {j}"
            );
        }
    }

    // The pupil's feedback counts once it is completed: a draft is the pupil's own.
    w.db.exec(&format!(
        "UPDATE occurrences SET status = 'done' WHERE id = '{occ}'"
    ))
    .await;
    let answers = json!({
        "occurrence_id": occ, "rating_overall": 5, "rating_manner": 5, "rating_clarity": 4,
        "rating_exercises": 4, "appreciation": "reading",
    });
    let path = "/v1/records/session_feedback";
    let (st, j) = w.call("POST", path, "child", Some(answers)).await;
    assert!(st.is_success(), "{j}");
    assert_eq!(counts().await, [2, 1, 0], "DRAFT FEEDBACK not counted");
    // Not even to its author, who reads the draft and, as staff of the site, the report.
    let (child, site) = (ActorId(w.id["child"]), w.site_a);
    w.db.bootstrap_member(w.tenant, child, site, "coordinator", &[site])
        .await;
    let read = w.sections(rep, "child").await["tutor"].clone();
    assert_eq!(
        read["feedback_count"],
        json!(0),
        "OWN DRAFT not counted: {read}"
    );
    let (st, k) = complete("session_feedback", &j["id"], "child").await;
    assert_eq!(st, StatusCode::OK, "{k}");
    assert_eq!(counts().await, [2, 1, 1]);

    // Nothing is filled once the meeting is cancelled.
    w.db.exec(&format!(
        "UPDATE occurrences SET status = 'cancelled' WHERE id = '{occ}'"
    ))
    .await;
    let (st, j) = w.patch("session_rating", &other, "child2", four).await;
    let frozen = (StatusCode::CONFLICT, "occurrence.cancelled");
    assert_eq!((st, code(&j)), frozen, "RATING FROZEN: {j}");
    // Nor is a row added for whoever joins after that.
    w.db.exec(&format!(
        "UPDATE occurrences SET status = 'cancelled' WHERE id = '{info_occ}'"
    ))
    .await;
    w.db.exec(&format!(
        "INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role) \
         SELECT tenant_id, gen_random_uuid(), occurrence_id, site_id, '{}', role \
         FROM participations WHERE occurrence_id = '{info_occ}' AND party_id = '{}'",
        w.id["tutor_b"], w.id["tutor2"]
    ))
    .await;
    let (st, j) = w.open(info, "tutor").await;
    assert_eq!((st, code(&j)), frozen, "NO RATING ROW after it: {j}");
    w.done().await;
}

/// The rating rows of a session its reader sees, by participant.
async fn ratings(w: &W, occ: Uuid, who: &str) -> BTreeMap<String, J> {
    let path = format!("/v1/records/session_rating?f.occurrence_id={occ}&limit=100");
    let j = w.ok("GET", &path, who, None).await;
    let rows = j["items"].as_array().unwrap().iter();
    rows.map(|r| (w.key_of(uuid(&r["party_id"])), r.clone()))
        .collect()
}

/// A meeting of `ty` run by `tutor`, over, its report not opened yet.
async fn meeting(w: &W, ty: &str, parts: &[(&str, &str)]) -> (Uuid, Uuid) {
    let end = "2026-11-04T16:00:00Z";
    let (occ, rep) = w.session(w.site_a, "tutor", "child", parts, end).await;
    w.db.exec(&format!(
        "UPDATE occurrences SET kind = 'meeting', meeting_type = '{ty}' WHERE id = '{occ}'"
    ))
    .await;
    (occ, rep)
}

/// A rating follows its session: whoever is taken off it is asked nothing until they are back, what they completed
/// stands, nobody rates a meeting put away, withheld or that they run, and a changed setting asks nobody both.
#[tokio::test]
async fn a_meetings_rating_follows_its_session() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-11-04T17:00:00Z")).await;
    let set = async |key: &str, v: J| {
        let k = &w.s.kernel;
        k.set_tenant_setting(&w.ctx("admin"), key, v).await.unwrap();
    };
    let everyone = json!(["beneficiary", "provider"]);
    set("report.rated_by_collective", everyone.clone()).await;
    let parts = [
        ("tutor", "provider"),
        ("tutor2", "provider"),
        ("child", "beneficiary"),
        ("child2", "beneficiary"),
    ];
    let opened = async || {
        let (occ, rep) = meeting(&w, "collective", &parts).await;
        assert_eq!(w.open(rep, "tutor").await.0, StatusCode::OK);
        (occ, rep)
    };
    let who = async |occ: Uuid| -> Vec<String> {
        ratings(&w, occ, "coord_a").await.into_keys().collect()
    };
    let authors =
        async |rep: Uuid| -> Vec<String> { w.sections(rep, "coord_a").await.into_keys().collect() };
    let write = async |id: &J, by: &str, rating: i64| {
        let (st, j) = w
            .patch("session_rating", id, by, json!({ "rating": rating }))
            .await;
        (st, code(&j).to_string())
    };
    let complete = async |id: &J, by: &str| {
        let path = format!(
            "/v1/records/session_rating/{}/complete",
            id.as_str().unwrap()
        );
        let (st, j) = w
            .call("POST", &path, by, Some(json!({ "inputs": {} })))
            .await;
        (st, code(&j).to_string())
    };
    let refused = |c: &str| (StatusCode::CONFLICT, c.to_string());
    let roster = async |occ: Uuid, off: bool| {
        let mut b = json!({ "party_id": w.id["child2"] });
        let mut path = format!("/v1/occurrences/{occ}/participants");
        let mut want = StatusCode::CREATED;
        if off {
            path += "/remove";
            want = StatusCode::OK;
        } else {
            b["role"] = json!("beneficiary");
        }
        let (st, j) = w.call("POST", &path, "coord_a", Some(b)).await;
        assert_eq!(st, want, "ROSTER {path}: {j}");
    };

    let (occ, rep) = opened().await;
    assert_eq!(who(occ).await, ["child", "child2", "tutor2"], "COLLECTIVE");
    // Read by its id: a substitute lists no report by a parent they cannot open.
    let counted = async |rep: Uuid, by: &str, author: &str| {
        let id = w.sections(rep, "coord_a").await[author]["id"].clone();
        let path = format!("/v1/records/report_section/{}", id.as_str().unwrap());
        let s = w.ok("GET", &path, by, None).await;
        [s["rating_count"].clone(), s["open_rating_count"].clone()]
    };
    assert_eq!(counted(rep, "coord_a", "tutor").await, [json!(3), json!(3)]);
    let id = ratings(&w, occ, "coord_a").await["child2"]["id"].clone();
    assert_eq!(write(&id, "child2", 4).await.0, StatusCode::OK);
    let status = async || ratings(&w, occ, "coord_a").await["child2"].clone();
    roster(occ, true).await;
    assert_eq!(status().await["status"], json!("removed"), "TAKEN OFF");
    assert_eq!(
        counted(rep, "coord_a", "tutor").await,
        [json!(2), json!(2)],
        "COUNTED once taken off"
    );
    assert_eq!(
        status().await["rating"],
        J::Null,
        "what they wrote is theirs"
    );
    let off = refused("session_rating.removed");
    assert_eq!(write(&id, "child2", 3).await, off, "RATED once taken off");
    assert_eq!(
        complete(&id, "child2").await.0,
        StatusCode::CONFLICT,
        "COMPLETED once taken off"
    );
    roster(occ, false).await;
    assert_eq!(status().await["status"], json!("open"), "PUT BACK");
    assert_eq!(complete(&id, "child2").await.0, StatusCode::OK);
    assert!(
        status().await["completed_at"].is_string(),
        "COMPLETED AT: when"
    );
    roster(occ, true).await;
    let kept = status().await;
    assert_eq!(
        (&kept["status"], &kept["rating"]),
        (&json!("complete"), &json!(4)),
        "COMPLETED STANDS"
    );

    // Whoever comes to run the meeting rates it no more; named before the report opens, they write one instead.
    let (occ, _) = opened().await;
    let sub = format!(
        "UPDATE occurrences SET substitute_id = '{}' WHERE id = ",
        w.id["tutor2"]
    );
    let id = ratings(&w, occ, "coord_a").await["tutor2"]["id"].clone();
    assert_eq!(write(&id, "tutor2", 4).await.0, StatusCode::OK);
    w.db.exec(&format!("{sub}'{occ}'")).await;
    let runs = refused("session_rating.runs_session");
    assert_eq!(write(&id, "tutor2", 3).await, runs, "SUBSTITUTE rates");
    assert_eq!(complete(&id, "tutor2").await, runs, "SUBSTITUTE completes");
    let (occ, rep) = meeting(&w, "collective", &parts).await;
    w.db.exec(&format!("{sub}'{occ}'")).await;
    assert_eq!(w.open(rep, "tutor").await.0, StatusCode::OK);
    assert_eq!(who(occ).await, ["child", "child2"], "SUBSTITUTE asked");
    assert_eq!(authors(rep).await, ["tutor", "tutor2"], "they write it");
    // They read their report and none of the ratings: its counts tell them nothing of those.
    assert_eq!(
        counted(rep, "coord_a", "tutor2").await,
        [json!(2), json!(2)]
    );
    assert!(ratings(&w, occ, "tutor2").await.is_empty());
    assert_eq!(
        counted(rep, "tutor2", "tutor2").await,
        [json!(0), json!(0)],
        "COUNTED UNSEEN"
    );

    // Put away with its session.
    let (occ, _) = opened().await;
    let id = ratings(&w, occ, "coord_a").await["child"]["id"].clone();
    assert_eq!(write(&id, "child", 4).await.0, StatusCode::OK);
    let archive = format!("UPDATE occurrences SET status = 'archived' WHERE id = '{occ}'");
    w.db.exec(&archive).await;
    let away = refused("occurrence.archived");
    assert_eq!(write(&id, "child", 3).await, away, "RATED once put away");
    assert_eq!(
        complete(&id, "child").await,
        away,
        "COMPLETED once put away"
    );

    // Out of sight with its report, for its participant too.
    let (occ, _) = opened().await;
    let id = ratings(&w, occ, "coord_a").await["child"]["id"].clone();
    let withhold = |v: &str| {
        format!("UPDATE session_ratings SET session_report = {v} WHERE occurrence_id = '{occ}'")
    };
    w.db.exec(&withhold("'withheld'")).await;
    for by in ["child", "tutor", "coord_a", "manager"] {
        let seen = ratings(&w, occ, by).await;
        assert!(seen.is_empty(), "WITHHELD, read by {by}: {seen:?}");
    }
    assert_eq!(
        write(&id, "child", 3).await.0,
        StatusCode::NOT_FOUND,
        "WITHHELD, written"
    );
    w.db.exec(&withhold("NULL")).await;
    assert_eq!(
        write(&id, "child", 4).await.0,
        StatusCode::OK,
        "back with it"
    );

    // The setting changed after the opening.
    let (occ, rep) = opened().await;
    set("report.rated_by_collective", json!([])).await;
    assert_eq!(w.open(rep, "tutor").await.0, StatusCode::OK);
    assert_eq!(authors(rep).await, ["tutor"], "A RATER writes no report");
    assert_eq!(who(occ).await, ["child", "child2", "tutor2"]);
    let (occ, rep) = opened().await;
    assert_eq!(authors(rep).await, ["tutor", "tutor2"]);
    set("report.rated_by_collective", everyone).await;
    assert_eq!(w.open(rep, "tutor").await.0, StatusCode::OK);
    assert_eq!(
        who(occ).await,
        ["child", "child2"],
        "AN AUTHOR rates nothing"
    );
    w.done().await;
}

/// Who reads a meeting's ratings, and that a rating is its participant's own act, from 1 to 5.
#[tokio::test]
async fn a_meetings_ratings_are_read_by_its_staff_alone() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-11-04T17:00:00Z")).await;
    let k = &w.s.kernel;
    let raters = json!(["beneficiary"]);
    k.set_tenant_setting(&w.ctx("admin"), "report.rated_by_welcome", raters)
        .await
        .unwrap();
    let parts = [
        ("tutor", "provider"),
        ("child", "beneficiary"),
        ("child2", "beneficiary"),
    ];
    let (occ, rep) = meeting(&w, "welcome", &parts).await;
    assert_eq!(w.open(rep, "tutor").await.0, StatusCode::OK);
    let at_b = ActorId(w.id["tutor_b"]);
    w.db.bootstrap_member(w.tenant, at_b, w.site_b, "coordinator", &[w.site_b])
        .await;
    let all = ratings(&w, occ, "tutor").await;
    let ids: Vec<J> = all.values().map(|r| r["id"].clone()).collect();
    assert_eq!(ids.len(), 2);
    for (by, sees, why) in [
        ("tutor", 2, "THE MEETING'S TUTOR"),
        ("coord_a", 2, "THE SITE'S COORDINATOR"),
        ("child", 1, "A PARTICIPANT"),
        ("tutor2", 0, "ANOTHER TUTOR"),
        ("tutor_b", 0, "RATINGS OF ANOTHER SITE"),
        ("parent", 0, "A GUARDIAN"),
    ] {
        assert_eq!(ratings(&w, occ, by).await.len(), sees, "{why}");
        // One by one too: a list narrowed to a meeting is empty anyway for who cannot open the meeting.
        let mut read = 0;
        for id in &ids {
            let (st, _) = w.get("session_rating", id, by).await;
            assert!(
                [StatusCode::OK, StatusCode::NOT_FOUND].contains(&st),
                "{why}: {st}"
            );
            read += usize::from(st == StatusCode::OK);
        }
        assert_eq!(read, sees, "{why}, BY ID");
    }
    let id = ratings(&w, occ, "child").await["child"]["id"].clone();
    let (st, j) = w
        .patch("session_rating", &id, "child", json!({ "rating": 6 }))
        .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "SIX: {j}");
    let (st, j) = w
        .patch("session_rating", &id, "child", json!({ "rating": 5 }))
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");

    // Support reads none, theirs as a participant included.
    let support = ActorId(w.id["child2"]);
    w.db.bootstrap_member(w.tenant, support, w.site_a, "support_reader", &[])
        .await;
    assert!(ratings(&w, occ, "child2").await.is_empty(), "SUPPORT");
    w.done().await;
}

/// CR-1: someone the agency lists hands a report in for its author, on the author's form; none by default. Who did is
/// kept beside the author, and neither of the two validates, returns or reopens it; once it goes back, the next
/// person to hand it in is the one held to that.
#[tokio::test]
async fn staff_the_agency_lists_hand_a_report_in_for_its_author() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-11-04T17:00:00Z")).await;
    let parts = [("tutor", "provider"), ("child", "beneficiary")];
    let end = "2026-11-04T16:00:00Z";
    let (_, rep) = w.session(w.site_a, "tutor", "child", &parts, end).await;
    assert_eq!(w.open(rep, "tutor").await.0, StatusCode::OK);
    let sec = w.sections(rep, "tutor").await["tutor"].clone();
    let id = sec["id"].clone();
    let run = async |c: &str, who: &str, inputs: J| w.command(&id, c, who, inputs).await;
    let seen = async |who: &str| w.get("report_section", &id, who).await.1;

    w.complete(&sec, "tutor").await;
    // As shipped the author alone hands in, whoever else may edit it.
    let may = seen("coord_a").await["_can"]["hand_in_for"].clone();
    assert_eq!(may, json!(false), "NOBODY BY DEFAULT, its flag");
    let (st, _) = run("hand_in_for", "coord_a", json!({})).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "NOBODY BY DEFAULT");

    let key = "report.handed_in_by";
    let k = &w.s.kernel;
    k.set_tenant_setting(&w.ctx("admin"), key, json!(["coordinator"]))
        .await
        .unwrap();
    // Its author, on staff too, hands it in as its author.
    let (tutor, site) = (ActorId(w.id["tutor"]), w.site_a);
    w.db.bootstrap_member(w.tenant, tutor, site, "coordinator", &[site])
        .await;
    let (st, j) = run("hand_in_for", "tutor", json!({})).await;
    let own = (StatusCode::CONFLICT, "report_section.own_hand_in");
    assert_eq!((st, code(&j)), own, "FOR SOMEONE ELSE: {j}");
    // The same form as the author's.
    let blank = json!({ "comment": null });
    let (st, j) = w.patch("report_section", &id, "coord_a", blank).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (_, j) = run("hand_in_for", "coord_a", json!({})).await;
    assert_eq!(required_fields(&j), ["comment"], "SAME FORM: {j}");
    let filled = json!({ "comment": "Written by the coordinator" });
    let (st, j) = w.patch("report_section", &id, "coord_a", filled).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = run("hand_in_for", "coord_a", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let s = seen("admin").await;
    let both = (&s["author_id"], &s["handed_in_by"]);
    assert_eq!(both, (&tutor_id(&w), &json!(w.id["coord_a"])), "KEPT: {s}");

    // Neither of the two judges it; another coordinator does.
    let back = json!({ "reason": "incomplete" });
    for (c, inputs) in [
        ("approve", json!({})),
        ("observe", json!({ "text": "Seen" })),
        ("send_back", back.clone()),
        ("discard", json!({})),
    ] {
        let may = seen("coord_a").await["_can"][c].clone();
        assert_eq!(may, json!(false), "FOUR EYES on {c}, its flag");
        let (st, j) = run(c, "coord_a", inputs).await;
        let own = (StatusCode::CONFLICT, "report_section.handed_in_by_you");
        assert_eq!((st, code(&j)), own, "FOUR EYES on {c}: {j}");
    }
    w.db.exec(&format!(
        "UPDATE report_sections SET author_id = '{}' WHERE id = '{}'",
        w.id["admin"],
        id.as_str().unwrap()
    ))
    .await;
    let (st, j) = run("approve", "admin", json!({})).await;
    let own = (StatusCode::CONFLICT, "report_section.own_section");
    assert_eq!((st, code(&j)), own, "THE AUTHOR neither: {j}");
    w.db.exec(&format!(
        "UPDATE report_sections SET author_id = '{}' WHERE id = '{}'",
        w.id["tutor"],
        id.as_str().unwrap()
    ))
    .await;
    let (st, j) = run("approve", "admin", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // The family reads the validated report, not who handed it in, by the record or its history.
    let read = seen("parent").await;
    assert_eq!(read["status"], json!("validated"), "{read}");
    assert_eq!(read["handed_in_by"], J::Null, "HIDDEN FROM FAMILIES");
    let path = format!("/v1/history/report_section/{}", id.as_str().unwrap());
    let h = w.ok("GET", &path, "parent", None).await.to_string();
    assert!(!h.contains("hand_in"), "HIDDEN IN THE HISTORY: {h}");
    let fix = json!({ "detail": "Name the chapters" });
    let (st, j) = run("reopen", "coord_a", fix.clone()).await;
    let own = (StatusCode::CONFLICT, "report_section.handed_in_by_you");
    assert_eq!((st, code(&j)), own, "FOUR EYES on reopen: {j}");
    let (st, j) = run("reopen", "admin", fix).await;
    assert_eq!(st, StatusCode::OK, "{j}");

    // Back to its author, who hands it in themself: the coordinator may validate this one.
    assert_eq!(
        seen("admin").await["handed_in_by"],
        J::Null,
        "CLEARED WHEN REOPENED"
    );
    // Sent back before validation: the same.
    for (c, who, inputs) in [
        ("hand_in_for", "coord_a", json!({})),
        ("send_back", "admin", back),
    ] {
        let (st, j) = run(c, who, inputs).await;
        assert_eq!(st, StatusCode::OK, "{c}: {j}");
    }
    let s = seen("admin").await;
    assert_eq!(s["handed_in_by"], J::Null, "CLEARED WHEN SENT BACK");
    // Given back by a roster change and handed in by its author: still not judged by who handed it in before.
    let (st, j) = run("hand_in_for", "coord_a", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    w.db.exec(&format!(
        "UPDATE report_sections SET status = 'draft' WHERE id = '{}'",
        id.as_str().unwrap()
    ))
    .await;
    let (st, j) = run("hand_in", "tutor", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = run("approve", "coord_a", json!({})).await;
    let own = (StatusCode::CONFLICT, "report_section.handed_in_by_you");
    assert_eq!((st, code(&j)), own, "STILL FOUR EYES: {j}");
    let (st, j) = run("approve", "admin", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // The family reads its author's own hand-in, as at every agency: only the ones made for them are left out.
    let h = w.ok("GET", &path, "parent", None).await;
    let read = |a: &str| {
        h["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["action"] == a)
            .count()
    };
    assert_eq!(
        (read("hand_in"), read("hand_in_for")),
        (1, 0),
        "THE AUTHOR'S HAND-IN IS READ: {h}"
    );
    w.done().await;
}

/// Rights over reports are the agency's (CR-5): its own policy set lets managers edit and a guardian read a report
/// handed in before anyone validated it, masks kept; its two role lists then say who validates and who reopens, among
/// the people that set lets edit. Neither list gives a right the policies do not, and nobody judges their own.
///
/// Three tests, each named `an_agency_chooses_who_validates_and_corrects_<part>` (1 Jan, orch #196): as one test it
/// took 172 s in a merge-run shard. Each part starts from its own world; together they assert what the one test did.
#[derive(PartialEq)]
enum Chooses {
    /// The agency's own set and lists: who validates, who reopens, never the author.
    Lists,
    /// A listed role opens nothing beyond its own scope.
    Scope,
    /// Another agency keeps what is shipped.
    Shipped,
}

async fn validates_and_corrects(part: Chooses) {
    let Some(w) = world().await else { return };
    let handed_in = async |w: &W, child: &str| {
        w.clock(at("2026-11-04T17:00:00Z")).await;
        let parts = [("tutor", "provider"), (child, "beneficiary")];
        let end = "2026-11-04T16:00:00Z";
        let (_, rep) = w.session(w.site_a, "tutor", child, &parts, end).await;
        assert_eq!(w.open(rep, "tutor").await.0, StatusCode::OK);
        let sec = w.sections(rep, "tutor").await["tutor"].clone();
        w.complete(&sec, "tutor").await;
        let (st, j) = w.command(&sec["id"], "hand_in", "tutor", json!({})).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        sec["id"].clone()
    };
    let set = async |w: &W, key: &str, v: J| {
        let k = &w.s.kernel;
        k.set_tenant_setting(&w.ctx("admin"), key, v).await.unwrap();
    };
    let can = async |w: &W, id: &J, who: &str, c: &str| {
        let (st, j) = w.get("report_section", id, who).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        j["_can"][c] == json!(true)
    };
    if part == Chooses::Shipped {
        // Another agency keeps what is shipped.
        let sec = handed_in(&w, "child").await;
        let (st, j) = w.command(&sec, "approve", "coord_a", json!({})).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        w.done().await;
        return;
    }
    let own_set = format!(
        "{}\n{}",
        w.s.manifest.policies,
        r#"
permit (principal in Role::"manager", action == Action::"edit", resource is ReportSection)
when { resource.tenant == principal.tenant };
permit (principal in Role::"parent", action == Action::"view", resource is ReportSection)
when { resource.tenant == principal.tenant && Role::"parent".children.contains(resource.beneficiary) && resource.status != "draft" };
"#
    );
    let k = &w.s.kernel;
    if part == Chooses::Scope {
        // A role opens nothing beyond its own scope: here the agency lists remote coordinators, whom its policies let edit
        // in their sites. The coordinator of site A holds that role at site B only, then at site A.
        let remote_edits = format!(
            "{own_set}\n{}",
            r#"
    permit (principal in Role::"remote_coordinator", action in [Action::"view", Action::"edit"], resource is ReportSection)
    when { resource.tenant == principal.tenant && resource.site in Role::"remote_coordinator".scope };
    "#
        );
        k.publish_policies(&w.ctx("admin"), &remote_edits)
            .await
            .unwrap();
        set(&w, "report.validated_by", json!(["remote_coordinator"])).await;
        let sec = handed_in(&w, "child").await;
        let a = ActorId(w.id["coord_a"]);
        for (site, opens) in [(w.site_b, false), (w.site_a, true)] {
            w.db.bootstrap_member(w.tenant, a, site, "remote_coordinator", &[site])
                .await;
            let flag = can(&w, &sec, "coord_a", "approve").await;
            assert_eq!(flag, opens, "FLAG, LISTED ELSEWHERE");
            let (st, j) = w.command(&sec, "approve", "coord_a", json!({})).await;
            assert_eq!(st == StatusCode::OK, opens, "LISTED ELSEWHERE: {j}");
            assert!(opens || st == StatusCode::FORBIDDEN, "{st} {j}");
        }
        w.done().await;
        return;
    }
    let fix = json!({ "detail": "Name the chapters" });
    let sec = handed_in(&w, "child").await;

    // As shipped: a listed role the policies do not let edit gains nothing from the list.
    assert!(!can(&w, &sec, "manager", "approve").await);
    let (st, _) = w.command(&sec, "approve", "manager", json!({})).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "NO WIDER than the policies");
    assert!(can(&w, &sec, "coord_a", "approve").await);
    let (st, _) = w.get("report_section", &sec, "parent").await;
    assert_eq!(st, StatusCode::NOT_FOUND, "not before it is validated");

    k.publish_policies(&w.ctx("admin"), &own_set).await.unwrap();
    let (st, j) = w.get("report_section", &sec, "parent").await;
    assert_eq!(st, StatusCode::OK, "a guardian reads it handed in: {j}");
    assert_eq!(j["author_id"], J::Null, "MASK KEPT: {j}");
    let (st, _) = w.command(&sec, "approve", "parent", json!({})).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "reading is no more than reading");

    // Managers alone validate, coordinators alone reopen: the flag and the write agree, both ways.
    set(&w, "report.validated_by", json!(["manager"])).await;
    set(&w, "report.corrected_by", json!(["coordinator"])).await;
    for (c, inputs) in [
        ("approve", json!({})),
        ("observe", json!({ "text": "Seen" })),
        ("send_back", json!({ "reason": "incomplete" })),
    ] {
        assert!(
            !can(&w, &sec, "coord_a", c).await,
            "FLAG follows the list: {c}"
        );
        let (st, j) = w.command(&sec, c, "coord_a", inputs).await;
        assert_eq!(st, StatusCode::FORBIDDEN, "NOT LISTED {c}: {j}");
        assert!(can(&w, &sec, "manager", c).await, "{c}");
    }
    // Never the author, listed or not.
    w.db.exec(&format!(
        "UPDATE report_sections SET author_id = '{}' WHERE id = '{}'",
        w.id["manager"],
        sec.as_str().unwrap()
    ))
    .await;
    let (st, j) = w.command(&sec, "approve", "manager", json!({})).await;
    let own = (StatusCode::CONFLICT, "report_section.own_section");
    assert_eq!((st, code(&j)), own, "FOUR EYES: {j}");
    w.db.exec(&format!(
        "UPDATE report_sections SET author_id = '{}' WHERE id = '{}'",
        w.id["tutor"],
        sec.as_str().unwrap()
    ))
    .await;
    let (st, j) = w.command(&sec, "approve", "manager", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, _) = w.command(&sec, "reopen", "manager", fix.clone()).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "the other list");
    let (st, j) = w.command(&sec, "reopen", "coord_a", fix).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // Back in the author's hands it is editable again, by a manager too under the agency's own set.
    let text = json!({ "summary": "Fractions, corrected" });
    let (st, j) = w.patch("report_section", &sec, "manager", text).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    w.done().await;
}

#[tokio::test]
async fn an_agency_chooses_who_validates_and_corrects_in_its_lists() {
    validates_and_corrects(Chooses::Lists).await;
}

#[tokio::test]
async fn an_agency_chooses_who_validates_and_corrects_within_a_scope() {
    validates_and_corrects(Chooses::Scope).await;
}

#[tokio::test]
async fn an_agency_chooses_who_validates_and_corrects_another_keeps_the_shipped() {
    validates_and_corrects(Chooses::Shipped).await;
}

/// Who reads a report on the short form (G-PCW-14): the pupil it is about, once validated (or as the agency sets it),
/// what it says of the lesson and never the note for staff or its author, in the row, a search or its history; a
/// guardian the message alone; another pupil nothing. The full form stays closed to pupils, and the short form takes no
/// answer of the full one.
#[tokio::test]
async fn a_pupil_reads_their_own_short_report_and_never_the_staff_note() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-11-04T19:00:00Z")).await;
    let parts = [("tutor", "provider"), ("child", "beneficiary")];
    let set = async |key: &str, v: J| {
        let k = &w.s.kernel;
        k.set_tenant_setting(&w.ctx("admin"), key, v).await.unwrap();
    };
    let open = async |end: &str| {
        let (_, rep) = w.session(w.site_a, "tutor", "child", &parts, end).await;
        assert_eq!(w.open(rep, "tutor").await.0, StatusCode::OK);
        w.sections(rep, "tutor").await["tutor"].clone()
    };
    let run = async |s: &J, cmd: &str, who: &str| {
        let (st, j) = w.command(&s["id"], cmd, who, json!({})).await;
        assert_eq!(st, StatusCode::OK, "{cmd}: {j}");
    };
    let read = async |s: &J, who: &str| w.get("report_section", &s["id"], who).await;
    let done = w.option("report_work_done", "reading_aloud").await;
    let answers = json!({
        "summary": "Fractions reviewed", "activity_ids": [done], "activities_other": "A game", "message_to_pupil": "Well done",
        "confidential_note": "Tired lately", "rating_understanding": 4, "rating_participation": 3, "rating_autonomy": 5
    });
    let write = async |s: &J| {
        let (st, j) = w
            .patch("report_section", &s["id"], "tutor", answers.clone())
            .await;
        assert_eq!(st, StatusCode::OK, "{j}");
    };

    // The full form, validated: closed to its pupil.
    let full = open("2026-11-04T10:00:00Z").await;
    w.complete(&full, "tutor").await;
    run(&full, "hand_in", "tutor").await;
    run(&full, "approve", "coord_a").await;
    assert_eq!(
        read(&full, "child").await.0,
        StatusCode::NOT_FOUND,
        "THE FULL FORM"
    );

    set("report.form", json!("short")).await;
    let own = open("2026-11-04T12:00:00Z").await;
    let subject = json!(w.subject.to_string());
    let felt = w.option("session_feeling", "calm").await;
    let mut off = json!({ "message_to_parent": "Hello", "progress": "on_track", "homework": "x", "next_steps": "x",
        "subject": "x", "activities": ["reading"], "cross_curricular": "x", "advice_to_pupil": "x", "comment": "x",
        "subject_1_id": subject, "subject_2_id": subject, "subject_3_id": subject, "feeling": "good",
        "feeling_id": felt });
    for r in RATINGS {
        if answers[r].is_null() {
            off[r] = json!(3);
        }
    }
    for (k, v) in off.as_object().unwrap() {
        let (st, j) = w
            .patch("report_section", &own["id"], "tutor", json!({ k: v }))
            .await;
        assert_eq!(
            (st, code(&j)),
            (StatusCode::CONFLICT, "report_section.not_on_form"),
            "OFF THE FORM, {k}: {j}"
        );
    }
    write(&own).await;
    assert_eq!(
        read(&own, "child").await.0,
        StatusCode::NOT_FOUND,
        "A DRAFT"
    );
    run(&own, "hand_in", "tutor").await;
    assert_eq!(
        read(&own, "child").await.0,
        StatusCode::NOT_FOUND,
        "NOT VALIDATED YET"
    );
    let seen_by_staff = json!({ "text": "Observed by staff" });
    let (st, j) = w
        .command(&own["id"], "observe", "coord_a", seen_by_staff)
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    run(&own, "approve", "coord_a").await;

    let (st, seen) = read(&own, "child").await;
    assert_eq!(st, StatusCode::OK, "THE PUPIL'S OWN: {seen}");
    for (k, v) in answers.as_object().unwrap() {
        if k != "confidential_note" {
            assert_eq!(&seen[k], v, "THE PUPIL READS {k}");
        }
    }
    let words = read(&own, "coord_a").await.1["activity_labels"].clone();
    assert_eq!(words.as_array().map(Vec::len), Some(1), "{words}");
    assert_eq!(seen["activity_labels"], words, "THE PUPIL READS THE WORDS");
    let theirs =
        |f: &str| f == "activity_labels" || f != "confidential_note" && !answers[f].is_null();
    let staff = read(&own, "coord_a").await.1;
    assert_eq!(staff["coordinator_observation"], json!("Observed by staff"));
    for hidden in HIDDEN_FROM_FAMILIES {
        if !theirs(hidden) {
            assert_eq!(seen[hidden], J::Null, "HIDDEN FROM THE PUPIL: {hidden}");
        }
    }
    assert!(!seen.to_string().contains("Tired"), "{seen}");
    assert_eq!(
        read(&own, "child2").await.0,
        StatusCode::NOT_FOUND,
        "ANOTHER PUPIL"
    );
    let (st, seen) = read(&own, "parent").await;
    assert_eq!(st, StatusCode::OK, "{seen}");
    assert_eq!(seen["message_to_pupil"], json!("Well done"));
    for (k, _) in answers.as_object().unwrap() {
        if k != "message_to_pupil" {
            assert_eq!(seen[k], J::Null, "HIDDEN FROM A PARENT: {k}");
        }
    }
    let words = &seen["activity_labels"];
    assert_eq!(words, &J::Null, "HIDDEN FROM A PARENT: the words");

    // A search finds it by what its reader sees; the history tells no more than the row.
    let found = async |who: &str, text: &str| {
        let q = format!("/v1/records/report_section?q={}", text.replace(' ', "%20"));
        let (st, j) = w.call("GET", &q, who, None).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        j["items"].as_array().unwrap().len()
    };
    assert_eq!(found("coord_a", "Fractions reviewed").await, 1);
    assert_eq!(found("child", "Fractions reviewed").await, 1);
    assert_eq!(
        found("parent", "Fractions reviewed").await,
        0,
        "A SEARCH TELLS A PARENT"
    );
    let path = format!("/v1/history/report_section/{}", own["id"].as_str().unwrap());
    let (st, h) = w.call("GET", &path, "child", None).await;
    assert_eq!(st, StatusCode::OK, "{h}");
    assert!(!h.to_string().contains("Tired"), "THE HISTORY: {h}");
    let entries = h["items"].as_array().unwrap();
    assert!(
        entries.iter().all(|e| e["inputs"].is_null()),
        "THE HISTORY: {h}"
    );

    // The agency may let pupils read as soon as it is handed in, or never; each report keeps what it opened with.
    set("report.pupil_reads_from", json!("submitted")).await;
    let early = open("2026-11-04T14:00:00Z").await;
    write(&early).await;
    assert_eq!(read(&early, "child").await.0, StatusCode::NOT_FOUND);
    run(&early, "hand_in", "tutor").await;
    assert_eq!(
        read(&early, "child").await.0,
        StatusCode::OK,
        "ONCE HANDED IN"
    );
    run(&early, "approve", "coord_a").await;
    assert_eq!(
        read(&early, "child").await.0,
        StatusCode::OK,
        "AND STILL once validated"
    );
    set("report.pupil_reads_from", json!("never")).await;
    let never = open("2026-11-04T16:00:00Z").await;
    write(&never).await;
    run(&never, "hand_in", "tutor").await;
    run(&never, "approve", "coord_a").await;
    assert_eq!(
        read(&never, "child").await.0,
        StatusCode::NOT_FOUND,
        "NEVER"
    );

    // A pupil who is also staff of the school reads their own report as its pupil does, and the others as staff.
    let child = ActorId(w.id["child"]);
    w.db.bootstrap_member(w.tenant, child, w.site_a, "coordinator", &[w.site_a])
        .await;
    let (st, seen) = read(&own, "child").await;
    assert_eq!(st, StatusCode::OK, "{seen}");
    assert_eq!(seen["summary"], answers["summary"], "{seen}");
    let listed = w.call("GET", "/v1/records/report_section", "child", None);
    let listed = listed.await.1["items"].clone();
    let rows = listed.as_array().unwrap();
    let find = |s: &J| rows.iter().find(|r| r["id"] == s["id"]).unwrap();
    for row in [&seen, find(&own)] {
        for hidden in ["confidential_note", "author_id", "coordinator_observation"] {
            assert_eq!(row[hidden], J::Null, "THE PUPIL, STAFF TOO, READS {hidden}");
        }
    }
    assert!(!find(&full)["author_id"].is_null(), "{listed}");
    let (st, h) = w.call("GET", &path, "child", None).await;
    assert_eq!(st, StatusCode::OK, "{h}");
    for told in ["Tired", "Observed"] {
        assert!(!h.to_string().contains(told), "THE HISTORY, STAFF TOO: {h}");
    }
    w.done().await;
}

/// The agency's form (`report.form`, G-PCW-14) is the one of the reports opened after it is set: one already open keeps
/// its own. The short form asks its three ratings, or what the agency lists, and no score; a pupil who did not come is
/// not rated on it, and what is written stays optional. The note for staff is no family's to read.
#[tokio::test]
async fn a_new_report_takes_the_agencys_form_and_keeps_it() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-11-04T19:00:00Z")).await;
    let parts = [("tutor", "provider"), ("child", "beneficiary")];
    let set = async |key: &str, v: J| {
        let k = &w.s.kernel;
        k.set_tenant_setting(&w.ctx("admin"), key, v).await.unwrap();
    };
    let open = async |mode: &str, end: &str| {
        let (occ, rep) = w
            .session_in(mode, w.site_a, "tutor", "child", &parts, end)
            .await;
        assert_eq!(w.open(rep, "tutor").await.0, StatusCode::OK);
        (occ, rep)
    };
    let row = async |rep: Uuid| w.sections(rep, "tutor").await["tutor"].clone();
    let hand_in = async |rep: Uuid| {
        let sec = row(rep).await;
        w.command(&sec["id"], "hand_in", "tutor", json!({})).await
    };
    let three =
        json!({ "rating_understanding": 4, "rating_participation": 3, "rating_autonomy": 5 });
    let codes = ["reading_aloud", "exercises", "a_game", "revision"];
    let done = w.options("report_work_done", &codes).await;

    let (first, before) = open("remote", "2026-11-04T10:00:00Z").await;
    set("report.form", json!("short")).await;
    assert_eq!(w.open(before, "tutor").await.0, StatusCode::OK);
    assert_eq!(
        row(before).await["form"],
        json!("full"),
        "AN OPEN REPORT KEEPS ITS FORM"
    );
    let (_, j) = hand_in(before).await;
    assert_eq!(
        required_fields(&j).len(),
        11,
        "the full form asks what it did: {j}"
    );
    // The short form's limit and its rule on absence are its own.
    let id = row(before).await["id"].clone();
    let (st, j) = w
        .patch(
            "report_section",
            &id,
            "tutor",
            json!({ "activity_ids": done }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "THE FULL FORM HAS NO LIMIT: {j}");
    w.db.exec(&format!(
        "UPDATE occurrences SET status = 'beneficiary_absent' WHERE id = '{first}'"
    ))
    .await;
    let (st, j) = w.patch("report_section", &id, "tutor", three.clone()).await;
    assert_eq!(st, StatusCode::OK, "THE FULL FORM IS AS IT WAS: {j}");
    w.db.exec(&format!(
        "UPDATE occurrences SET status = 'done' WHERE id = '{first}'"
    ))
    .await;
    // A report of before the forms is on the full one.
    w.db.exec(&format!(
        "UPDATE report_sections SET form = NULL WHERE report_id = '{before}'"
    ))
    .await;
    let (_, j) = hand_in(before).await;
    assert!(
        required_fields(&j).contains(&"rating_overall".to_owned()),
        "A REPORT WITHOUT A FORM ASKS THE FULL ONE: {j}"
    );

    for (mode, end) in [
        ("remote", "2026-11-04T12:00:00Z"),
        ("in_person", "2026-11-04T14:00:00Z"),
    ] {
        let (_, rep) = open(mode, end).await;
        let sec = row(rep).await;
        assert_eq!(sec["form"], json!("short"), "THE AGENCY'S FORM, {mode}");
        assert_eq!(sec["_can"]["hand_in"], json!(false));
        let (_, j) = hand_in(rep).await;
        let mut asked = required_fields(&j);
        asked.sort();
        let ratings = [
            "activity_ids",
            "rating_autonomy",
            "rating_participation",
            "rating_understanding",
        ];
        assert_eq!(asked, ratings, "SHORT FORM, {mode}: {j}");
        // What was worked on: a few words of one's own, or one to three of the agency's list.
        let set_done = |b: J| w.patch("report_section", &sec["id"], "tutor", b);
        let (st, j) = set_done(json!({ "activities_other": "A game" })).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let (_, j) = hand_in(rep).await;
        let mut asked = required_fields(&j);
        asked.sort();
        assert_eq!(asked, ratings[1..], "OWN WORDS ANSWER, {mode}: {j}");
        let (st, j) = set_done(three.clone()).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        assert_eq!(row(rep).await["score_count"], json!(0), "NO SCORE ROW");
        assert_eq!(
            row(rep).await["_can"]["hand_in"],
            json!(true),
            "NO SCORE ASKED"
        );
        if mode == "remote" {
            // Nor of a report opened while its rows still were, which may hold an empty one.
            w.db.exec(&format!(
            "UPDATE report_scores SET section_id = '{}' WHERE id = (SELECT id FROM report_scores WHERE score IS NULL LIMIT 1)",
            uuid(&sec["id"])
        ))
        .await;
            let old = row(rep).await;
            assert_eq!(old["unscored_count"], json!(1), "{old}");
            assert_eq!(
                old["_can"]["hand_in"],
                json!(true),
                "AN OLD EMPTY SCORE ROW"
            );
            w.db.exec(&format!(
                "DELETE FROM report_scores WHERE section_id = '{}'",
                uuid(&sec["id"])
            ))
            .await;
        }
        let (_, j) = set_done(json!({ "activity_ids": done })).await;
        assert_eq!(
            code(&j),
            "report_section.too_many_activities",
            "AT MOST THREE: {j}"
        );
        let (st, j) =
            set_done(json!({ "activity_ids": done[..3], "activities_other": null })).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        assert_eq!(row(rep).await["_can"]["hand_in"], json!(true), "the list");
        // What it asks is the agency's.
        set("report.required_short_form", json!(["message_to_pupil"])).await;
        let (_, j) = hand_in(rep).await;
        assert_eq!(required_fields(&j), ["message_to_pupil"], "{mode}: {j}");
        let long = json!({ "activities_other": "a".repeat(201) });
        let (st, j) = w.patch("report_section", &sec["id"], "tutor", long).await;
        assert_eq!(
            (st, code(&j)),
            (StatusCode::UNPROCESSABLE_ENTITY, "field.too_long"),
            "{j}"
        );
        let body = json!({
            "message_to_pupil": "Well done", "activities_other": "A game", "confidential_note": "Tired lately"
        });
        let (st, j) = w.patch("report_section", &sec["id"], "tutor", body).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let (st, j) = hand_in(rep).await;
        assert_eq!(st, StatusCode::OK, "{mode}: {j}");
        set(
            "report.required_short_form",
            json!([
                "activity_ids",
                "rating_understanding",
                "rating_participation",
                "rating_autonomy"
            ]),
        )
        .await;

        // Staff read the note; a parent of a validated report reads what is written for them, and no trace of it.
        let (st, j) = w.command(&sec["id"], "approve", "coord_a", json!({})).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        assert_eq!(j["confidential_note"], json!("Tired lately"));
        let (st, seen) = w.get("report_section", &sec["id"], "parent").await;
        assert_eq!(st, StatusCode::OK, "{seen}");
        assert_eq!(seen["message_to_pupil"], json!("Well done"));
        for hidden in [
            "confidential_note",
            "activity_ids",
            "activities_other",
            "rating_autonomy",
        ] {
            assert_eq!(seen[hidden], J::Null, "HIDDEN FROM A PARENT: {hidden}");
        }
    }

    // The pupil did not come: nothing is rated, what was rated before that was known is taken out, the rest may be
    // written, and it is handed in as it is.
    let (occ, rep) = open("remote", "2026-11-04T16:00:00Z").await;
    let id = row(rep).await["id"].clone();
    let write = |b: J| w.patch("report_section", &id, "tutor", b);
    let (st, j) = write(json!({ "rating_understanding": 1 })).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    w.db.exec(&format!(
        "UPDATE occurrences SET status = 'beneficiary_absent' WHERE id = '{occ}'"
    ))
    .await;
    for rating in [
        "rating_understanding",
        "rating_participation",
        "rating_autonomy",
    ] {
        let (st, j) = write(json!({ rating: 2 })).await;
        assert_eq!(
            (st, code(&j)),
            (StatusCode::CONFLICT, "report_section.pupil_absent"),
            "RATED WITHOUT THE PUPIL, {rating}: {j}"
        );
    }
    set(
        "report.required_when_absent",
        json!(["comment", "homework"]),
    )
    .await;
    set("report.required_short_when_absent", json!(["summary"])).await;
    let (_, j) = hand_in(rep).await;
    assert_eq!(
        required_fields(&j),
        ["summary"],
        "ASKED OF THE SHORT FORM, nobody there: {j}"
    );
    let (st, j) =
        write(json!({ "summary": "Nobody came", "confidential_note": "Second time" })).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (_, j) = hand_in(rep).await;
    assert_eq!(
        code(&j),
        "report_section.pupil_absent",
        "HANDED IN WITH A RATING OF BEFORE: {j}"
    );
    let (st, j) = write(json!({ "rating_understanding": null })).await;
    assert_eq!(st, StatusCode::OK, "TAKEN OUT: {j}");
    let (st, j) = hand_in(rep).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    w.done().await;
}

/// A report has one form, whoever joins it later; and only the kinds of session the agency lists take the short one,
/// a meeting never: it asks its own list and its scores.
#[tokio::test]
async fn a_report_has_one_form_and_a_meeting_its_own() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-11-04T19:00:00Z")).await;
    let parts = [("tutor", "provider"), ("child", "beneficiary")];
    let set = async |key: &str, v: J| {
        let k = &w.s.kernel;
        k.set_tenant_setting(&w.ctx("admin"), key, v).await.unwrap();
    };
    let session = async |end: &str| {
        w.session_in("remote", w.site_a, "tutor", "child", &parts, end)
            .await
    };
    let kind = async |occ: Uuid, kind: &str| {
        let sql = format!("UPDATE occurrences SET kind = '{kind}' WHERE id = '{occ}'");
        w.db.exec(&sql).await;
    };
    let forms = async |rep: Uuid| -> Vec<J> {
        assert_eq!(w.open(rep, "tutor").await.0, StatusCode::OK);
        let all = w.sections(rep, "coord_a").await;
        all.values().map(|s| s["form"].clone()).collect()
    };

    let (occ, rep) = session("2026-11-04T10:00:00Z").await;
    assert_eq!(forms(rep).await, [json!("full")]);
    set("report.form", json!("short")).await;
    w.part(occ, w.site_a, "tutor2", "provider").await;
    set("report.pupil_reads_from", json!("submitted")).await;
    assert_eq!(
        forms(rep).await,
        [json!("full"), json!("full")],
        "ONE FORM FOR THE REPORT"
    );
    let all = w.sections(rep, "coord_a").await;
    for s in all.values() {
        assert_eq!(
            s["pupil_reads_from"],
            json!("validated"),
            "ONE MOMENT TO READ IT FROM"
        );
    }

    let (occ, rep) = session("2026-11-04T12:00:00Z").await;
    kind(occ, "meeting").await;
    assert_eq!(
        forms(rep).await,
        [json!("full")],
        "A MEETING KEEPS ITS OWN FORM"
    );
    let sec = w.sections(rep, "tutor").await["tutor"].clone();
    set("report.required_for_meetings", json!([])).await;
    let (_, j) = w.command(&sec["id"], "hand_in", "tutor", json!({})).await;
    assert_eq!(code(&j), "report_section.incomplete", "ITS SCORES: {j}");

    set("report.short_form_kinds", json!(["field_event"])).await;
    let (_, rep) = session("2026-11-04T14:00:00Z").await;
    assert_eq!(
        forms(rep).await,
        [json!("full")],
        "A KIND THE AGENCY LEFT OUT"
    );
    let (occ, rep) = session("2026-11-04T16:00:00Z").await;
    kind(occ, "field_event").await;
    assert_eq!(forms(rep).await, [json!("short")]);
    w.done().await;
}

/// Staff ask the author of a report that is not handed in for it (G-PCW-16), one by one or in bulk: a message of its
/// own, and none twice within the agency's pause, which the row's flag tells. Only the roles the agency lists, in their
/// own schools, and never for a report already handed in.
#[tokio::test]
async fn staff_remind_an_author_and_not_twice_in_a_row() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-11-04T17:00:00Z")).await;
    let parts = [("tutor", "provider"), ("child", "beneficiary")];
    let mut secs = vec![];
    for end in ["10:00", "12:00", "14:00"] {
        let end = format!("2026-11-04T{end}:00Z");
        let (_, rep) = w.session(w.site_a, "tutor", "child", &parts, &end).await;
        assert_eq!(w.open(rep, "tutor").await.0, StatusCode::OK);
        secs.push((rep, w.sections(rep, "tutor").await["tutor"].clone()));
    }
    let id = |i: usize| secs[i].1["id"].clone();
    let remind = async |i: usize, who: &str| w.command(&id(i), "remind", who, json!({})).await;
    let set = async |key: &str, v: J| {
        let k = &w.s.kernel;
        k.set_tenant_setting(&w.ctx("admin"), key, v).await.unwrap();
    };
    let sent = async || {
        w.run_timers().await;
        w.sent("message.report.section_asked").await
    };
    let flag = async |i: usize| {
        let j = w.get("report_section", &id(i), "coord_a").await.1;
        j["_can"]["remind"].clone()
    };

    for who in ["tutor", "parent"] {
        let (st, j) = remind(0, who).await;
        assert_ne!(st, StatusCode::OK, "REMINDED BY {who}: {j}");
    }
    let end = "2026-11-04T16:00:00Z";
    let far = [("tutor_b", "provider"), ("child2", "beneficiary")];
    let (_, rep) = w.session(w.site_b, "tutor_b", "child2", &far, end).await;
    assert_eq!(w.open(rep, "tutor_b").await.0, StatusCode::OK);
    let far = w.sections(rep, "tutor_b").await["tutor_b"]["id"].clone();
    let (st, j) = w.command(&far, "remind", "coord_a", json!({})).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "another site: {j}");
    set("report.reminded_by", json!(["manager"])).await;
    let (st, j) = remind(0, "coord_a").await;
    assert_eq!(st, StatusCode::FORBIDDEN, "A ROLE NOT LISTED: {j}");
    set("report.reminded_by", json!(["coordinator"])).await;

    assert_eq!(flag(0).await, json!(true));
    let (st, j) = remind(0, "coord_a").await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let got = sent().await;
    assert_eq!(got.len(), 1, "THE AUTHOR IS ASKED: {got:?}");
    assert_eq!(got[0].0, w.id["tutor"]);
    // Within the pause nobody asks again, in bulk either: that row alone is refused.
    let lately = (StatusCode::CONFLICT, "report_section.reminded_lately");
    let (st, j) = remind(0, "coord_a").await;
    assert_eq!((st, code(&j)), lately, "TWICE IN A ROW: {j}");
    assert_eq!(flag(0).await, json!(false), "FLAG: asked lately");
    let items = json!({ "items": [{ "id": id(0) }, { "id": id(1) }] });
    let path = "/v1/bulk/report_section/remind";
    let (st, job) = w.call("POST", path, "coord_a", Some(items)).await;
    assert_eq!(st, StatusCode::ACCEPTED, "{job}");
    assert_eq!(sent().await.len(), 2, "one more, for the other report");
    // The pause is the agency's.
    set("report.remind_pause_minutes", json!(60)).await;
    w.clock(at("2026-11-04T18:01:00Z")).await;
    assert_eq!(flag(0).await, json!(true), "THE PAUSE IS OVER");
    let (st, j) = remind(0, "coord_a").await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(sent().await.len(), 3);
    // Handed in: nobody is asked for it.
    w.complete(&secs[2].1, "tutor").await;
    let (st, j) = w.command(&id(2), "hand_in", "tutor", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = remind(2, "coord_a").await;
    assert_eq!(st, StatusCode::CONFLICT, "HANDED IN: {j}");
    // ... even when it was asked for just before.
    let (st, j) = remind(1, "coord_a").await;
    assert_eq!(st, StatusCode::OK, "{j}");
    w.complete(&secs[1].1, "tutor").await;
    let (st, j) = w.command(&id(1), "hand_in", "tutor", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(sent().await.len(), 3, "ASKED FOR WHAT IS HANDED IN");
    // An author who is staff too asks nobody for their own: that would keep the others from asking.
    let (user, site) = (w.id["tutor"], w.site_a);
    w.db.bootstrap_member(
        w.tenant,
        kernel_api::ActorId(user),
        site,
        "coordinator",
        &[],
    )
    .await;
    w.clock(at("2026-11-04T20:00:00Z")).await;
    let (st, j) = remind(0, "tutor").await;
    let own = (StatusCode::CONFLICT, "report_section.own_section");
    assert_eq!((st, code(&j)), own, "THEIR OWN: {j}");
    let j = w.get("report_section", &id(0), "tutor").await.1;
    assert_eq!(j["_can"]["remind"], json!(false), "FLAG: their own");
    w.done().await;
}

/// An author who turned report reminders off is not written to when staff ask for their report: whoever asks is told so,
/// one by one and in bulk, the report counts as not asked for, and nobody else learns of the setting.
#[tokio::test]
async fn staff_learn_that_an_author_turned_reminders_off() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-11-04T17:00:00Z")).await;
    let mut ids = vec![];
    for (site, tutor, child, end) in [
        (w.site_a, "tutor", "child", "10:00"),
        (w.site_b, "tutor_b", "child2", "12:00"),
    ] {
        let parts = [(tutor, "provider"), (child, "beneficiary")];
        let end = format!("2026-11-04T{end}:00Z");
        let (_, rep) = w.session(site, tutor, child, &parts, &end).await;
        assert_eq!(w.open(rep, tutor).await.0, StatusCode::OK);
        ids.push(w.sections(rep, tutor).await[tutor]["id"].clone());
    }
    let remind = async |who: &str| w.command(&ids[0], "remind", who, json!({})).await;
    let sent = async || {
        w.run_timers().await;
        w.sent("message.report.section_asked").await
    };
    let choose = async |on: bool| {
        w.db.exec(&format!(
            "DELETE FROM notification_settings WHERE actor_id = '{0}'; \
             INSERT INTO notification_settings (tenant_id, id, actor_id, report_reminders) \
             VALUES ('{1}', '{2}', '{0}', {on})",
            w.id["tutor"],
            w.tenant.0,
            Uuid::new_v4(),
        ))
        .await;
    };
    choose(false).await;
    let off = (StatusCode::CONFLICT, "report_section.reminders_off");
    let (st, j) = remind("coord_a").await;
    assert_eq!((st, code(&j)), off, "ASKED IN SPITE OF THEIR SETTING: {j}");
    let row = w.get("report_section", &ids[0], "coord_a").await.1;
    assert_eq!(row["reminded_at"], J::Null, "SAID TO BE ASKED: {row}");
    assert_eq!(row["_can"]["remind"], json!(true), "THE ROW TELLS IT");
    // Who may not ask learns nothing of it.
    for who in ["tutor", "parent"] {
        let (st, j) = remind(who).await;
        assert_ne!(st, StatusCode::OK, "{j}");
        assert_ne!(code(&j), off.1, "TOLD OF THE SETTING: {who}");
    }
    // In bulk that line alone is refused, with the reason; the other author is written to.
    let items = json!({ "items": [{ "id": ids[0] }, { "id": ids[1] }] });
    let path = "/v1/bulk/report_section/remind";
    let (st, job) = w.call("POST", path, "admin", Some(items)).await;
    assert_eq!(st, StatusCode::ACCEPTED, "{job}");
    let got: Vec<_> = sent().await.into_iter().map(|m| m.0).collect();
    assert_eq!(got, [w.id["tutor_b"]], "IN BULK");
    let path = format!(
        "/v1/bulk/report_section/jobs/{}",
        job["id"].as_str().unwrap()
    );
    let (_, done) = w.call("GET", &path, "admin", None).await;
    assert!(done.to_string().contains(off.1), "WHY NOT, IN BULK: {done}");
    // Turned on again: asked at once, no pause was started.
    choose(true).await;
    let (st, j) = remind("coord_a").await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(sent().await.len(), 2, "ASKED AGAIN");
    w.done().await;
}

/// Who may read a report and not ask its author for it gets one refusal, whatever the author chose: a manager of the
/// shipped pack, who reads every report and changes none, and a coordinator where the agency lists managers only.
#[tokio::test]
async fn only_who_may_ask_learns_that_reminders_are_off() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-11-04T17:00:00Z")).await;
    let parts = [("tutor", "provider"), ("child", "beneficiary")];
    let end = "2026-11-04T10:00:00Z";
    let (_, rep) = w.session(w.site_a, "tutor", "child", &parts, end).await;
    assert_eq!(w.open(rep, "tutor").await.0, StatusCode::OK);
    let id = w.sections(rep, "tutor").await["tutor"]["id"].clone();
    let listed = async |roles: J| {
        let (k, by) = (&w.s.kernel, "report.reminded_by");
        k.set_tenant_setting(&w.ctx("admin"), by, roles)
            .await
            .unwrap();
    };
    for (who, roles) in [
        ("manager", json!(["coordinator"])),
        ("coord_a", json!(["manager"])),
    ] {
        listed(roles).await;
        let (st, _) = w.get("report_section", &id, who).await;
        assert_eq!(st, StatusCode::OK, "{who} reads it");
        for on in [false, true] {
            w.db.exec(&format!(
                "DELETE FROM notification_settings WHERE actor_id = '{0}'; \
                 INSERT INTO notification_settings (tenant_id, id, actor_id, report_reminders) \
                 VALUES ('{1}', '{2}', '{0}', {on})",
                w.id["tutor"],
                w.tenant.0,
                Uuid::new_v4(),
            ))
            .await;
            let (st, j) = w.command(&id, "remind", who, json!({})).await;
            assert_eq!(
                st,
                StatusCode::FORBIDDEN,
                "THE REFUSAL TELLS THE SETTING: {who}, {on}: {j}"
            );
            let items = json!({ "items": [{ "id": id }] });
            let path = "/v1/bulk/report_section/remind";
            let (st, job) = w.call("POST", path, who, Some(items)).await;
            if st == StatusCode::ACCEPTED {
                w.run_timers().await;
                let job = job["id"].as_str().unwrap();
                let path = format!("/v1/bulk/report_section/jobs/{job}");
                let (_, done) = w.call("GET", &path, who, None).await;
                assert!(
                    !done.to_string().contains("reminders_off"),
                    "THE REFUSAL TELLS THE SETTING, IN BULK: {who}: {done}"
                );
            } else {
                assert_eq!(st, StatusCode::FORBIDDEN, "IN BULK: {who}, {on}: {job}");
            }
        }
    }
    let sent = w.sent("message.report.section_asked").await;
    assert_eq!(sent.len(), 0, "SENT BY WHO MAY NOT ASK");
    w.done().await;
}

/// Staff delete a report not validated yet, one by one or in bulk (G-PCW-6): in their scope, never their own, by the
/// roles the agency lists. Its author and the family then read it like an unknown id, staff still see it, nothing opens
/// it again, and a validated one stays.
#[tokio::test]
async fn staff_delete_a_report_before_it_is_validated() {
    let Some(w) = world().await else { return };
    // The families of this agency read a report before it is validated: the case in which one could see it deleted.
    let own_set = format!(
        "{}\n{}",
        w.s.manifest.policies,
        r#"
permit (principal in Role::"parent", action == Action::"view", resource is ReportSection)
when { resource.tenant == principal.tenant && Role::"parent".children.contains(resource.beneficiary) };
"#
    );
    let k = &w.s.kernel;
    k.publish_policies(&w.ctx("admin"), &own_set).await.unwrap();
    w.clock(at("2026-11-04T17:00:00Z")).await;
    let parts = [("tutor", "provider"), ("child", "beneficiary")];
    let mut secs = vec![];
    for end in ["10:00", "12:00", "14:00", "16:00"] {
        let end = format!("2026-11-04T{end}:00Z");
        let (_, rep) = w.session(w.site_a, "tutor", "child", &parts, &end).await;
        assert_eq!(w.open(rep, "tutor").await.0, StatusCode::OK);
        secs.push((rep, w.sections(rep, "tutor").await["tutor"].clone()));
    }
    let id = |i: usize| secs[i].1["id"].clone();
    let status =
        async |i: usize| w.get("report_section", &id(i), "coord_a").await.1["status"].clone();
    let discard = async |i: usize, who: &str| w.command(&id(i), "discard", who, json!({})).await;

    // Its author, a coordinator of another site and a guardian delete nothing.
    let (st, j) = discard(0, "tutor").await;
    assert_ne!(st, StatusCode::OK, "NOT ITS AUTHOR: {j}");
    let end = "2026-11-04T16:00:00Z";
    let far = [("tutor_b", "provider"), ("child2", "beneficiary")];
    let (_, rep) = w.session(w.site_b, "tutor_b", "child2", &far, end).await;
    assert_eq!(w.open(rep, "tutor_b").await.0, StatusCode::OK);
    let far = w.sections(rep, "tutor_b").await["tutor_b"]["id"].clone();
    let (st, j) = w.command(&far, "discard", "coord_a", json!({})).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "another site: {j}");
    let (st, _) = discard(0, "parent").await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    // Nor staff the agency does not list.
    let key = "report.deleted_by";
    k.set_tenant_setting(&w.ctx("admin"), key, json!(["manager"]))
        .await
        .unwrap();
    let (st, j) = discard(0, "coord_a").await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "DELETED BY A ROLE NOT LISTED: {j}"
    );
    k.set_tenant_setting(&w.ctx("admin"), key, json!(["coordinator"]))
        .await
        .unwrap();
    // Nor one's own, even for a listed role.
    let author = async |i: usize, who: &str| {
        w.db.exec(&format!(
            "UPDATE report_sections SET author_id = '{}' WHERE id = '{}'",
            w.id[who],
            id(i).as_str().unwrap()
        ))
        .await;
    };
    author(0, "coord_a").await;
    let (st, j) = discard(0, "coord_a").await;
    let own = (StatusCode::CONFLICT, "report_section.own_section");
    assert_eq!((st, code(&j)), own, "FOUR EYES: {j}");
    author(0, "tutor").await;

    // A draft and one handed in; the validated one stays.
    for i in [1, 2] {
        w.complete(&secs[i].1, "tutor").await;
        let (st, j) = w.command(&id(i), "hand_in", "tutor", json!({})).await;
        assert_eq!(st, StatusCode::OK, "{j}");
    }
    let (st, j) = w.command(&id(2), "approve", "coord_a", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = discard(0, "coord_a").await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let items = json!({ "items": [{ "id": id(1) }, { "id": id(2) }] });
    let path = "/v1/bulk/report_section/discard";
    let (st, job) = w.call("POST", path, "coord_a", Some(items)).await;
    assert_eq!(st, StatusCode::ACCEPTED, "{job}");
    w.run_timers().await;
    let job = format!(
        "/v1/bulk/report_section/jobs/{}",
        job["id"].as_str().unwrap()
    );
    let j = w.ok("GET", &job, "coord_a", None).await;
    assert_eq!(j["results"][0]["outcome"], "ok", "{j}");
    assert_eq!(
        j["results"][1]["outcome"], "refused",
        "VALIDATED STAYS: {j}"
    );
    let now = [
        status(0).await,
        status(1).await,
        status(2).await,
        status(3).await,
    ];
    assert_eq!(now, ["deleted", "deleted", "validated", "draft"]);

    // Like an unknown id to its author and the family, in the list too; staff see it, and it is over.
    for i in [0, 1] {
        for who in ["tutor", "parent"] {
            let (st, j) = w.get("report_section", &id(i), who).await;
            assert_eq!(st, StatusCode::NOT_FOUND, "DELETED, READ by {who}: {j}");
            let seen = w.sections(secs[i].0, who).await;
            assert!(seen.is_empty(), "DELETED, LISTED for {who}: {seen:?}");
        }
        // One by one: a list of them by section is empty for whoever cannot see the section.
        let scores = w.scores(&secs[i].1, "coord_a").await;
        assert_eq!(scores.len(), 1);
        let (st, j) = w.get("report_score", &scores[0]["id"], "tutor").await;
        assert_eq!(st, StatusCode::NOT_FOUND, "DELETED, its scores: {j}");
        let text = json!({ "summary": "Again" });
        let (st, j) = w.patch("report_section", &id(i), "coord_a", text).await;
        assert_eq!(st, StatusCode::CONFLICT, "{j}");
        let (st, j) = discard(i, "coord_a").await;
        assert_eq!(st, StatusCode::CONFLICT, "{j}");
        // Nothing opens it again.
        let (st, j) = w.open(secs[i].0, "tutor").await;
        assert_eq!(st, StatusCode::OK, "{j}");
        assert_eq!(
            w.sections(secs[i].0, "coord_a").await.len(),
            1,
            "OPENED AGAIN"
        );
        assert_eq!(status(i).await, json!("deleted"));
    }
    // Nobody is reminded of it at its deadline: only the two drafts are still asked for (written beside the tutor, who
    // has reminders of their own: report_messages.rs).
    w.db.exec("UPDATE report_sections SET role = 'organiser'")
        .await;
    w.clock(at("2026-11-12T12:00:00Z")).await;
    w.run_timers().await;
    let late = w.sent("message.report.section_overdue").await;
    assert_eq!(late.len(), 2, "REMINDED of a deleted report: {late:?}");
    w.done().await;
}

/// A deleted report does not freeze its session: a pupil is taken off it and put back. Nobody
/// scores it.
#[tokio::test]
async fn people_join_and_leave_a_session_whose_report_was_deleted() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-11-04T17:00:00Z")).await;
    let parts = [
        ("tutor", "provider"),
        ("child", "beneficiary"),
        ("child2", "beneficiary"),
    ];
    let end = "2026-11-04T16:00:00Z";
    let (occ, rep) = w.session(w.site_a, "tutor", "child", &parts, end).await;
    assert_eq!(w.open(rep, "tutor").await.0, StatusCode::OK);
    let sec = w.sections(rep, "tutor").await["tutor"].clone();
    w.complete(&sec, "tutor").await;
    let (st, j) = w.command(&sec["id"], "hand_in", "tutor", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = w.command(&sec["id"], "discard", "coord_a", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let row = async || {
        let rows = w.scores(&sec, "coord_a").await;
        let of = json!(w.id["child2"]);
        rows.iter()
            .find(|s| s["beneficiary_id"] == of)
            .unwrap()
            .clone()
    };
    for (path, want, off) in [
        ("participants/remove", StatusCode::OK, true),
        ("participants", StatusCode::CREATED, false),
    ] {
        let mut b = json!({ "party_id": w.id["child2"] });
        if !off {
            b["role"] = json!("beneficiary");
        }
        let path = format!("/v1/occurrences/{occ}/{path}");
        let (st, j) = w.call("POST", &path, "coord_a", Some(b)).await;
        assert_eq!(st, want, "FROZEN by a deleted report: {path}: {j}");
        assert_eq!(row().await["removed_at"].is_string(), off, "{path}");
    }
    let (st, j) = w
        .patch(
            "report_score",
            &row().await["id"],
            "coord_a",
            json!({ "score": "excelling" }),
        )
        .await;
    let locked = (StatusCode::CONFLICT, "report_section.locked");
    assert_eq!((st, code(&j)), locked, "SCORED once deleted: {j}");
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
        .session_in(
            "remote",
            w.site_a,
            "tutor",
            "child",
            &parts,
            "2026-11-03T16:00:00Z",
        )
        .await;
    w.open(rep, "tutor").await;
    let sec = w.sections(rep, "tutor").await["tutor"].clone();
    let sid = sec["id"].clone();

    // Incomplete (a remote session's form): every field `hand_in` requires refused at once, one reason per field
    // (declared config, not code)
    // ...
    let (st, j) = w.command(&sid, "hand_in", "tutor", json!({})).await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::CONFLICT, "command.field_required"),
        "{j}"
    );
    let mut missing: Vec<String> = j["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["params"]["field"].as_str().unwrap().to_string())
        .collect();
    missing.sort();
    let mut want: Vec<String> = RATINGS.iter().map(|r| r.to_string()).collect();
    want.extend(["activities", "subject", "summary"].map(String::from));
    want.sort();
    assert_eq!(missing, want, "one refusal per required field: {j}");
    // ... an empty list of activities counts as missing; then, the form filled, an empty score row still refuses.
    let mut body = form(json!({}));
    body["activities"] = json!([]);
    w.patch("report_section", &sid, "tutor", body).await;
    let (st, j) = w.command(&sid, "hand_in", "tutor", json!({})).await;
    assert_eq!(
        (st, code(&j), &j["params"]["field"]),
        (
            StatusCode::CONFLICT,
            "command.field_required",
            &json!("activities")
        ),
        "{j}"
    );
    w.patch("report_section", &sid, "tutor", form(json!({})))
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
                // A reader without `view_internal` (a parent) gets the author masked.
                .map(|r| match r["author_id"].as_str() {
                    Some(_) => w.key_of(uuid(&r["author_id"])),
                    None => "(masked)".into(),
                })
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
    // Families read their child's section once it is validated, never before
    // (families_read_validated_sections_without_internal_fields covers the rest).
    assert_eq!(a["beneficiary_id"], json!(w.id["child"]), "{a}");
    w.complete(&a, "tutor").await;
    w.command(&a["id"], "hand_in", "tutor", json!({})).await;
    assert!(ids("parent").await.is_empty(), "handed in");
    assert_eq!(
        w.command(&a["id"], "approve", "coord_a", json!({})).await.0,
        StatusCode::OK
    );
    assert_eq!(
        ids("parent").await,
        ["(masked)"],
        "validated, author masked"
    );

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
    // The parent's digest holds only what they read: their child's site, with the validated section alone.
    let p = sites(&w.ok("GET", "/v1/report-digest", "parent", None).await);
    assert_eq!(p.keys().collect::<Vec<_>>(), [&sa], "parent digest sites");
    for k in ["overdue", "due_today", "returned", "awaiting_validation"] {
        assert_eq!(p[&sa][k], 0, "parent digest {k}: {}", p[&sa]);
    }
    for who in ["child", "referent"] {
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
    // ends 25 Oct 00:30 local, so it is due 26 Oct 00:30 local (23:30Z on the 25th): not due on the 25th. Each is
    // opened before it is due: one opened later is due from then.
    w.clock(at("2026-10-23T17:00:00Z")).await;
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
    // The deadline's reminder is for somebody who writes beside the tutor: the tutor's own section, still a draft on
    // another session, is asked for by the session's reminders (report_messages.rs), once its session says since when.
    // The first one, settled before that existed, has no such moment and keeps the deadline's.
    for (who, role) in [("tutor_b", "provider"), ("tutor2", "organiser")] {
        let parts = [(who, "provider"), ("child2", "beneficiary")];
        let (occ, rep) = w
            .session(w.site_b, who, "child2", &parts, "2026-11-05T16:00:00Z")
            .await;
        w.open(rep, who).await;
        w.db.exec(&format!(
            "UPDATE occurrences SET report_asked_at = '2026-11-05T16:00:00Z' WHERE id = '{occ}'; \
             UPDATE report_sections SET role = '{role}' WHERE report_id = '{rep}'"
        ))
        .await;
    }
    w.db.exec(&format!(
        "UPDATE occurrences SET has_report = true, report_asked_at = NULL \
         WHERE id = (SELECT occurrence_id FROM reports WHERE id = '{late}')"
    ))
    .await;
    // Past the deadlines (7 Nov 17:00 local): only the draft's author is reminded, once.
    w.clock(at("2026-11-07T16:01:00Z")).await;
    w.run_timers().await;
    w.run_timers().await;
    let sent = w.sent("message.report.section_overdue").await;
    let mut to: Vec<String> = sent.iter().map(|(to, _)| w.key_of(*to)).collect();
    to.sort();
    assert!(to.iter().any(|t| t == "tutor"), "SETTLED BEFORE: {sent:?}");
    assert_eq!(
        to,
        ["tutor", "tutor2"],
        "ONLY WHO WRITES BESIDE THE TUTOR: {sent:?}"
    );
    // the deadline as the agency's wall time and zone (k-timezone-badge part C): 16:00Z is 17:00 in Paris
    assert_eq!(sent[0].1["due_at"], "2026-11-07 17:00 (Europe/Paris)");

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
    // The admin holds two staff memberships (manager, the admin role, and coordinator): two notices a firing.
    assert_eq!(
        to,
        [
            "admin", "admin", "admin", "admin", "coord_a", "coord_a", "manager", "manager"
        ]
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

/// A session held in person is shown closed once every section on it is validated, and open again when one is reopened; one whose
/// report has no section, once it is signed (k-session-states).
#[tokio::test]
async fn a_session_is_closed_while_its_whole_report_is_validated() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-11-06T17:00:00Z")).await;
    let parts = [
        ("tutor", "provider"),
        ("tutor2", "provider"),
        ("child", "beneficiary"),
    ];
    let end = "2026-11-06T16:00:00Z";
    let (occ, rep) = w.session(w.site_a, "tutor", "child", &parts, end).await;
    let stage = async |occ: Uuid| {
        w.run_timers().await;
        let j = w
            .get("occurrence", &json!(occ.to_string()), "coord_a")
            .await
            .1;
        (j["status"].clone(), j["stage"].clone())
    };
    let (settled, shown) = stage(occ).await;
    assert_eq!(settled, shown, "a report still to write closes nothing");
    assert_eq!(w.open(rep, "tutor").await.0, StatusCode::OK);
    let mut ids = vec![];
    for who in ["tutor", "tutor2"] {
        let (_, j) = w
            .call("GET", "/v1/records/report_section?limit=100", who, None)
            .await;
        let mine = |s: &&J| uuid(&s["author_id"]) == w.id[who];
        let sec = j["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(mine)
            .unwrap()
            .clone();
        w.complete(&sec, who).await;
        let (st, j) = w.command(&sec["id"], "hand_in", who, json!({})).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        ids.push(sec["id"].clone());
    }
    let act = async |i: usize, command: &str, inputs: J| {
        let (st, j) = w.command(&ids[i], command, "coord_a", inputs).await;
        assert_eq!(st, StatusCode::OK, "{command}: {j}");
    };
    // Who came is corrected until then, and again once a section is reopened.
    let of_child = format!(
        "/v1/records/participation?f.occurrence_id={occ}&f.party_id={}",
        w.id["child"]
    );
    let row = w.call("GET", &of_child, "coord_a", None).await.1["items"][0]["id"].clone();
    let came = async |who: &str, attendance: &str| {
        let set = json!({ "attendance": attendance });
        let (st, j) = w.patch("participation", &row, who, set).await;
        (st, code(&j).to_string())
    };
    act(0, "approve", json!({})).await;
    assert_eq!(
        stage(occ).await.1,
        settled,
        "one of two sections validated closes nothing"
    );
    let (st, c) = came("coord_a", "late").await;
    assert_eq!(st, StatusCode::OK, "before it closes: {c}");
    // The pupil came after all: the session took place.
    let (settled, _) = stage(occ).await;
    assert_eq!(settled, json!("done"));
    act(1, "approve", json!({})).await;
    let closed = (settled.clone(), json!("closed"));
    assert_eq!(
        stage(occ).await,
        closed,
        "its whole report is validated, and its outcome kept"
    );
    assert_eq!(
        came("coord_a", "present").await,
        (
            StatusCode::CONFLICT,
            "participation.session_closed".to_string()
        ),
        "A CLOSED SESSION LETS STAFF CHANGE WHO CAME"
    );
    act(1, "reopen", json!({ "detail": "Name the chapters" })).await;
    assert_eq!(
        stage(occ).await.1,
        settled,
        "a section reopened opens the session again"
    );
    let (st, c) = came("coord_a", "present").await;
    assert_eq!(st, StatusCode::OK, "once a section is reopened: {c}");

    // No section: the signature closes it.
    let (occ, rep) = w
        .session(
            w.site_a,
            "tutor",
            "child2",
            &[("tutor", "provider")],
            "2026-11-05T16:00:00Z",
        )
        .await;
    let (settled, shown) = stage(occ).await;
    assert_eq!(settled, shown, "a report not signed closes nothing");
    w.ok(
        "POST",
        &format!("/v1/reports/{rep}/sign"),
        "tutor",
        Some(json!({})),
    )
    .await;
    assert_eq!(stage(occ).await.1, json!("closed"), "its report is signed");
    // Nobody validated it, and a signature is never taken back: staff still correct who came.
    let of = format!("/v1/records/participation?f.occurrence_id={occ}");
    let row = w.call("GET", &of, "coord_a", None).await.1["items"][0]["id"].clone();
    let set = json!({ "attendance": "late" });
    let (st, j) = w.patch("participation", &row, "coord_a", set).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "A SIGNATURE ALONE SETTLES WHO CAME: {j}"
    );

    // An agency without the reporting module has no section to read: the signature is all there is.
    let k = &w.s.kernel;
    let on = json!(["scheduling"]);
    k.set_tenant_setting(&w.ctx("admin"), "modules.enabled", on)
        .await
        .unwrap();
    let (occ, rep) = w
        .session(
            w.site_a,
            "tutor",
            "child2",
            &[("tutor", "provider")],
            "2026-11-04T16:00:00Z",
        )
        .await;
    stage(occ).await;
    w.ok(
        "POST",
        &format!("/v1/reports/{rep}/sign"),
        "tutor",
        Some(json!({})),
    )
    .await;
    assert_eq!(
        stage(occ).await.1,
        json!("closed"),
        "signed, with no reporting module"
    );
    let of = format!("/v1/records/participation?f.occurrence_id={occ}");
    let row = w.call("GET", &of, "coord_a", None).await.1["items"][0]["id"].clone();
    let set = json!({ "attendance": "late" });
    let (st, j) = w.patch("participation", &row, "coord_a", set).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "A SIGNATURE SETTLES IT WITH NO REPORTING MODULE: {j}"
    );
}

/// A remote session goes on showing its outcome once its report is validated, for that is where staff read who was
/// absent; the same report closes the session held in person (k-remote-session-stage).
#[tokio::test]
async fn a_remote_session_keeps_its_outcome_shown() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-11-06T17:00:00Z")).await;
    let parts = [("tutor", "provider"), ("child", "beneficiary")];
    for (mode, end, closes) in [
        ("in_person", "2026-11-06T16:00:00Z", true),
        ("remote", "2026-11-05T16:00:00Z", false),
    ] {
        let (occ, rep) = w
            .session_in(mode, w.site_a, "tutor", "child", &parts, end)
            .await;
        w.run_timers().await;
        assert_eq!(w.open(rep, "tutor").await.0, StatusCode::OK);
        let all = w.sections(rep, "coord_a").await;
        let sec = all.values().next().unwrap().clone();
        w.complete(&sec, "tutor").await;
        for (command, who) in [("hand_in", "tutor"), ("approve", "coord_a")] {
            let (st, j) = w.command(&sec["id"], command, who, json!({})).await;
            assert_eq!(st, StatusCode::OK, "{command}: {j}");
        }
        w.run_timers().await;
        let id = json!(occ.to_string());
        let j = w.get("occurrence", &id, "coord_a").await.1;
        assert_eq!(
            j["stage"] == json!("closed"),
            closes,
            "THE OUTCOME IS HIDDEN, {mode}: {} shown {}",
            j["status"],
            j["stage"]
        );
        assert!(closes || j["stage"] == j["status"], "{j}");
    }
    // A report with no section is validated by its signature.
    for (mode, end, closes) in [
        ("in_person", "2026-11-04T16:00:00Z", true),
        ("remote", "2026-11-03T16:00:00Z", false),
    ] {
        let only = [("tutor", "provider")];
        let (occ, rep) = w
            .session_in(mode, w.site_a, "tutor", "child2", &only, end)
            .await;
        w.run_timers().await;
        let sign = format!("/v1/reports/{rep}/sign");
        w.ok("POST", &sign, "tutor", Some(json!({}))).await;
        w.run_timers().await;
        let id = json!(occ.to_string());
        let j = w.get("occurrence", &id, "coord_a").await.1;
        assert_eq!(
            j["stage"] == json!("closed"),
            closes,
            "A SIGNATURE HIDES THE OUTCOME, {mode}: {} shown {}",
            j["status"],
            j["stage"]
        );
    }
    w.done().await;
}

/// Remote sessions closed under the earlier rule show their outcome once the migration ran, in the shared tables and in
/// an own schema; those held in person, and a call still to launch, keep their mark. The test's database owner passes
/// row-level security by, so the tenant the script sets for each agency is not proven here.
#[tokio::test]
async fn remote_sessions_closed_before_show_their_outcome_again() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let (_, script) = kernel::migrate::MIGRATIONS
        .iter()
        .find(|(n, _)| n.ends_with("_remote_sessions_closed.sql"))
        .expect("the migration");
    let [shared, own] = [0; 2].map(|_| TenantId(Uuid::new_v4()));
    for t in [shared, own] {
        db.add_tenant(t, true).await;
    }
    db.exec(&format!(
        "SELECT kernel_create_tenant_schema('t_closed');
         UPDATE tenants SET placement = 'own_schema', schema_name = 't_closed' WHERE id = '{}'",
        own.0
    ))
    .await;
    let places = [("public", shared), ("t_closed", own)];
    for (schema, t) in places {
        for (title, mode, status, phase) in [
            ("a", "remote", "missed", "closed"),
            ("b", "in_person", "done", "closed"),
            ("c", "remote", "in_progress", "to_launch"),
        ] {
            let [id, site, tutor, child] = [0; 4].map(|_| Uuid::new_v4());
            db.exec(&format!(
                "INSERT INTO {schema}.occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, status, title,
                   starts_at, ends_at, delivery_mode, kind, phase)
                 VALUES ('{}', '{id}', '{site}', '{tutor}', '{child}', '{status}', '{title}', '2026-11-02T16:00:00Z',
                   '2026-11-02T17:00:00Z', '{mode}', 'tutorial', '{phase}')",
                t.0
            ))
            .await;
        }
    }
    db.exec(script).await;
    db.exec(script).await;
    for (schema, t) in places {
        db.exec(&format!(
            "DO $$ BEGIN IF (SELECT string_agg(title || '=' || stage, ' ' ORDER BY title) FROM {schema}.occurrences
               WHERE tenant_id = '{}') IS DISTINCT FROM 'a=missed b=closed c=to_launch'
             THEN RAISE EXCEPTION 'STILL CLOSED in {schema}'; END IF; END $$",
            t.0
        ))
        .await;
    }
}

/// A session held in person alone is settled by its validated report: on a remote one, whose attendance says how it ended,
/// staff still correct who came.
#[tokio::test]
async fn a_remote_session_is_not_settled_by_its_report() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-11-06T17:00:00Z")).await;
    let parts = [("tutor", "provider"), ("child", "beneficiary")];
    let end = "2026-11-06T16:00:00Z";
    let (occ, rep) = w
        .session_in("remote", w.site_a, "tutor", "child", &parts, end)
        .await;
    assert_eq!(w.open(rep, "tutor").await.0, StatusCode::OK);
    let all = w.sections(rep, "coord_a").await;
    assert_eq!(all.len(), 1, "its one section");
    let sec = all.into_values().next().unwrap();
    w.complete(&sec, "tutor").await;
    for (command, who) in [("hand_in", "tutor"), ("approve", "coord_a")] {
        let (st, j) = w.command(&sec["id"], command, who, json!({})).await;
        assert_eq!(st, StatusCode::OK, "{command}: {j}");
    }
    w.run_timers().await;
    let now = w.sections(rep, "coord_a").await.into_values().next();
    assert_eq!(now.unwrap()["status"], json!("validated"));
    let of_child = format!(
        "/v1/records/participation?f.occurrence_id={occ}&f.party_id={}",
        w.id["child"]
    );
    let row = w.call("GET", &of_child, "coord_a", None).await.1["items"][0]["id"].clone();
    let set = json!({ "attendance": "late" });
    let (st, j) = w.patch("participation", &row, "coord_a", set).await;
    let what = "A REMOTE SESSION IS SETTLED BY ITS REPORT";
    assert_eq!(st, StatusCode::OK, "{what}: {j}");
    w.done().await;
}

/// The sessions in person whose report staff had validated before are marked so by the migration, in every placement; those
/// closed by a signature alone, and those still open, are not.
#[tokio::test]
async fn sessions_validated_before_are_marked_so() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let (_, script) = kernel::migrate::MIGRATIONS
        .iter()
        .find(|(n, _)| n.ends_with("_report_review.sql"))
        .expect("the migration");
    let [shared, own] = [0; 2].map(|_| TenantId(Uuid::new_v4()));
    for t in [shared, own] {
        db.add_tenant(t, true).await;
    }
    db.exec(&format!(
        "SELECT kernel_create_tenant_schema('t_review');
         UPDATE tenants SET placement = 'own_schema', schema_name = 't_review' WHERE id = '{}'",
        own.0
    ))
    .await;
    let places = [("public", shared), ("t_review", own)];
    for (schema, t) in places {
        for (title, phase, section) in [
            ("a", "'closed'", Some("validated")),
            ("b", "'closed'", None),
            ("c", "NULL", Some("validated")),
        ] {
            let [id, site, tutor, child] = [0; 4].map(|_| Uuid::new_v4());
            db.exec(&format!(
                "INSERT INTO {schema}.occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, status, title,
                   starts_at, ends_at, delivery_mode, kind, phase)
                 VALUES ('{}', '{id}', '{site}', '{tutor}', '{child}', 'done', '{title}', '2026-11-02T16:00:00Z',
                   '2026-11-02T17:00:00Z', 'in_person', 'tutorial', {phase})",
                t.0
            ))
            .await;
            let Some(status) = section else { continue };
            db.exec(&format!(
                "SET LOCAL session_replication_role = replica;
                 INSERT INTO {schema}.report_sections (tenant_id, id, report_id, occurrence_id, site_id, author_id,
                   beneficiary_id, role, status, due_at)
                 VALUES ('{}', '{}', '{}', '{id}', '{site}', '{tutor}', '{child}', 'provider', '{status}', now())",
                t.0,
                Uuid::new_v4(),
                Uuid::new_v4()
            ))
            .await;
        }
    }
    db.exec(script).await;
    db.exec(script).await;
    for (schema, t) in places {
        db.exec(&format!(
            "DO $$ BEGIN IF (SELECT string_agg(title, ' ' ORDER BY title) FROM {schema}.occurrences
               WHERE tenant_id = '{}' AND report_review = 'validated') IS DISTINCT FROM 'a'
             THEN RAISE EXCEPTION 'VALIDATED BEFORE in {schema}'; END IF; END $$",
            t.0
        ))
        .await;
    }
}

/// A section deleted by staff is no part of the report; what closes a session writes that alone, never its outcome; and a
/// session put away meanwhile stays so (k-session-states).
#[tokio::test]
async fn a_deleted_section_leaves_its_session_to_the_others() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-11-06T17:00:00Z")).await;
    let shown = async |occ: Uuid| {
        let j = w
            .get("occurrence", &json!(occ.to_string()), "coord_a")
            .await
            .1;
        (j["status"].clone(), j["stage"].clone())
    };
    let section = async |rep: Uuid, who: &str| {
        let all = w.sections(rep, "coord_a").await;
        let mine = |s: &&J| uuid(&s["author_id"]) == w.id[who];
        all.values().find(mine).unwrap()["id"].clone()
    };
    let act = async |id: &J, command: &str, who: &str| {
        let (st, j) = w.command(id, command, who, json!({})).await;
        assert_eq!(st, StatusCode::OK, "{command}: {j}");
    };
    let validate = async |rep: Uuid, who: &str| {
        let id = section(rep, who).await;
        w.complete(&json!({ "id": id }), who).await;
        act(&id, "hand_in", who).await;
        act(&id, "approve", "coord_a").await;
    };
    let both = [("tutor", "provider"), ("tutor2", "provider")];

    let (occ, rep) = w
        .session(w.site_a, "tutor", "child", &both, "2026-11-06T16:00:00Z")
        .await;
    w.run_timers().await;
    assert_eq!(w.open(rep, "tutor").await.0, StatusCode::OK);
    validate(rep, "tutor").await;
    w.run_timers().await;
    let (settled, stage) = shown(occ).await;
    assert_eq!(settled, stage, "the other section is still to validate");
    // Stored otherwise than its rules would say now, as an imported session is.
    let other = if settled == json!("missed") {
        "done"
    } else {
        "missed"
    };
    w.db.exec(&format!(
        "UPDATE occurrences SET status = '{other}' WHERE id = '{occ}'"
    ))
    .await;
    act(&section(rep, "tutor2").await, "discard", "coord_a").await;
    w.run_timers().await;
    assert_eq!(
        shown(occ).await,
        (json!(other), json!("closed")),
        "a deleted section keeps nothing open, and the outcome stays as it was"
    );

    // Its only section deleted: nothing is validated.
    let (occ, rep) = w
        .session(
            w.site_a,
            "tutor",
            "child2",
            &both[..1],
            "2026-11-05T16:00:00Z",
        )
        .await;
    w.run_timers().await;
    assert_eq!(w.open(rep, "tutor").await.0, StatusCode::OK);
    act(&section(rep, "tutor").await, "discard", "coord_a").await;
    w.run_timers().await;
    let (settled, stage) = shown(occ).await;
    assert_eq!(settled, stage, "no section left and no signature");

    // Put away between the validation and the job it asks for: the job runs, and the session stays put away.
    let (occ, rep) = w
        .session(
            w.site_a,
            "tutor",
            "child2",
            &both[..1],
            "2026-11-04T16:00:00Z",
        )
        .await;
    w.run_timers().await;
    assert_eq!(w.open(rep, "tutor").await.0, StatusCode::OK);
    validate(rep, "tutor").await;
    let path = format!("/v1/records/occurrence/{occ}/archive");
    w.ok("POST", &path, "admin", Some(json!({}))).await;
    w.run_timers().await;
    let j = w
        .get("occurrence", &json!(occ.to_string()), "admin")
        .await
        .1;
    assert_eq!(
        (&j["status"], &j["stage"]),
        (&json!("archived"), &json!("archived")),
        "{j}"
    );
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
/// included (with its children), and none of another site; a manager reads staff and family memberships across the
/// agency (a family's since the owner's decision of 4 Dec, G24), never a learner's. Positive case first in each.
#[tokio::test]
async fn coordinators_read_family_memberships_in_scope_and_managers_no_learner() {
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
        has(&manager, "parent", "parent"),
        "manager reads the family: {manager:?}"
    );
    assert!(
        !manager.iter().any(|(_, r)| r == "learner"),
        "manager reads no learner membership: {manager:?}"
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
        "observe" => json!({ "text": "Careful work" }),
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

/// Family access with field masks (ADR 004): a parent reads the validated section of their own child's session,
/// its text and progress, but never its internal fields (who wrote it, why and when it was returned), in any read
/// path: the record, the list, a filter or sort on a masked field, the CSV export and the history (no command
/// inputs). Staff read all of it on the same rows first (GQ1). Before validation, after a reopen, another child's
/// section and score rows: nothing.
#[tokio::test]
async fn families_read_validated_sections_without_internal_fields() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-11-04T17:00:00Z")).await;
    let mut sec = vec![];
    for child in ["child", "child2", "child"] {
        let (_, rep) = w
            .session(
                w.site_a,
                "tutor",
                child,
                &[("tutor", "provider"), (child, "beneficiary")],
                "2026-11-04T16:00:00Z",
            )
            .await;
        assert_eq!(w.open(rep, "tutor").await.0, StatusCode::OK);
        let s = w.sections(rep, "tutor").await["tutor"].clone();
        w.complete(&s, "tutor").await;
        sec.push(s);
    }
    let (own, other, own2) = (sec[0].clone(), sec[1].clone(), sec[2].clone());
    let run = |s: &J, command: &'static str, who: &'static str, inputs: J| {
        let w = &w;
        let id = s["id"].clone();
        async move {
            let (st, j) = w.command(&id, command, who, inputs).await;
            assert_eq!(st, StatusCode::OK, "{command}: {j}");
        }
    };
    // What the tutor writes for the family, beside the assessment the family never reads.
    let (st, j) = w
        .patch(
            "report_section",
            &own["id"],
            "tutor",
            json!({
                "advice_to_pupil": "Read every evening", "message_to_pupil": "Well done",
                "message_to_parent": "A good term", "cross_curricular": "Note taking",
            }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // The in-person form (G58): the tutor's own view of the session, for staff only.
    let maths = Uuid::now_v7();
    w.db.exec(&format!(
        "INSERT INTO ref_items (tenant_id, id, kind, code, label, status)
         VALUES ('{}', '{maths}', 'subject', 'maths', 'Maths', 'active')",
        w.tenant.0
    ))
    .await;
    let calm = w.option("session_feeling", "calm").await;
    let aloud = w.option("report_work_done", "reading_aloud").await;
    let (st, j) = w
        .patch(
            "report_section",
            &own["id"],
            "tutor",
            json!({ "subject_1_id": maths, "feeling": "difficult", "comment": "Tired today",
                "feeling_id": calm, "activity_ids": [aloud] }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // Staff asked for it, and its author was told: between them, never the family's to read.
    run(&own, "remind", "coord_a", json!({})).await;
    w.run_timers().await;
    // Own child's section: handed in, returned with a reason, handed in again, observed, validated. The other:
    // validated.
    run(&own, "hand_in", "tutor", json!({})).await;
    assert_eq!(
        w.get("report_section", &own["id"], "parent").await.0,
        StatusCode::NOT_FOUND,
        "handed in"
    );
    run(
        &own,
        "send_back",
        "coord_a",
        json!({ "reason": "other", "detail": "Name the chapters" }),
    )
    .await;
    run(&own, "hand_in", "tutor", json!({})).await;
    run(
        &own,
        "observe",
        "coord_a",
        json!({ "text": "Steady progress" }),
    )
    .await;
    run(&own, "approve", "coord_a", json!({})).await;
    run(&other, "hand_in", "tutor", json!({})).await;
    run(&other, "approve", "coord_a", json!({})).await;
    // A second validated section of their child, never returned.
    run(&own2, "hand_in", "tutor", json!({})).await;
    run(&own2, "approve", "coord_a", json!({})).await;
    let tutor = w.id["tutor"].to_string();

    // The record: staff see the internal fields, the parent the text without them.
    let (_, staff) = w.get("report_section", &own["id"], "coord_a").await;
    assert_eq!(
        (&staff["author_id"], &staff["returned_reason"]),
        (&json!(tutor), &json!("other")),
        "{staff}"
    );
    assert!(staff["returned_at"].is_string(), "{staff}");
    assert!(staff["reminded_at"].is_string(), "{staff}");
    assert_eq!(
        (
            &staff["summary"],
            &staff["rating_overall"],
            &staff["activities"],
            &staff["coordinator_observation"],
            &staff["cross_curricular"]
        ),
        (
            &json!("Fractions"),
            &json!(4),
            &json!(["exercises"]),
            &json!("Steady progress"),
            &json!("Note taking")
        ),
        "staff read the assessment: {staff}"
    );
    assert_eq!(
        (
            &staff["subject_1_id"],
            &staff["feeling"],
            &staff["comment"],
            &staff["occurrence_kind"]
        ),
        (
            &json!(maths),
            &json!("difficult"),
            &json!("Tired today"),
            &json!("tutorial")
        ),
        "staff read the in-person form: {staff}"
    );
    assert_eq!(
        (&staff["feeling_id"], &staff["activity_ids"]),
        (&calm, &json!([aloud])),
        "staff read the agency's answers: {staff}"
    );
    let named = json!([{ "id": aloud, "label": "reading_aloud" }]);
    assert_eq!(
        (
            &staff["feeling_label"],
            &staff["feeling_code"],
            &staff["activity_labels"]
        ),
        (&json!("calm"), &json!("calm"), &named),
        "staff read the answers in words: {staff}"
    );
    // The parent: what is written for the family, never the assessment, the author or the review.
    let (st, mine) = w.get("report_section", &own["id"], "parent").await;
    assert_eq!(st, StatusCode::OK, "{mine}");
    // The author first: masking it on the record is the projection's own wall (mutation field-mask-projection); the
    // in-person form below is the blueprint's (report-section-form-internal).
    assert_eq!(mine["author_id"], J::Null, "parent reads author_id: {mine}");
    for f in [
        "feeling_id",
        "activity_ids",
        "feeling_label",
        "feeling_code",
        "activity_labels",
    ] {
        assert_eq!(mine[f], J::Null, "the parent reads {f}: {mine}");
    }
    // ... nor the in-person form or the session's kind, on the record, in the list or through a filter on them.
    let form = [
        "subject_1_id",
        "subject_2_id",
        "subject_3_id",
        "feeling",
        "comment",
        "occurrence_kind",
        "feeling_id",
        "activity_ids",
        "feeling_label",
        "feeling_code",
        "activity_labels",
    ];
    let listed = w
        .ok(
            "GET",
            "/v1/records/report_section?limit=100",
            "parent",
            None,
        )
        .await;
    let shown: Vec<(String, &str)> = std::iter::once(&mine)
        .chain(listed["items"].as_array().unwrap())
        .flat_map(|r| {
            form.iter()
                .filter(|f| r[**f] != J::Null)
                .map(move |f| (r["id"].to_string(), *f))
        })
        .collect();
    assert_eq!(shown, vec![], "the parent reads none of the in-person form");
    let by_list = format!("f.feeling_id={}", calm.as_str().unwrap());
    for q in [
        "f.feeling=difficult",
        "f.occurrence_kind=tutorial",
        &by_list,
    ] {
        let n = |who: &'static str| {
            let w = &w;
            async move {
                w.ok(
                    "GET",
                    &format!("/v1/records/report_section?limit=100&{q}"),
                    who,
                    None,
                )
                .await["items"]
                    .as_array()
                    .unwrap()
                    .len()
            }
        };
        assert!(n("coord_a").await >= 1, "staff filter {q}");
        assert_eq!(
            n("parent").await,
            0,
            "the parent filters by the in-person form: {q}"
        );
    }
    assert_eq!(
        (
            &mine["status"],
            &mine["advice_to_pupil"],
            &mine["message_to_pupil"],
            &mine["message_to_parent"]
        ),
        (
            &json!("validated"),
            &json!("Read every evening"),
            &json!("Well done"),
            &json!("A good term")
        ),
        "{mine}"
    );
    for f in HIDDEN_FROM_FAMILIES {
        assert_eq!(mine[f], J::Null, "parent reads {f}: {mine}");
    }
    // The list: only their child's section, masked the same way.
    let list = |q: &'static str, who: &'static str| {
        let w = &w;
        async move {
            let (st, j) = w
                .call(
                    "GET",
                    &format!("/v1/records/report_section?limit=100{q}"),
                    who,
                    None,
                )
                .await;
            assert_eq!(st, StatusCode::OK, "{who} {q}: {j}");
            j["items"].as_array().unwrap().clone()
        }
    };
    let items = list("", "parent").await;
    assert_eq!(items.len(), 2, "parent lists sections: {items:?}");
    for i in &items {
        for f in HIDDEN_FROM_FAMILIES {
            assert_eq!(i[f], J::Null, "parent lists {f}: {i}");
        }
    }
    // A search on the summary finds the staff's rows, the parent's none.
    assert_eq!(
        list("&q=Fractions", "coord_a").await.len(),
        3,
        "staff search the summary"
    );
    assert!(
        list("&q=Fractions", "parent").await.is_empty(),
        "parent searches the masked summary"
    );
    // A filter on a masked field reveals nothing (staff first: the same filter finds both sections). Sorting reads
    // the masked output column, and none of the internal fields is a declared sort key.
    let by_author = format!("&f.author_id={tutor}");
    let by_author: &'static str = Box::leak(by_author.into_boxed_str());
    assert_eq!(list(by_author, "coord_a").await.len(), 3);
    assert!(
        list(by_author, "parent").await.is_empty(),
        "parent filters by a masked field"
    );
    // A typed filter and a search reach the masked field the same way: staff find the returned section, the
    // parent nothing.
    let typed = "&filter=%7B%22field%22%3A%22returned_reason%22%2C%22op%22%3A%22eq%22%2C%22value%22%3A%22other%22%7D";
    assert_eq!(list(typed, "coord_a").await.len(), 1, "staff typed filter");
    assert!(
        list(typed, "parent").await.is_empty(),
        "parent typed filter on a masked field"
    );
    assert_eq!(list("&q=other", "coord_a").await.len(), 1, "staff search");
    assert!(
        list("&q=other", "parent").await.is_empty(),
        "parent searches a masked field"
    );
    // Sorting by a masked field: staff see the returned section move with the direction; for the parent every
    // value is null, so both directions give the same order (the hidden value orders nothing).
    let order = |q: &'static str, who: &'static str| {
        let list = &list;
        async move {
            list(q, who)
                .await
                .iter()
                .map(|r| r["id"].as_str().unwrap().to_string())
                .collect::<Vec<_>>()
        }
    };
    let (up, down) = (
        order("&sort=returned_at", "coord_a").await,
        order("&sort=-returned_at", "coord_a").await,
    );
    assert_eq!(up.first().map(String::as_str), own["id"].as_str(), "{up:?}");
    assert_ne!(up.first(), down.first(), "staff sort by returned_at");
    assert_eq!(
        order("&sort=returned_at", "parent").await,
        order("&sort=-returned_at", "parent").await,
        "parent sorts by a masked field"
    );
    // Counts: totals and grouped counts under a filter on, or grouped by, a masked field count nothing hidden.
    let count = |q: &'static str, who: &'static str| {
        let w = &w;
        async move {
            let (st, j) = w
                .call(
                    "GET",
                    &format!("/v1/records/report_section/count?{q}"),
                    who,
                    None,
                )
                .await;
            assert_eq!(st, StatusCode::OK, "{who} {q}: {j}");
            j
        }
    };
    assert_eq!(
        count("f.returned_reason=other", "coord_a").await["total"],
        1
    );
    assert_eq!(
        count("f.returned_reason=other", "parent").await["total"],
        0,
        "parent counts by a masked field"
    );
    assert_eq!(
        count("by=returned_reason", "coord_a").await["by"]["returned_reason"],
        json!({ "": 2, "other": 1 })
    );
    assert_eq!(
        count("by=returned_reason", "parent").await["by"]["returned_reason"],
        json!({ "": 2 }),
        "parent groups by a masked field"
    );
    // The export: the staff export names the author, the parent's holds the row without it.
    let (st, csv) = w
        .text(
            "/v1/records/report_section/export.csv?fields=status,author_id",
            "coord_a",
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{csv}");
    assert!(csv.contains(&tutor), "{csv}");
    let (st, csv) = w
        .text(
            "/v1/records/report_section/export.csv?fields=status,author_id",
            "parent",
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{csv}");
    assert!(
        csv.contains("validated") && !csv.contains(&tutor),
        "parent exports a masked field: {csv}"
    );
    // The same with the assessment and a message: the staff export holds the summary, the parent's the message only.
    let fields =
        "status,summary,rating_overall,activities,coordinator_observation,message_to_parent";
    let (st, csv) = w
        .text(
            &format!("/v1/records/report_section/export.csv?fields={fields}"),
            "coord_a",
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{csv}");
    assert!(
        csv.contains("Fractions") && csv.contains("Steady progress"),
        "{csv}"
    );
    let (st, csv) = w
        .text(
            &format!("/v1/records/report_section/export.csv?fields={fields}"),
            "parent",
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{csv}");
    assert!(
        csv.contains("A good term")
            && !csv.contains("Fractions")
            && !csv.contains("Steady progress"),
        "parent exports the assessment: {csv}"
    );
    // The history: staff see the return, its reason and detail. The parent reads the section returned, then
    // validated, without the return: neither its entry nor its time (the hidden `returned_at`), nor any input.
    let path = format!("/v1/history/report_section/{}", own["id"].as_str().unwrap());
    let (_, h) = w.call("GET", &path, "coord_a", None).await;
    let returned = |h: &J| {
        h["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["action"] == "send_back")
            .cloned()
            .unwrap_or_else(|| panic!("no send_back entry: {h}"))
    };
    assert_eq!(returned(&h)["inputs"]["detail"], "Name the chapters", "{h}");
    let parent_history = || {
        let (w, path) = (&w, &path);
        async move {
            let (st, h) = w.call("GET", path, "parent", None).await;
            assert_eq!(st, StatusCode::OK, "{h}");
            h["items"].as_array().unwrap().clone()
        }
    };
    let ph = parent_history().await;
    let actions: Vec<&str> = ph.iter().map(|e| e["action"].as_str().unwrap()).collect();
    assert!(
        !actions.contains(&"send_back"),
        "parent reads the return in the history: {actions:?}"
    );
    assert!(
        !actions.contains(&"observe"),
        "parent reads the observation in the history: {actions:?}"
    );
    // ... nor that staff asked for it, nor the run that told its author, a transaction of its own.
    assert!(
        !actions
            .iter()
            .any(|a| *a == "remind" || a.contains("section_asked")),
        "PARENT READS THAT STAFF ASKED: {actions:?}"
    );
    assert!(actions.contains(&"approve"), "{actions:?}");
    for e in &ph {
        assert_eq!(e["inputs"], J::Null, "parent reads history inputs: {e}");
    }
    // Every other entry is there, the same (its time, its states): only the writes that may set an internal field
    // are left out (the return, the observation, and plain updates, whose list names the assessment).
    let ids = |items: &[J]| -> Vec<J> { items.iter().map(|e| e["id"].clone()).collect() };
    let asked = "automation.report_section_asked@v1";
    let staff_items: Vec<J> = h["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| {
            let a = e["action"].as_str().unwrap();
            !["send_back", "observe", "update", "remind"].contains(&a) && a != asked
        })
        .cloned()
        .collect();
    assert!(h.to_string().contains(asked), "staff read the run: {h}");
    assert!(
        h["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["action"] == "observe"),
        "staff read the observation in the history: {h}"
    );
    assert_eq!(ids(&ph), ids(&staff_items), "parent's history entries");
    for (p, st) in ph.iter().zip(&staff_items) {
        assert_eq!(
            (&p["at"], &p["from_state"], &p["to_state"]),
            (&st["at"], &st["from_state"], &st["to_state"]),
            "{p} {st}"
        );
    }
    // Another child's validated section, score rows, another tenant: nothing.
    assert_eq!(
        w.get("report_section", &other["id"], "parent").await.0,
        StatusCode::NOT_FOUND,
        "another child's validated section"
    );
    let (st, j) = w
        .call("GET", "/v1/records/report_score?limit=100", "parent", None)
        .await;
    assert_eq!(
        (st, j["items"].as_array().map(Vec::len)),
        (StatusCode::OK, Some(0)),
        "{j}"
    );
    assert_eq!(
        w.get("report_section", &own["id"], "other").await.0,
        StatusCode::NOT_FOUND
    );
    // Reopened for a correction: hidden from the parent again.
    run(
        &own,
        "reopen",
        "coord_a",
        json!({ "detail": "Fix the dates" }),
    )
    .await;
    assert_eq!(
        w.get("report_section", &own["id"], "parent").await.0,
        StatusCode::NOT_FOUND,
        "reopened section hidden from the parent"
    );
    // Corrected and validated again: the reopening (it sets the internal reason) is not in the parent's history.
    run(&own, "hand_in", "tutor", json!({})).await;
    run(&own, "approve", "coord_a", json!({})).await;
    let actions: Vec<String> = parent_history()
        .await
        .iter()
        .map(|e| e["action"].as_str().unwrap().to_string())
        .collect();
    assert!(
        !actions.iter().any(|a| a == "reopen" || a == "send_back"),
        "parent reads a return or a reopening in the history: {actions:?}"
    );
    w.done().await;
}

/// Field masks on writes (ADR 004): in a tenant whose managers may view, edit and create sections but
/// `view_internal` only validated ones (a conditional grant; none of these sections is validated), a write that
/// sets or checks an internal field is refused (`field.hidden`) with the same answer whether the field holds a
/// value or not; a write of visible fields goes through and its answer, preview included, masks the internal
/// fields; the action flags say the same; the digest counts nothing it cannot show. A coordinator (who may
/// `view_internal`) does each of these first on the same rows (GQ1).
#[tokio::test]
async fn staff_without_view_internal_learn_nothing_from_a_write() {
    let man = without_conflicts(&[
        (
            "packs/tutoring/access/policies.cedar",
            "permit (principal in Role::\"manager\", action in [Action::\"view\", Action::\"view_internal\"], resource is ReportSection)\nwhen { resource.tenant == principal.tenant };",
            "permit (principal in Role::\"manager\", action in [Action::\"view\", Action::\"edit\", Action::\"create\"], resource is ReportSection)\nwhen { resource.tenant == principal.tenant };\n\n@id(\"manager-validated-internal\")\npermit (principal in Role::\"manager\", action == Action::\"view_internal\", resource is ReportSection)\nwhen { resource.tenant == principal.tenant && resource.status == \"validated\" };\n\n@id(\"manager-occurrences-probe\")\npermit (principal in Role::\"manager\", action == Action::\"view\", resource is Occurrence)\nwhen { resource.tenant == principal.tenant };\n\n@id(\"manager-reports-probe\")\npermit (principal in Role::\"manager\", action == Action::\"view\", resource is Report)\nwhen { resource.tenant == principal.tenant };",
        ),
        (
            "packs/tutoring/blueprints/report_section.yaml",
            "update:\n  fields: [summary, progress, homework, next_steps, subject, rating_overall, rating_attention, rating_engagement, rating_participation, rating_understanding, rating_focus, rating_motivation, rating_autonomy, activities, activities_other, confidential_note, cross_curricular, advice_to_pupil, message_to_pupil, message_to_parent, subject_1_id, subject_2_id, subject_3_id, feeling, feeling_id, activity_ids, comment]",
            "update:\n  fields: [summary, progress, homework, next_steps, subject, rating_overall, rating_attention, rating_engagement, rating_participation, rating_understanding, rating_focus, rating_motivation, rating_autonomy, activities, activities_other, confidential_note, cross_curricular, advice_to_pupil, message_to_pupil, message_to_parent, subject_1_id, subject_2_id, subject_3_id, feeling, feeling_id, activity_ids, comment, returned_reason]",
        ),
        (
            "packs/tutoring/blueprints/report_section.yaml",
            "    subject_only: true\n    subject_field: author_id\n",
            "    subject_only: true\n    subject_field: author_id\n    inputs:\n      - { name: note, type: text, max: 500, label: input.report_section.reopen.detail }\n",
        ),
    ]);
    let Some(w) = world_on(man).await else { return };
    w.clock(at("2026-11-04T17:00:00Z")).await;
    let mut sec = vec![];
    for child in ["child", "child2"] {
        let (_, rep) = w
            .session(
                w.site_a,
                "tutor",
                child,
                &[("tutor", "provider"), (child, "beneficiary")],
                "2026-11-04T16:00:00Z",
            )
            .await;
        assert_eq!(w.open(rep, "tutor").await.0, StatusCode::OK);
        let s = w.sections(rep, "tutor").await["tutor"].clone();
        w.complete(&s, "tutor").await;
        sec.push(s);
    }
    // Both drafts: `a` was returned with a reason (internal fields set), `b` never (they are null).
    let (a, b) = (sec[0].clone(), sec[1].clone());
    assert_eq!(
        w.command(&a["id"], "hand_in", "tutor", json!({})).await.0,
        StatusCode::OK
    );
    let (st, j) = w
        .command(
            &a["id"],
            "send_back",
            "coord_a",
            json!({ "reason": "incomplete" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        j["returned_reason"], "incomplete",
        "coordinator's answer: {j}"
    );
    let (_, staff) = w.get("report_section", &b["id"], "coord_a").await;
    assert_eq!(staff["returned_reason"], J::Null, "{staff}");

    // A plain update of an internal field: the coordinator may; the manager is refused, the same on both rows.
    let (st, j) = w
        .patch(
            "report_section",
            &a["id"],
            "coord_a",
            json!({ "returned_reason": "inaccurate" }),
        )
        .await;
    assert_eq!(
        (st, &j["returned_reason"]),
        (StatusCode::OK, &json!("inaccurate")),
        "{j}"
    );
    let refused = |id: J, body: J| {
        let w = &w;
        async move { w.patch("report_section", &id, "manager", body).await }
    };
    let (sa, ja) = refused(a["id"].clone(), json!({ "returned_reason": "other" })).await;
    let (sb, jb) = refused(b["id"].clone(), json!({ "returned_reason": "other" })).await;
    assert_eq!(
        (sa, code(&ja)),
        (StatusCode::FORBIDDEN, "field.hidden"),
        "manager updates an internal field: {ja}"
    );
    assert_eq!(
        (sa, &ja),
        (sb, &jb),
        "an update answer varies with a hidden value"
    );
    // Commands that set or check an internal field (a reason, the author's four-eyes guard, the author as
    // subject): refused alike on both rows, before their state or guard is read.
    for (c, inputs) in [
        (
            "send_back",
            json!({ "reason": "other", "detail": "Name the chapters" }),
        ),
        ("approve", json!({})),
        ("reopen", json!({ "detail": "Fix the dates" })),
        ("hand_in", json!({})),
    ] {
        let (sa, ja) = w.command(&a["id"], c, "manager", inputs.clone()).await;
        let (sb, jb) = w.command(&b["id"], c, "manager", inputs).await;
        assert_eq!(
            (sa, code(&ja)),
            (StatusCode::FORBIDDEN, "field.hidden"),
            "manager runs {c}: {ja}"
        );
        assert_eq!(
            (sa, &ja),
            (sb, &jb),
            "{c}: a command answer varies with a hidden value"
        );
    }
    // A create that names an internal field: refused, and where the row would duplicate one (a unique index names
    // the author) the same refusal, never `record.duplicate` (it would tell who wrote the existing section).
    let (_, full) = w.get("report_section", &a["id"], "coord_a").await;
    let mut create = json!({});
    for f in [
        "report_id",
        "occurrence_id",
        "site_id",
        "author_id",
        "beneficiary_id",
        "role",
        "due_at",
    ] {
        create[f] = full[f].clone();
    }
    let (st, dup) = w
        .call(
            "POST",
            "/v1/records/report_section",
            "manager",
            Some(create.clone()),
        )
        .await;
    assert_eq!(
        (st, code(&dup)),
        (StatusCode::FORBIDDEN, "field.hidden"),
        "manager creates a duplicate: {dup}"
    );
    create["author_id"] = json!(w.id["tutor2"].to_string());
    let (st, fresh) = w
        .call(
            "POST",
            "/v1/records/report_section",
            "manager",
            Some(create),
        )
        .await;
    assert_eq!(
        (st, &fresh),
        (StatusCode::FORBIDDEN, &dup),
        "a create answer varies with a hidden value"
    );

    // The page's `create` flag follows the refusal: a create writes the unique index naming the author.
    let (st, j) = w
        .call("GET", "/v1/records/report_section?limit=1", "manager", None)
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        j["can"]["create"], false,
        "manager's page create flag where every create is refused"
    );

    // A write of visible fields goes through; its answer and its preview mask the internal fields.
    let (st, j) = w
        .patch(
            "report_section",
            &a["id"],
            "manager",
            json!({ "advice_to_pupil": "Decimals" }),
        )
        .await;
    assert_eq!(
        (st, &j["advice_to_pupil"]),
        (StatusCode::OK, &json!("Decimals")),
        "a write beside the in-person form's rules goes through: {j}"
    );
    for f in HIDDEN_FROM_FAMILIES {
        assert_eq!(j[f], J::Null, "manager's update answer shows {f}: {j}");
    }
    // ... while setting the in-person form, internal and read by its subject rules, is refused before any rule runs.
    let (st, j) = w
        .patch(
            "report_section",
            &a["id"],
            "manager",
            json!({ "subject_1_id": Uuid::now_v7(), "feeling": "good" }),
        )
        .await;
    assert_eq!(
        (st, j["code"].clone()),
        (StatusCode::FORBIDDEN, json!("field.hidden")),
        "a writer without view_internal sets the in-person form: {j}"
    );
    let preview = |who: &'static str| {
        let w = &w;
        let id = a["id"].clone();
        async move {
            let (_, cur) = w.get("report_section", &id, who).await;
            let (st, j) = w
                .call(
                    "PATCH",
                    &format!(
                        "/v1/records/report_section/{}?dry_run=true",
                        id.as_str().unwrap()
                    ),
                    who,
                    Some(json!({ "advice_to_pupil": "Percentages", "version": cur["version"] })),
                )
                .await;
            assert_eq!(
                (st, &j["dry_run"]),
                (StatusCode::OK, &json!(true)),
                "{who}: {j}"
            );
            j["record"].clone()
        }
    };
    let tutor = json!(w.id["tutor"].to_string());
    assert_eq!(preview("coord_a").await["author_id"], tutor);
    let p = preview("manager").await;
    assert_eq!(p["advice_to_pupil"], "Percentages", "{p}");
    for f in HIDDEN_FROM_FAMILIES {
        assert_eq!(p[f], J::Null, "manager's preview shows {f}: {p}");
    }

    // The digest counts the returned draft for the coordinator, never for the manager (it reads the masked field).
    let returned = |who: &'static str| {
        let w = &w;
        async move {
            let j = w
                .ok("GET", "/v1/report-digest?day=2026-11-04", who, None)
                .await;
            j["sites"]
                .as_array()
                .unwrap()
                .iter()
                .find(|s| s["site_id"] == json!(w.site_a.to_string()))
                .map(|s| s["returned"].clone())
                .unwrap_or_else(|| panic!("{who}: no site A in {j}"))
        }
    };
    assert_eq!(returned("coord_a").await, 1);
    assert_eq!(
        returned("manager").await,
        0,
        "the digest counts a masked field"
    );

    // The flags say what the write path does: on a handed-in section the coordinator may send it back, the
    // manager may edit its visible fields but run none of its commands (each reads an internal field).
    assert_eq!(
        w.command(&b["id"], "hand_in", "tutor", json!({ "note": "Ready" }))
            .await
            .0,
        StatusCode::OK
    );
    // The history: the coordinator reads the hand-in's note and the return of `a`; the manager, who may not see
    // these rows' internal fields, reads the hand-in without its input and no return at all.
    let history = |s: &J, who: &'static str| {
        let w = &w;
        let path = format!("/v1/history/report_section/{}", s["id"].as_str().unwrap());
        async move {
            let (st, h) = w.call("GET", &path, who, None).await;
            assert_eq!(st, StatusCode::OK, "{h}");
            h["items"].as_array().unwrap().clone()
        }
    };
    let handed = |items: &[J]| {
        items
            .iter()
            .find(|e| e["action"] == "hand_in")
            .cloned()
            .unwrap_or_else(|| panic!("no hand_in entry: {items:?}"))
    };
    assert_eq!(
        handed(&history(&b, "coord_a").await)["inputs"]["note"],
        "Ready"
    );
    assert_eq!(
        handed(&history(&b, "manager").await)["inputs"],
        J::Null,
        "manager reads history inputs"
    );
    let actions = |items: Vec<J>| -> Vec<String> {
        items
            .iter()
            .map(|e| e["action"].as_str().unwrap().to_string())
            .collect()
    };
    assert!(actions(history(&a, "coord_a").await).contains(&"send_back".to_string()));
    assert!(
        !actions(history(&a, "manager").await).contains(&"send_back".to_string()),
        "manager reads the return in the history"
    );
    let can = |who: &'static str| {
        let w = &w;
        let id = b["id"].clone();
        async move {
            let (st, j) = w.get("report_section", &id, who).await;
            assert_eq!(st, StatusCode::OK, "{j}");
            j["_can"].clone()
        }
    };
    assert_eq!(can("coord_a").await["send_back"], true);
    let m = can("manager").await;
    assert_eq!(m["edit"], true, "{m}");
    for c in ["send_back", "approve", "reopen", "hand_in"] {
        assert_eq!(m[c], false, "manager's flag {c}: {m}");
    }
    let (st, j) = w
        .call(
            "GET",
            "/v1/records/report_section?limit=100",
            "manager",
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let row = j["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == b["id"])
        .cloned()
        .unwrap();
    assert_eq!(row["_can"], m, "list and detail flags differ");
    w.done().await;
}

/// Field masks and row flags (ADR 004, GA5): for a role that may edit sections and score rows but never
/// `view_internal` a section, a lock that reads an internal field and a score row's rule that reads its section's
/// author are refusals `field.hidden`, the same on every row, and so are the flags: `edit` is off on every row in
/// the list and the detail, never computed from the masked (null) value. A coordinator, who may see the fields,
/// gets the lock's real answer on the same rows: off where it holds, on where it does not (GQ1).
#[tokio::test]
async fn flags_and_writes_agree_where_checks_read_a_hidden_field() {
    let man = without_conflicts(&[
        (PARTICIPATION, TO_SECTIONS, ""),
        (
            PARTICIPATION,
            "  sections: { entity: report_section, on: occurrence_id, to: occurrence_id, many: true }\n",
            "",
        ),
        (
            "packs/tutoring/access/policies.cedar",
            "permit (principal in Role::\"manager\", action in [Action::\"view\", Action::\"view_internal\"], resource is ReportSection)",
            "permit (principal in Role::\"manager\", action in [Action::\"view\", Action::\"edit\"], resource is ReportSection)",
        ),
        (
            "packs/tutoring/access/policies.cedar",
            "permit (principal in Role::\"manager\", action == Action::\"view\", resource is ReportScore)",
            "permit (principal in Role::\"manager\", action in [Action::\"view\", Action::\"edit\", Action::\"create\"], resource is ReportScore)\nwhen { resource.tenant == principal.tenant };\n\n@id(\"manager-participations-probe\")\npermit (principal in Role::\"manager\", action == Action::\"view\", resource is Participation)\nwhen { resource.tenant == principal.tenant };\n\n@id(\"manager-reports-probe\")\npermit (principal in Role::\"manager\", action == Action::\"view\", resource is Report)",
        ),
        (
            "packs/tutoring/blueprints/report_section.yaml",
            "locks:\n",
            "locks:\n  - { when: \"record.returned_reason != null\", refused: report_section.locked }\n",
        ),
    ]);
    let Some(w) = world_on(man).await else { return };
    w.clock(at("2026-11-04T17:00:00Z")).await;
    let mut sec = vec![];
    for child in ["child", "child2"] {
        let (_, rep) = w
            .session(
                w.site_a,
                "tutor",
                child,
                &[("tutor", "provider"), (child, "beneficiary")],
                "2026-11-04T16:00:00Z",
            )
            .await;
        assert_eq!(w.open(rep, "tutor").await.0, StatusCode::OK);
        let s = w.sections(rep, "tutor").await["tutor"].clone();
        w.complete(&s, "tutor").await;
        sec.push(s);
    }
    // `a` returned with a reason (the lock holds on it), `b` never returned (it does not); both drafts.
    let (a, b) = (sec[0].clone(), sec[1].clone());
    assert_eq!(
        w.command(&a["id"], "hand_in", "tutor", json!({})).await.0,
        StatusCode::OK
    );
    let (st, j) = w
        .command(
            &a["id"],
            "send_back",
            "coord_a",
            json!({ "reason": "incomplete" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let can = |s: &J, who: &'static str| {
        let w = &w;
        let id = s["id"].clone();
        async move {
            let (st, j) = w.get("report_section", &id, who).await;
            assert_eq!(st, StatusCode::OK, "{j}");
            j["_can"].clone()
        }
    };
    // The coordinator: the lock's own answer.
    assert_eq!(
        can(&a, "coord_a").await["edit"],
        false,
        "coordinator, lock holds"
    );
    assert_eq!(
        can(&b, "coord_a").await["edit"],
        true,
        "coordinator, lock does not hold"
    );
    // The manager: off on both rows, in the detail and the list, and the write refused alike.
    for s in [&a, &b] {
        assert_eq!(
            can(s, "manager").await["edit"],
            false,
            "manager's edit flag where a lock reads a hidden field"
        );
    }
    let (st, j) = w
        .call(
            "GET",
            "/v1/records/report_section?limit=100",
            "manager",
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    for r in j["items"].as_array().unwrap() {
        assert_eq!(r["_can"]["edit"], false, "manager's list flag: {r}");
    }
    let (sa, ja) = w
        .patch(
            "report_section",
            &a["id"],
            "manager",
            json!({ "advice_to_pupil": "Decimals" }),
        )
        .await;
    let (sb, jb) = w
        .patch(
            "report_section",
            &b["id"],
            "manager",
            json!({ "advice_to_pupil": "Decimals" }),
        )
        .await;
    assert_eq!(
        (sa, code(&ja)),
        (StatusCode::FORBIDDEN, "field.hidden"),
        "manager's update under a lock reading a hidden field: {ja}"
    );
    assert_eq!(
        (sa, &ja),
        (sb, &jb),
        "an update answer varies with a hidden value"
    );

    // A score row's rule reads its section's author (`related.section.author_id`, an internal field there): the
    // coordinator may write the row; the manager is refused `field.hidden` and its flag is off.
    let score = w.scores(&b, "coord_a").await[0].clone();
    let (st, j) = w
        .patch(
            "report_score",
            &score["id"],
            "coord_a",
            json!({ "comment": "Good" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "coordinator writes a score row: {j}");
    let (st, j) = w.get("report_score", &score["id"], "manager").await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        j["_can"]["edit"], false,
        "manager's score flag where the rule reads a hidden field: {j}"
    );
    let (st, j) = w
        .patch(
            "report_score",
            &score["id"],
            "manager",
            json!({ "comment": "Fine" }),
        )
        .await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::FORBIDDEN, "field.hidden"),
        "manager writes a score row whose rule reads a hidden field: {j}"
    );
    // A create of a score row is decided the same way, on the new row before its rule reads the section: the
    // section of `a` with the participation of `b`'s row (a fresh pair, every reference visible to the manager).
    let mut row = w.scores(&a, "coord_a").await[0].clone();
    row["participation_id"] = score["participation_id"].clone();
    row["beneficiary_id"] = score["beneficiary_id"].clone();
    let mut create = json!({});
    for f in [
        "section_id",
        "report_id",
        "participation_id",
        "site_id",
        "author_id",
        "beneficiary_id",
    ] {
        create[f] = row[f].clone();
    }
    let (st, j) = w
        .call("POST", "/v1/records/report_score", "manager", Some(create))
        .await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::FORBIDDEN, "field.hidden"),
        "manager creates a score row whose rule reads a hidden field: {j}"
    );
    w.done().await;
}

/// The probe of the two tests below: score comments internal, viewable by coordinators and tutors but not the
/// manager, and the section's `reopen` guarded by `require` over its related scores; a section handed in and
/// approved, ready to reopen. `None` without a database.
async fn related_hidden_probe(require: &str) -> Option<(W, J)> {
    let guard =
        format!("      - {{ require: \"{require}\", refused: report_section.incomplete }}\n");
    related_hidden_checks("", &guard).await
}

/// The same with `reopen` checking `asks` (its `requires_when`) and `guard` (a line of its guards).
async fn related_hidden_checks(asks: &str, guard: &str) -> Option<(W, J)> {
    let guards = format!(
        "      - {{ name: detail, type: text, required: true, min: 3, max: 500, label: input.report_section.reopen.detail }}\n{asks}    guards:\n{guard}"
    );
    let man = without_conflicts(&[
        (PARTICIPATION, TO_SCORES, ""),
        (
            PARTICIPATION,
            "  scores: { entity: report_score, on: id, to: participation_id, many: true }\n",
            "",
        ),
        (
            "packs/tutoring/access/policies.cedar",
            "permit (principal in Role::\"coordinator\", action in [Action::\"view\", Action::\"edit\"], resource is ReportScore)",
            "permit (principal in Role::\"coordinator\", action in [Action::\"view\", Action::\"edit\", Action::\"view_internal\"], resource is ReportScore)",
        ),
        (
            "packs/tutoring/access/policies.cedar",
            "permit (principal in Role::\"tutor\", action in [Action::\"view\", Action::\"edit\"], resource is ReportScore)",
            "permit (principal in Role::\"tutor\", action in [Action::\"view\", Action::\"edit\", Action::\"view_internal\"], resource is ReportScore)",
        ),
        (
            "packs/tutoring/access/policies.cedar",
            "permit (principal in Role::\"manager\", action in [Action::\"view\", Action::\"view_internal\"], resource is ReportSection)",
            "permit (principal in Role::\"manager\", action in [Action::\"view\", Action::\"edit\", Action::\"view_internal\"], resource is ReportSection)",
        ),
        (
            "packs/tutoring/access/policies.cedar",
            "permit (principal in Role::\"manager\", action == Action::\"view\", resource is ReportScore)",
            "permit (principal in Role::\"manager\", action in [Action::\"view\", Action::\"create\"], resource is ReportScore)\nwhen { resource.tenant == principal.tenant };\n\n@id(\"manager-participations-probe\")\npermit (principal in Role::\"manager\", action == Action::\"view\", resource is Participation)\nwhen { resource.tenant == principal.tenant };\n\n@id(\"manager-reports-probe\")\npermit (principal in Role::\"manager\", action == Action::\"view\", resource is Report)",
        ),
        (
            "packs/tutoring/blueprints/report_score.yaml",
            "    beneficiary: { field: beneficiary_id, ref: User }\n",
            "    beneficiary: { field: beneficiary_id, ref: User }\n  internal: [comment]\n",
        ),
        (
            "packs/tutoring/blueprints/report_score.yaml",
            "  fields: [section_id, report_id, occurrence_id, participation_id, site_id, author_id, beneficiary_id]\n",
            "  fields: [section_id, report_id, occurrence_id, participation_id, site_id, author_id, beneficiary_id, comment]\n",
        ),
        (
            "packs/tutoring/blueprints/report_section.yaml",
            "      - { name: detail, type: text, required: true, min: 3, max: 500, label: input.report_section.reopen.detail }\n    guards:\n",
            guards.as_str(),
        ),
    ]);
    let w = world_on(man).await?;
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
    let s = w.sections(rep, "tutor").await["tutor"].clone();
    w.complete(&s, "tutor").await;
    for (cmd, who) in [("hand_in", "tutor"), ("approve", "coord_a")] {
        let (st, j) = w.command(&s["id"], cmd, who, json!({})).await;
        assert_eq!(st, StatusCode::OK, "{cmd}: {j}");
    }
    Some((w, s))
}

/// Field masks through a relation (ADR 004): a command whose guard reads related records' internal fields (here a
/// probe: score comments internal, read by the section's `reopen`) is refused `field.hidden` for a caller who may
/// see the section's internal fields but not the score rows', and its flag is off; a coordinator who may see both
/// runs it, and its flag is on (GQ1).
#[tokio::test]
async fn a_command_reading_a_related_hidden_field_is_refused_and_off() {
    let Some((w, s)) =
        related_hidden_probe("related.scores.all(s, s.comment == null || s.comment != '')").await
    else {
        return;
    };
    let can = |who: &'static str| {
        let w = &w;
        let id = s["id"].clone();
        async move {
            let (st, j) = w.get("report_section", &id, who).await;
            assert_eq!(st, StatusCode::OK, "{j}");
            j["_can"].clone()
        }
    };
    assert_eq!(
        can("coord_a").await["reopen"],
        true,
        "coordinator's reopen flag"
    );
    assert_eq!(
        can("manager").await["reopen"],
        false,
        "manager's reopen flag where the guard reads a related hidden field"
    );
    let (st, j) = w
        .command(
            &s["id"],
            "reopen",
            "manager",
            json!({ "detail": "Fix the dates" }),
        )
        .await;
    assert_eq!(
        (st, code(&j), &j["params"]["field"]),
        (
            StatusCode::FORBIDDEN,
            "field.hidden",
            &json!("scores.comment")
        ),
        "manager runs a command whose guard reads a related hidden field: {j}"
    );
    let (st, j) = w
        .command(
            &s["id"],
            "reopen",
            "coord_a",
            json!({ "detail": "Fix the dates" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "coordinator reopens: {j}");
    // A create that sets an internal field (a score row's comment) by a caller who may not `view_internal` the new
    // row is refused on that row, before its rules read it: the section of `s` with another session's
    // participation (a fresh pair, every reference visible to the manager).
    let other = complete_sections(&w, &["child2"]).await.remove(0);
    let theirs = w.scores(&other, "coord_a").await[0].clone();
    let mut create = json!({ "comment": "Seen" });
    let row = w.scores(&s, "coord_a").await[0].clone();
    for f in [
        "section_id",
        "report_id",
        "site_id",
        "author_id",
        "beneficiary_id",
    ] {
        create[f] = row[f].clone();
    }
    create["participation_id"] = theirs["participation_id"].clone();
    create["beneficiary_id"] = theirs["beneficiary_id"].clone();
    let (st, j) = w
        .call("POST", "/v1/records/report_score", "manager", Some(create))
        .await;
    assert_eq!(
        (st, code(&j), &j["params"]["field"]),
        (StatusCode::FORBIDDEN, "field.hidden", &json!("comment")),
        "manager creates a row setting a hidden field: {j}"
    );
    w.done().await;
}

/// The same for what a command asks (`only_if`), of a relation no guard or lock reads: a caller who may not see the
/// field it reads has the flag off and is refused; one who may is asked while it holds, and only then.
#[tokio::test]
async fn a_command_asking_by_a_related_hidden_field_is_refused_and_off() {
    let asks = "    requires_when:\n      - { when: { occurrence_kind: [tutorial] }, fields: [next_steps], only_if: \"related.scores.exists(s, s.comment == 'ask')\" }\n";
    let Some((w, s)) = related_hidden_checks(asks, "").await else {
        return;
    };
    w.db.exec("UPDATE report_sections SET next_steps = NULL")
        .await;
    let reopen = async |who: &'static str| {
        let (st, j) = w.get("report_section", &s["id"], who).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let why = json!({ "detail": "Fix the dates" });
        let (st, answer) = w.command(&s["id"], "reopen", who, why).await;
        (j["_can"]["reopen"].clone(), st, answer)
    };
    let (flag, st, j) = reopen("manager").await;
    assert_eq!(
        (flag, st, code(&j), &j["params"]["field"]),
        (
            json!(false),
            StatusCode::FORBIDDEN,
            "field.hidden",
            &json!("scores.comment")
        ),
        "HIDDEN: what is asked follows a field the manager may not see: {j}"
    );
    w.db.exec("UPDATE report_scores SET comment = 'ask'").await;
    let (flag, _, j) = reopen("coord_a").await;
    assert_eq!(
        (flag, required_fields(&j)),
        (json!(false), vec!["next_steps".to_string()]),
        "ASKED: {j}"
    );
    w.db.exec("UPDATE report_scores SET comment = NULL").await;
    let (flag, st, j) = reopen("coord_a").await;
    assert_eq!((flag, st), (json!(true), StatusCode::OK), "NOT ASKED: {j}");
    w.done().await;
}

/// The same probe, the guard using each related score whole (`s != null`, not one named field): every internal
/// field of the score rows may be read through it, so the manager's flag is off and the command is refused on the
/// score comment (ADR 004 field masks; a related record used whole counts all its internal fields).
#[tokio::test]
async fn a_command_using_a_related_record_whole_is_refused_and_off() {
    let Some((w, s)) = related_hidden_probe("related.scores.all(s, s != null)").await else {
        return;
    };
    let can = |who: &'static str| {
        let w = &w;
        let id = s["id"].clone();
        async move {
            let (st, j) = w.get("report_section", &id, who).await;
            assert_eq!(st, StatusCode::OK, "{j}");
            j["_can"]["reopen"].clone()
        }
    };
    assert_eq!(can("coord_a").await, true, "coordinator's reopen flag");
    assert_eq!(
        can("manager").await,
        false,
        "manager's reopen flag where the guard uses a related record whole"
    );
    let (st, j) = w
        .command(
            &s["id"],
            "reopen",
            "manager",
            json!({ "detail": "Fix the dates" }),
        )
        .await;
    assert_eq!(
        (st, code(&j), &j["params"]["field"]),
        (
            StatusCode::FORBIDDEN,
            "field.hidden",
            &json!("scores.comment")
        ),
        "manager runs a command whose guard uses a related record whole: {j}"
    );
    w.done().await;
}

/// Opens one section per child given (each its own session with the tutor), every one complete, as the tutor.
/// Each child's remote session (the full rating form), its section complete.
async fn complete_sections(w: &W, children: &[&'static str]) -> Vec<J> {
    let mut out = vec![];
    for child in children {
        let (_, rep) = w
            .session_in(
                "remote",
                w.site_a,
                "tutor",
                child,
                &[("tutor", "provider"), (child, "beneficiary")],
                "2026-11-04T16:00:00Z",
            )
            .await;
        assert_eq!(w.open(rep, "tutor").await.0, StatusCode::OK);
        let s = w.sections(rep, "tutor").await["tutor"].clone();
        w.complete(&s, "tutor").await;
        out.push(s);
    }
    out
}

/// Field masks and unique indexes (ADR 004): whether a write meets a duplicate on a unique index naming an internal
/// field would tell what that field holds on another row. A caller who may not `view_internal` every row (a
/// coordinator, scoped to their site) is refused `field.hidden` before the statement, with or without a duplicate,
/// for an update and a command alike, and the command's flag is off; a manager, who may see every row, gets the
/// honest answers on the same rows: the write, or `record.duplicate` (GQ1). The index is a probe (one reason per
/// child).
#[tokio::test]
async fn a_unique_index_naming_a_hidden_field_answers_alike() {
    let man = without_conflicts(&[
        (
            "packs/tutoring/access/policies.cedar",
            "permit (principal in Role::\"manager\", action in [Action::\"view\", Action::\"view_internal\"], resource is ReportSection)",
            "permit (principal in Role::\"manager\", action in [Action::\"view\", Action::\"edit\", Action::\"create\", Action::\"view_internal\"], resource is ReportSection)",
        ),
        (
            "packs/tutoring/blueprints/report_section.yaml",
            "update:\n  fields: [summary, progress, homework, next_steps, subject, rating_overall, rating_attention, rating_engagement, rating_participation, rating_understanding, rating_focus, rating_motivation, rating_autonomy, activities, activities_other, confidential_note, cross_curricular, advice_to_pupil, message_to_pupil, message_to_parent, subject_1_id, subject_2_id, subject_3_id, feeling, feeling_id, activity_ids, comment]",
            "update:\n  fields: [summary, progress, homework, next_steps, subject, rating_overall, rating_attention, rating_engagement, rating_participation, rating_understanding, rating_focus, rating_motivation, rating_autonomy, activities, activities_other, confidential_note, cross_curricular, advice_to_pupil, message_to_pupil, message_to_parent, subject_1_id, subject_2_id, subject_3_id, feeling, feeling_id, activity_ids, comment, returned_reason]",
        ),
        (
            "packs/tutoring/blueprints/report_section.yaml",
            "indexes:\n",
            "indexes:\n  - { name: report_sections_reason_probe, columns: [tenant_id, beneficiary_id, returned_reason], unique: true }\n",
        ),
    ]);
    let Some(w) = world_on(man).await else { return };
    // The probe index is in the patched pack's catalog; the test database gets it here (the generated migration
    // holds the pack's own indexes only).
    w.db.exec(
        "CREATE UNIQUE INDEX report_sections_reason_probe ON report_sections (tenant_id, beneficiary_id, returned_reason)",
    )
    .await;
    w.clock(at("2026-11-04T17:00:00Z")).await;
    let sec = complete_sections(&w, &["child", "child"]).await;
    let (a, c) = (sec[0].clone(), sec[1].clone());
    // `a` returned by the manager (reason `incomplete`); `c` validated. Both of the same child.
    for (s, cmd, who, inputs) in [
        (&a, "hand_in", "tutor", json!({})),
        (
            &a,
            "send_back",
            "manager",
            json!({ "reason": "incomplete" }),
        ),
        (&c, "hand_in", "tutor", json!({})),
        (&c, "approve", "manager", json!({})),
    ] {
        let (st, j) = w.command(&s["id"], cmd, who, inputs).await;
        assert_eq!(st, StatusCode::OK, "{cmd} by {who}: {j}");
    }
    let (_, cv) = w.get("report_section", &c["id"], "coord_a").await;
    assert_eq!(
        cv["author_id"],
        tutor_id(&w),
        "coordinator sees c's author: {cv}"
    );
    // The coordinator: the same refusal whether the value meets `a`'s hidden one or not.
    let mut answers = vec![];
    for reason in ["incomplete", "other"] {
        answers.push(
            w.patch(
                "report_section",
                &c["id"],
                "coord_a",
                json!({ "returned_reason": reason }),
            )
            .await,
        );
    }
    assert_eq!(
        (answers[0].0, code(&answers[0].1)),
        (StatusCode::FORBIDDEN, "field.hidden"),
        "coordinator's update meets a duplicate on a hidden field: {:?}",
        answers[0]
    );
    assert_eq!(
        answers[0], answers[1],
        "an update answer tells whether a hidden value is taken"
    );
    let (st, j) = w
        .command(
            &c["id"],
            "reopen",
            "coord_a",
            json!({ "detail": "Fix the dates" }),
        )
        .await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::FORBIDDEN, "field.hidden"),
        "coordinator's command writes a unique index naming a hidden field: {j}"
    );
    let flags = |who: &'static str| {
        let w = &w;
        let id = c["id"].clone();
        async move { w.get("report_section", &id, who).await.1["_can"].clone() }
    };
    assert_eq!(
        flags("coord_a").await["reopen"],
        false,
        "coordinator's reopen flag"
    );
    assert_eq!(
        flags("manager").await["reopen"],
        true,
        "manager's reopen flag"
    );
    // The page's `create` flag says the same: a create writes every column of the unique index.
    let can_create = |who: &'static str| {
        let w = &w;
        async move {
            let (st, j) = w
                .call("GET", "/v1/records/report_section?limit=1", who, None)
                .await;
            assert_eq!(st, StatusCode::OK, "{j}");
            j["can"]["create"].clone()
        }
    };
    assert_eq!(can_create("manager").await, true, "manager's create flag");
    // The manager: the honest answers.
    let (st, j) = w
        .patch(
            "report_section",
            &c["id"],
            "manager",
            json!({ "returned_reason": "incomplete" }),
        )
        .await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::CONFLICT, "record.duplicate"),
        "{j}"
    );
    let (st, j) = w
        .patch(
            "report_section",
            &c["id"],
            "manager",
            json!({ "returned_reason": "other" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    w.done().await;
}

/// Field masks in the history (ADR 004): a command whose caller `fields` may set an internal field (a probe:
/// `approve` takes the reason) is left out of the history of a reader without `view_internal`, with every entry
/// of its transaction (here an automation's run entry, written with it). Staff read both; the parent reads the
/// rest (GQ1).
#[tokio::test]
async fn history_leaves_out_writes_that_may_set_a_hidden_field_and_their_transaction() {
    // Approving may then set a hidden field, so no shipped automation may tell of it (refused at load).
    let man = without_conflicts(&[
        (
            "packs/tutoring/blueprints/report_section.yaml",
            "    label: command.report_section.approve\n",
            "    label: command.report_section.approve\n    fields: [returned_reason]\n",
        ),
        (
            "packs/tutoring/automations.yaml",
            "state_entered: { entity: report_section, states: [validated] }",
            "record_created: { entity: report_section }",
        ),
    ]);
    let Some(w) = world_on(man).await else { return };
    w.clock(at("2026-11-04T17:00:00Z")).await;
    let s = complete_sections(&w, &["child"]).await.remove(0);
    for (cmd, who) in [("hand_in", "tutor"), ("approve", "coord_a")] {
        let (st, j) = w.command(&s["id"], cmd, who, json!({})).await;
        assert_eq!(st, StatusCode::OK, "{cmd}: {j}");
    }
    // An entry no other rule hides, in the approval's transaction (same time) and once more after it: the second shows
    // that the time alone hides the first.
    w.db.exec(&format!(
        "INSERT INTO trail (tenant_id, id, entity, record_id, action, actor_id, subject_id, cause, at) \
         SELECT tenant_id, gen_random_uuid(), entity, record_id, 'probe', actor_id, subject_id, 'timer', at + later \
         FROM trail, (VALUES (interval '0'), (interval '1 second')) v(later) WHERE record_id = '{}' AND action = 'approve'",
        s["id"].as_str().unwrap()
    ))
    .await;
    let actions = |who: &'static str| {
        let w = &w;
        let path = format!("/v1/history/report_section/{}", s["id"].as_str().unwrap());
        async move {
            let (st, h) = w.call("GET", &path, who, None).await;
            assert_eq!(st, StatusCode::OK, "{h}");
            h["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| e["action"].as_str().unwrap().to_string())
                .collect::<Vec<_>>()
        }
    };
    let probes = |l: &[String]| l.iter().filter(|a| *a == "probe").count();
    let staff = actions("coord_a").await;
    assert_eq!(probes(&staff), 2, "{staff:?}");
    for a in ["approve", "hand_in"] {
        assert!(
            staff.iter().any(|x| x == a),
            "staff history lacks {a}: {staff:?}"
        );
    }
    let parent = actions("parent").await;
    assert!(parent.iter().any(|x| x == "hand_in"), "{parent:?}");
    assert!(
        !parent.iter().any(|x| x == "approve"),
        "parent reads a command whose fields may set a hidden field: {parent:?}"
    );
    assert_ne!(
        probes(&parent),
        2,
        "parent reads an entry of a hidden write's transaction: {parent:?}"
    );
    assert_eq!(
        probes(&parent),
        1,
        "the probe is hidden for another reason than its time, so this test shows nothing: {parent:?}"
    );
    w.done().await;
}

/// Field masks and related records (ADR 004): a write whose new row points a relation at a record the caller
/// cannot see answers exactly as one pointing at no record: the related record's internal fields are never looked
/// up past the caller's view (a probe: a score row may move to another section, read with the caller's rights).
#[tokio::test]
async fn a_relation_to_an_invisible_record_answers_like_a_missing_one() {
    let man = without_conflicts(&[
        (
            "packs/tutoring/blueprints/report_score.yaml",
            "  section: { entity: report_section, on: section_id, read: kernel }\n",
            "  section: { entity: report_section, on: section_id }\n",
        ),
        (
            "packs/tutoring/blueprints/report_score.yaml",
            "update:\n  fields: [score, attitude, comment, removed_at]\n  edge_fields: [score, attitude, comment]",
            "update:\n  fields: [score, attitude, comment, removed_at, section_id]",
        ),
    ]);
    let Some(w) = world_on(man).await else { return };
    w.clock(at("2026-11-04T17:00:00Z")).await;
    let own = complete_sections(&w, &["child"]).await.remove(0);
    // A section of site B, which the site A coordinator cannot see.
    let (_, rep_b) = w
        .session(
            w.site_b,
            "tutor_b",
            "child2",
            &[("tutor_b", "provider"), ("child2", "beneficiary")],
            "2026-11-04T16:00:00Z",
        )
        .await;
    assert_eq!(w.open(rep_b, "tutor_b").await.0, StatusCode::OK);
    let other = w.sections(rep_b, "tutor_b").await["tutor_b"].clone();
    assert_eq!(
        w.get("report_section", &other["id"], "coord_a").await.0,
        StatusCode::NOT_FOUND,
        "the coordinator sees a site B section"
    );
    let score = w.scores(&own, "coord_a").await[0].clone();
    let mut answers = vec![];
    for target in [other["id"].clone(), json!(Uuid::new_v4().to_string())] {
        answers.push(
            w.patch(
                "report_score",
                &score["id"],
                "coord_a",
                json!({ "section_id": target }),
            )
            .await,
        );
    }
    assert_eq!(
        answers[0], answers[1],
        "a relation to an invisible record answers unlike one to no record"
    );
    assert_eq!(answers[0].0, StatusCode::NOT_FOUND, "{:?}", answers[0]);
    w.done().await;
}

/// Field masks through a relation read with the kernel's rights (ADR 004): a score row's rule reads its section
/// (`read: kernel`, a fixed parent link) whether the writer sees it or not. A role that edits score rows but cannot
/// see sections at all (a probe: the manager) is refused `field.hidden` where the rule reads the section's author, and
/// its flag is off; a coordinator who may see the section writes the row (GQ1).
#[tokio::test]
async fn a_kernel_read_relation_hides_its_records_internal_fields_from_who_cannot_see_them() {
    let man = without_conflicts(&[
        (
            "packs/tutoring/access/policies.cedar",
            "permit (principal in Role::\"manager\", action in [Action::\"view\", Action::\"view_internal\"], resource is ReportSection)",
            "permit (principal in Role::\"manager\", action == Action::\"view\", resource is Report)",
        ),
        (
            "packs/tutoring/access/policies.cedar",
            "permit (principal in Role::\"manager\", action == Action::\"view\", resource is ReportScore)",
            "permit (principal in Role::\"manager\", action in [Action::\"view\", Action::\"edit\"], resource is ReportScore)",
        ),
    ]);
    let Some(w) = world_on(man).await else { return };
    w.clock(at("2026-11-04T17:00:00Z")).await;
    let s = complete_sections(&w, &["child"]).await.remove(0);
    assert_eq!(
        w.get("report_section", &s["id"], "manager").await.0,
        StatusCode::NOT_FOUND,
        "the manager sees the section"
    );
    let score = w.scores(&s, "coord_a").await[0].clone();
    let (st, j) = w.get("report_score", &score["id"], "manager").await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        j["_can"]["edit"], false,
        "manager's score flag where the rule reads an unseen section's author: {j}"
    );
    let (st, j) = w
        .patch(
            "report_score",
            &score["id"],
            "manager",
            json!({ "comment": "Fine" }),
        )
        .await;
    assert_eq!(
        (st, code(&j), &j["params"]["field"]),
        (
            StatusCode::FORBIDDEN,
            "field.hidden",
            &json!("section.author_id")
        ),
        "manager writes a score row whose section they cannot see: {j}"
    );
    let (st, j) = w
        .patch(
            "report_score",
            &score["id"],
            "coord_a",
            json!({ "comment": "Good" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "coordinator writes the score row: {j}");
    w.done().await;
}

/// The report form is config (demo lane A2): a tutor writes the subject, eight ratings from 1 to 5 and the
/// activities (a multi-select) on their own section through the records route; each rule refuses with its code
/// (a rating out of range, an unknown or repeated activity, a value that is not a list), the valid write first
/// (GQ1); a draft may hold no activity, handing it in needs one; handed in, the fields are locked with the text.
#[tokio::test]
async fn the_report_form_takes_ratings_and_activities_from_config() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-11-04T17:00:00Z")).await;
    let s = complete_sections(&w, &["child"]).await.remove(0);
    let ratings = RATINGS;
    let mut body = json!({ "subject": "Fractions", "activities": ["exercises", "discussion"] });
    for (i, r) in ratings.iter().enumerate() {
        body[*r] = json!((i % 5) as i64 + 1);
    }
    let (st, j) = w.patch("report_section", &s["id"], "tutor", body).await;
    assert_eq!(st, StatusCode::OK, "the valid form is written: {j}");
    assert_eq!(
        (&j["subject"], &j["rating_autonomy"], &j["activities"]),
        (
            &json!("Fractions"),
            &json!(3),
            &json!(["exercises", "discussion"])
        ),
        "{j}"
    );
    let refused = |body: J| {
        let w = &w;
        let id = s["id"].clone();
        async move {
            let (st, j) = w.patch("report_section", &id, "tutor", body).await;
            (st, code(&j).to_string(), j["params"].clone())
        }
    };
    for (body, want, params) in [
        (
            json!({ "rating_focus": 0 }),
            "field.too_small",
            json!({ "field": "rating_focus", "min": 1 }),
        ),
        (
            json!({ "rating_focus": 6 }),
            "field.too_large",
            json!({ "field": "rating_focus", "max": 5 }),
        ),
        (
            json!({ "activities": ["exercises", "swimming"] }),
            "field.not_an_option",
            json!(null),
        ),
        (
            json!({ "activities": ["reading", "reading"] }),
            "field.repeated_option",
            json!({ "field": "activities", "value": "reading" }),
        ),
        (
            json!({ "activities": "reading" }),
            "field.wrong_type",
            json!({ "field": "activities" }),
        ),
    ] {
        let (st, code, got) = refused(body.clone()).await;
        assert_eq!(
            (st, code.as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, want),
            "{body}: {got}"
        );
        if !params.is_null() {
            assert_eq!(got, params, "{body}");
        }
    }
    // The bounds themselves are taken; an empty list of activities is a choice of none.
    let (st, j) = w
        .patch(
            "report_section",
            &s["id"],
            "tutor",
            json!({ "rating_focus": 1, "rating_motivation": 5, "activities": [] }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // A draft may hold no activity; handing it in needs at least one.
    let (st, j) = w.command(&s["id"], "hand_in", "tutor", json!({})).await;
    assert_eq!(
        (st, code(&j), &j["params"]["field"]),
        (
            StatusCode::CONFLICT,
            "command.field_required",
            &json!("activities")
        ),
        "a section handed in without an activity: {j}"
    );
    // The row flag says the same, every guard holding: off with no activity, on once there is one (GA5).
    let can = || {
        let w = &w;
        let id = s["id"].clone();
        async move { w.get("report_section", &id, "tutor").await.1["_can"]["hand_in"].clone() }
    };
    assert_eq!(can().await, json!(false), "hand_in flag with no activity");
    let (st, j) = w
        .patch(
            "report_section",
            &s["id"],
            "tutor",
            json!({ "activities": ["reading"] }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(can().await, json!(true), "hand_in flag with an activity");
    // Handed in: the form is locked with the section's text.
    let (st, j) = w.command(&s["id"], "hand_in", "tutor", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // The coordinator's observation: written by staff through `observe`, never by the author, nor by an update.
    let (st, j) = w
        .command(
            &s["id"],
            "observe",
            "coord_a",
            json!({ "text": "Careful work" }),
        )
        .await;
    assert_eq!(
        (st, &j["coordinator_observation"], &j["status"]),
        (StatusCode::OK, &json!("Careful work"), &json!("submitted")),
        "staff observe a handed-in section: {j}"
    );
    let (st, j) = w
        .command(&s["id"], "observe", "tutor", json!({ "text": "Mine" }))
        .await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::CONFLICT, "report_section.own_section"),
        "the author observes their own section: {j}"
    );
    let (st, j) = w
        .patch(
            "report_section",
            &s["id"],
            "coord_a",
            json!({ "coordinator_observation": "x" }),
        )
        .await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::UNPROCESSABLE_ENTITY, "field.not_updatable"),
        "an update writes the observation: {j}"
    );
    let (st, j) = w
        .patch(
            "report_section",
            &s["id"],
            "tutor",
            json!({ "rating_focus": 2 }),
        )
        .await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::CONFLICT, "report_section.locked"),
        "a handed-in section's rating: {j}"
    );
    w.done().await;
}

/// Field masks and `requires` (review of kernel#63): a command whose only read of an internal field is a required
/// field (a probe: `requires: [summary]`, the summary internal) is refused `field.hidden` to a caller who may not
/// `view_internal` the section, with the same answer whether the summary is written or empty (a draft probe, so the
/// empty one is a real state), and its flag is off; a coordinator who may see it runs it and sees the flag on (GQ1).
#[tokio::test]
async fn a_required_hidden_field_is_refused_like_any_hidden_read() {
    let man = without_conflicts(&[
        (
            "packs/tutoring/access/policies.cedar",
            "permit (principal in Role::\"manager\", action in [Action::\"view\", Action::\"view_internal\"], resource is ReportSection)\nwhen { resource.tenant == principal.tenant };",
            "permit (principal in Role::\"manager\", action in [Action::\"view\", Action::\"edit\"], resource is ReportSection)\nwhen { resource.tenant == principal.tenant };",
        ),
        (
            "packs/tutoring/blueprints/report_section.yaml",
            "  observe:\n",
            "  probe:\n    label: command.report_section.observe\n    from: [draft]\n    to: draft\n    by: [user]\n    requires: [summary]\n  observe:\n",
        ),
        (
            "packs/tutoring/modules/reporting.yaml",
            "report_section.observe,",
            "report_section.observe, report_section.probe,",
        ),
    ]);
    let Some(w) = world_on(man).await else { return };
    w.clock(at("2026-11-04T17:00:00Z")).await;
    let sec = complete_sections(&w, &["child", "child2"]).await;
    // Two drafts: one summary written, one empty.
    for (s, summary) in sec.iter().zip([json!("Fractions"), J::Null]) {
        let (st, j) = w
            .patch(
                "report_section",
                &s["id"],
                "tutor",
                json!({ "summary": summary }),
            )
            .await;
        assert_eq!((st, &j["status"]), (StatusCode::OK, &json!("draft")), "{j}");
    }
    let (_, j) = w.get("report_section", &sec[1]["id"], "coord_a").await;
    assert_eq!(j["summary"], J::Null, "the second summary is empty: {j}");
    let flag = |s: &J, who: &'static str| {
        let w = &w;
        let id = s["id"].clone();
        async move { w.get("report_section", &id, who).await.1["_can"]["probe"].clone() }
    };
    // The coordinator: the flag on, the command runs.
    assert_eq!(
        flag(&sec[0], "coord_a").await,
        json!(true),
        "coordinator's flag"
    );
    let (st, j) = w
        .command(&sec[0]["id"], "probe", "coord_a", json!({}))
        .await;
    assert_eq!(st, StatusCode::OK, "coordinator runs the probe: {j}");
    // The manager: off on both rows, and the same refusal whatever the summary holds.
    let mut answers = vec![];
    for s in &sec {
        assert_eq!(
            flag(s, "manager").await,
            json!(false),
            "manager's flag where a required field is hidden"
        );
        answers.push(w.command(&s["id"], "probe", "manager", json!({})).await);
    }
    assert_eq!(
        (
            answers[0].0,
            code(&answers[0].1),
            &answers[0].1["params"]["field"]
        ),
        (StatusCode::FORBIDDEN, "field.hidden", &json!("summary")),
        "manager runs a command requiring a hidden field: {:?}",
        answers[0]
    );
    assert_eq!(
        answers[0], answers[1],
        "the answer varies with the hidden summary"
    );
    w.done().await;
}

/// G61 + G8 (KD3): a list of report sections shows each one's session title and date, the date kept in step when the
/// session moves, and filters on the session's kind. A label reads and is rewritten in its own agency only: another
/// agency's session with the very same id neither dates our sections nor moves them.
#[tokio::test]
async fn report_sections_show_their_sessions_title_and_date() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-10-24T12:00:00Z")).await;
    let (occ, rep) = w
        .session(
            w.site_a,
            "tutor",
            "child",
            &[("tutor", "provider"), ("child", "beneficiary")],
            "2026-10-24T16:00:00Z",
        )
        .await;
    // Another agency holds a session with our session's id (ids are per agency), at another time, and its
    // coordinator may move it.
    let other = w.id["other"];
    for sql in [
        format!(
            "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, status, title, starts_at, ends_at)
             SELECT tenant_id, '{occ}', org_unit_id, actor_id, actor_id, 'planned', 'Foreign', '2027-11-30T09:00:00Z', '2027-11-30T10:00:00Z'
             FROM memberships WHERE actor_id = '{other}'"
        ),
        format!(
            "UPDATE memberships SET role = 'coordinator', scope = to_jsonb(ARRAY[org_unit_id::text]) WHERE actor_id = '{other}'"
        ),
    ] {
        w.db.exec(&sql).await;
    }
    let (st, j) = w.open(rep, "coord_a").await;
    assert_eq!(st, StatusCode::OK, "the module opens the section: {j}");
    let row = |who: &'static str| {
        let w = &w;
        async move {
            let all = w.sections(rep, who).await;
            assert_eq!(all.len(), 1, "{who}: one section");
            all.into_values().next().unwrap()
        }
    };
    let when = |j: &J| {
        (
            j["occurrence_title"].clone(),
            j["occurrence_starts_at"].as_str().map(|s| {
                DateTime::parse_from_rfc3339(s)
                    .expect("a timestamp")
                    .with_timezone(&Utc)
            }),
        )
    };
    let first = (json!("Maths"), Some(at("2026-10-24T15:00:00Z")));
    for who in ["tutor", "coord_a"] {
        assert_eq!(
            when(&row(who).await),
            first,
            "{who}: the section names its session's title and start"
        );
    }
    // The kind filters the list (a session's kind is fixed at creation).
    let n = |q: &'static str| {
        let w = &w;
        async move {
            w.ok(
                "GET",
                &format!("/v1/records/report_section?{q}"),
                "coord_a",
                None,
            )
            .await["items"]
                .as_array()
                .unwrap()
                .len()
        }
    };
    assert_eq!(
        (
            n("f.occurrence_kind=tutorial").await,
            n("f.occurrence_kind=meeting").await
        ),
        (1, 0),
        "f.occurrence_kind filters the sections by their session's kind"
    );
    let mv = |who: &'static str, start: &'static str, end: &'static str| {
        let w = &w;
        async move {
            w.call(
                "POST",
                &format!("/v1/commands/occurrences/{occ}/move"),
                who,
                Some(json!({ "inputs": {
                    "starts_at": start, "ends_at": end, "reason": "schedule_change",
                } })),
            )
            .await
        }
    };
    // The other agency moves its session of the same id: our sections keep our session's start.
    let (st, j) = mv("other", "2027-12-01T09:00:00Z", "2027-12-01T10:00:00Z").await;
    assert_eq!(
        st,
        StatusCode::OK,
        "the other agency moves its own session: {j}"
    );
    assert_eq!(
        when(&row("tutor").await),
        first,
        "another agency's move never rewrites our sections"
    );
    // Moved, our session's new start is the section's: the copy follows the field it copies.
    let (st, j) = mv("coord_a", "2026-10-25T15:00:00Z", "2026-10-25T16:00:00Z").await;
    assert_eq!(st, StatusCode::OK, "the move: {j}");
    assert_eq!(
        when(&row("tutor").await),
        (json!("Maths"), Some(at("2026-10-25T15:00:00Z"))),
        "a moved session's section shows its new start"
    );
    w.done().await;
}

/// A validated section after `set` (SQL), a published filter on its `field`, and a guardian who reads the section
/// without its internal fields.
async fn a_section_a_guardian_reads(w: &W, field: &str, set: &str) -> J {
    w.clock(at("2026-10-24T17:00:00Z")).await;
    let (_, rep) = w
        .session(
            w.site_a,
            "tutor",
            "child",
            &[("tutor", "provider"), ("child", "beneficiary")],
            "2026-10-24T16:00:00Z",
        )
        .await;
    assert_eq!(w.open(rep, "coord_a").await.0, StatusCode::OK);
    let sec = w.sections(rep, "tutor").await["tutor"].clone();
    let live = json!({ "format": "screen-overlays/1", "filters": [{ "page": "page.reports", "node": "filters",
        "items": [{ "id": "f_a", "field": field, "look": "text", "op": "contains" }] }] });
    w.db.exec(&format!(
        "UPDATE report_sections SET status = 'validated', {set};
         INSERT INTO ui_overlays (tenant_id, id, draft, live, version)
         VALUES ('{t}', gen_random_uuid(), '{live}', '{live}', 1)",
        t = w.tenant.0,
    ))
    .await;
    let set = format!(
        "{}\n{}",
        w.s.manifest.policies,
        r#"
permit (principal in Role::"parent", action == Action::"view", resource is ReportSection)
when { resource.tenant == principal.tenant && Role::"parent".children.contains(resource.beneficiary) };
"#
    );
    let k = &w.s.kernel;
    k.publish_policies(&w.ctx("admin"), &set).await.unwrap();
    let (st, j) = w.get("report_section", &sec["id"], "parent").await;
    assert_eq!(st, StatusCode::OK, "{j}");
    j
}

/// ADR 039 decision 5: a published filter on an internal field matches only for who reads that field. For a guardian
/// who reads the section without it, the list, its count, its values and its export answer the same whatever it holds.
#[tokio::test]
async fn a_published_filter_on_an_internal_field_tells_nothing_of_it() {
    let Some(w) = world().await else { return };
    let read = a_section_a_guardian_reads(&w, "comment", "comment = 'Tired today'").await;
    assert_eq!(read["comment"], J::Null, "{read}");
    let ask = async |who: &str, q: &str| {
        let list = w
            .ok("GET", &format!("/v1/records/report_section?{q}"), who, None)
            .await;
        let path = format!("/v1/records/report_section/count?{q}");
        let count = w.ok("GET", &path, who, None).await["total"].clone();
        let path = format!("/v1/records/report_section/values?field=status&{q}");
        let values = w.ok("GET", &path, who, None).await.to_string();
        let path = format!("/v1/records/report_section/export.csv?fields=status&{q}");
        let (st, file) = w.text(&path, who).await;
        assert_eq!(st, StatusCode::OK, "{who}: {file}");
        let rows = list["items"].as_array().unwrap().len();
        let lines = file.trim_end().lines().count() - 1;
        (rows, count, values.contains("validated"), lines)
    };
    let contains =
        "filter=%7B%22field%22:%22comment%22,%22op%22:%22contains%22,%22value%22:%22tired%22%7D";
    let no_row = (0, json!(0), false, 0);
    for q in ["f.comment=Tired%20today", contains] {
        assert_eq!(ask("coord_a", q).await, (1, json!(1), true, 1), "{q}");
        let got = ask("parent", q).await;
        assert_eq!(got, no_row, "AN INTERNAL FIELD told: {q}");
    }
    assert_eq!(ask("parent", "f.comment=Nope").await, no_row);
    w.done().await;
}

/// ADR 039 decision 6: a filter through an internal reference matches only for who reads that reference, whatever its
/// operator, though the subject itself is one every reader sees.
#[tokio::test]
async fn a_filter_through_an_internal_reference_tells_nothing_of_it() {
    let Some(w) = world().await else { return };
    let subject = Uuid::now_v7();
    w.db.exec(&format!(
        "INSERT INTO ref_items (tenant_id, id, kind, code, label, status)
         VALUES ('{}', '{subject}', 'subject', 'probe', 'Probe', 'active')",
        w.tenant.0
    ))
    .await;
    let set = format!("subject_1_id = '{subject}'");
    let read = a_section_a_guardian_reads(&w, "subject_1_id.label", &set).await;
    assert_eq!(read["subject_1_id"], J::Null, "{read}");
    let j = w
        .ok("GET", "/v1/records/ref_item?q=Probe", "parent", None)
        .await;
    assert_eq!(j["total"], json!(1), "{j}");
    let apart = r#"filter={"field":"subject_1_id.label","op":"not_in","values":["zz"]}"#;
    let apart = apart
        .replace('{', "%7B")
        .replace('}', "%7D")
        .replace('"', "%22");
    for q in ["f.subject_1_id.label=Probe", &apart] {
        let mut seen = vec![];
        for who in ["coord_a", "parent"] {
            let path = format!("/v1/records/report_section/count?{q}");
            let n = w.ok("GET", &path, who, None).await["total"].clone();
            let path = format!("/v1/records/report_section/values?field=status&{q}");
            let v = w.ok("GET", &path, who, None).await;
            seen.push((n, v.to_string().contains("validated")));
        }
        let want = [(json!(1), true), (json!(0), false)];
        assert_eq!(seen, want, "AN INTERNAL REFERENCE told: {q}");
    }
    w.done().await;
}

/// Reports and participants are filtered by the day of their session, for each reader among the rows they see.
#[tokio::test]
async fn lists_are_filtered_by_the_day_of_their_session() {
    let Some(w) = world().await else { return };
    w.clock(at("2026-10-24T17:00:00Z")).await;
    for (site, tutor, child, ended) in [
        (w.site_a, "tutor", "child", "2026-10-24T16:00:00Z"),
        (w.site_b, "tutor_b", "child2", "2026-10-20T16:00:00Z"),
    ] {
        let parts = [(tutor, "provider"), (child, "beneficiary")];
        let (occ, rep) = w.session(site, tutor, child, &parts, ended).await;
        assert_eq!(w.open(rep, "admin").await.0, StatusCode::OK);
        w.db.exec(&format!(
            "INSERT INTO session_feedback (tenant_id, id, occurrence_id, site_id, provider_id, beneficiary_id, status)
             VALUES ('{t}', '{}', '{occ}', '{site}', '{p}', '{}', 'complete');
             INSERT INTO event_summaries (tenant_id, id, occurrence_id, site_id, provider_id, status)
             VALUES ('{t}', '{}', '{occ}', '{site}', '{p}', 'to_fill')",
            Uuid::now_v7(),
            w.id[child],
            Uuid::now_v7(),
            t = w.tenant.0,
            p = w.id[tutor],
        ))
        .await;
    }
    for (entity, field) in [
        ("report_section", "session_at"),
        ("session_feedback", "session_at"),
        ("event_summary", "session_at"),
        ("participation", "occurrence_starts_at"),
    ] {
        let mut seen = vec![];
        for who in ["admin", "coord_a"] {
            for (from, to) in [("2026-10-20", "2026-10-21"), ("2026-10-24", "2026-10-25")] {
                let filter = format!(
                    "%7B%22field%22:%22{field}%22,%22op%22:%22range%22,%22from%22:%22{from}T00:00:00Z%22,%22to%22:%22{to}T00:00:00Z%22%7D"
                );
                let path = format!("/v1/records/{entity}?limit=100&filter={filter}");
                let j = w.ok("GET", &path, who, None).await;
                seen.push(j["total"].as_i64().unwrap());
            }
        }
        // one of each, or two participants, a session; North's coordinator sees nothing of the South one
        let n = if entity == "participation" { 2 } else { 1 };
        assert_eq!(seen, [n, n, 0, n], "THE DAY OF THE SESSION on {entity}");
    }
}

/// k-list-search-2: pairs, sessions and reports are found by a person's name, as far as the reader reads the name on the
/// row. In a pack where a parent may open every person's record, the author of a report stays hidden from them all the
/// same: neither shown nor found.
#[tokio::test]
async fn lists_are_found_by_the_names_their_reader_sees() {
    let anchor = "@id(\"coordinator-scope\")";
    let all = "@id(\"parent-reads-people\")\npermit (principal in Role::\"parent\", action == Action::\"view\", resource is Individual)\nwhen { principal.tenant == resource.tenant };\n\n@id(\"coordinator-scope\")";
    let man = without_conflicts(&[("packs/tutoring/access/policies.cedar", anchor, all)]);
    let Some(w) = world_on(man).await else { return };
    w.clock(at("2026-10-24T17:00:00Z")).await;
    for (who, site, first, kind) in [
        ("tutor", w.site_a, "Ann", "tutor"),
        ("tutor_b", w.site_b, "Bea", "tutor"),
        ("child", w.site_a, "Cleo", "learner"),
        ("child2", w.site_b, "Dora", "learner"),
    ] {
        w.db.exec(&format!(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id)
             VALUES ('{}', '{}', '{site}', '{first}', 'Doe', '{kind}', '{}')",
            w.tenant.0,
            Uuid::now_v7(),
            w.id[who]
        ))
        .await;
    }
    let ended = "2026-10-24T16:00:00Z";
    for (site, tutor, child) in [
        (w.site_a, "tutor", "child"),
        (w.site_b, "tutor_b", "child2"),
    ] {
        let parts = [(tutor, "provider"), (child, "beneficiary")];
        let (_, rep) = w.session(site, tutor, child, &parts, ended).await;
        assert_eq!(w.open(rep, "admin").await.0, StatusCode::OK);
        w.db.exec(&format!(
            "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, delivery_mode, provider_id,
               beneficiary_id, referent_id, starts_on, status)
             VALUES ('{}', '{}', '{site}', 'Weekly', '{}', 'in_person', '{}', '{}', '{}', '2026-10-01', 'active')",
            w.tenant.0,
            Uuid::now_v7(),
            Uuid::now_v7(),
            w.id[tutor],
            w.id[child],
            w.id["referent"]
        ))
        .await;
    }
    let found = async |entity: &str, words: &str, who: &str| {
        let path = format!("/v1/records/{entity}?limit=100&{words}");
        let j = w.ok("GET", &path, who, None).await;
        let rows = j["items"].as_array().unwrap().clone();
        assert_eq!(j["total"], json!(rows.len()), "{entity} {words}: {j}");
        rows
    };
    let names = |r: &J| {
        let of = |k: &str| r[k].as_str().unwrap_or("-").to_string();
        format!("{} {}", of("provider_label"), of("beneficiary_label"))
    };
    // (reader, words, what they find on the pairs and the sessions)
    let ann = "Ann Doe Cleo Doe";
    let bea = "Bea Doe Dora Doe";
    let both = vec![ann, bea];
    for (who, words, pairs, sessions) in [
        ("admin", "doe", both.clone(), both.clone()),
        ("admin", "ann", vec![ann], vec![ann]),
        ("admin", "dora%20BEA", vec![bea], vec![bea]),
        ("admin", "ann%20dora", vec![], vec![]),
        ("coord_a", "cleo", vec![ann], vec![ann]),
        ("coord_a", "dora", vec![], vec![]),
        ("tutor", "cleo", vec![ann], vec![ann]),
        ("tutor", "dora", vec![], vec![]),
        ("parent", "cleo", vec![ann], vec![ann]),
        ("parent", "ann", vec![ann], vec![ann]),
        ("parent", "dora", vec![], vec![]),
    ] {
        for (entity, want) in [("engagement", pairs), ("occurrence", sessions)] {
            let mut got: Vec<String> = found(entity, &format!("q={words}"), who)
                .await
                .iter()
                .map(names)
                .collect();
            got.sort();
            assert_eq!(got, want, "{who} FINDS {entity} by {words}");
        }
    }
    // Whoever supervises a pair finds it by the names the agency lets them read there.
    assert_eq!(found("engagement", "q=cleo", "referent").await.len(), 1);
    w.s.kernel
        .set_tenant_setting(
            &w.ctx("admin"),
            "names.supervisor_sees",
            json!(["provider"]),
        )
        .await
        .unwrap();
    assert_eq!(
        found("engagement", "q=cleo", "referent").await.len(),
        0,
        "FOUND by a name the agency hides from the supervisor"
    );
    assert_eq!(found("engagement", "q=ann", "referent").await.len(), 1);
    // A tutor finds their ended pair by the pupil's name for the days the agency allows, and by its title after.
    w.s.kernel
        .set_tenant_setting(&w.ctx("admin"), "names.provider_past_days", json!(7))
        .await
        .unwrap();
    for (ended, n) in [("2026-10-20", 1), ("2026-10-01", 0)] {
        w.db.exec(&format!("UPDATE engagements SET ended_at = '{ended}'"))
            .await;
        let rows = found("engagement", "q=cleo", "tutor").await;
        assert_eq!(rows.len(), n, "FOUND by the pupil of a pair ended {ended}");
        assert_eq!(found("engagement", "q=weekly", "tutor").await.len(), 1);
    }
    // Someone with two records reads as the first of those the reader may see, and is found by that one's name only.
    w.db.exec(&format!(
        "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id)
         VALUES ('{}', '00000000-0000-7000-8000-000000000001', '{}', 'Yan', 'Doe', 'staff', '{}')",
        w.tenant.0, w.site_b, w.id["tutor"]
    ))
    .await;
    for (who, words, n) in [
        ("admin", "q=yan", 1),
        ("admin", "q=ann", 0),
        ("coord_a", "q=yan", 0),
        ("coord_a", "q=ann", 1),
        ("referent", "q=yan", 1),
        ("referent", "q=ann", 0),
    ] {
        let rows = found("engagement", words, who).await;
        assert_eq!(rows.len(), n, "TWO RECORDS, {who} asks {words}: {rows:?}");
    }
    w.done().await;
}
