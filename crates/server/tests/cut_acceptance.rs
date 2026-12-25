//! Planning timed cut, step 15: the core acceptance tests of docs/planning-module.md §6 that main did not cover,
//! on the scenario set of `tests/seed/cut.json` (two agencies, built through real commands with the test clock
//! and channel capture, ADR 023; the browser tests seed the same file). Every "nothing happens" assertion first
//! asserts the positive case on the same data (GQ1). Conflicts (T3a, P2, P8) and F18 are written by their own
//! lanes with the features they need.
#![cfg(feature = "testkit")]

mod seed;

use kernel::testkit::TestDb;
use seed::Seeded;
use serde_json::{Value as J, json};
use server::Shared;

const CANCELLED: &str = "message.occurrence.cancelled";
const MOVED: &str = "message.occurrence.moved";

struct W {
    db: TestDb,
    s: Shared,
    /// In-person agency (two sites, rooms, a family with two children).
    a: Seeded,
    /// Remote agency (a pair and its series).
    r: Seeded,
}

async fn world() -> Option<W> {
    let (db, s) = seed::world().await?;
    let spec: J = serde_json::from_str(seed::CUT).expect("cut.json");
    let mut t = seed::seed(&db, &s, &spec).await.into_iter();
    let (_, a) = t.next().expect("in-person agency");
    let (_, r) = t.next().expect("remote agency");
    Some(W { db, s, a, r })
}

fn mv(start: &str, end: &str) -> J {
    json!({ "inputs": { "starts_at": start, "ends_at": end, "reason": "schedule_change" } })
}

fn cancel() -> J {
    json!({ "inputs": { "reason": "provider_unavailable" } })
}

impl W {
    async fn call(&self, method: &str, path: &str, tok: &str, body: Option<J>) -> (u16, J) {
        seed::call(&self.s, method, path, tok, None, body).await
    }

    async fn get(&self, path: &str, tok: &str) -> (u16, J) {
        self.call("GET", path, tok, None).await
    }

    /// Ids of the occurrences `tok` lists.
    async fn listed(&self, tok: &str) -> Vec<String> {
        let (st, j) = self.get("/v1/occurrences?limit=200", tok).await;
        assert_eq!(st, 200, "{j}");
        let mut v: Vec<String> = j["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["id"].as_str().unwrap().to_string())
            .collect();
        v.sort();
        v
    }

    /// (template, recipient, channel) of every message captured for a tenant, sorted.
    async fn sent(&self, t: &Seeded) -> Vec<(String, String, String)> {
        let (st, j) = self.get("/test/messages", t.tok("admin")).await;
        assert_eq!(st, 200, "{j}");
        let mut v: Vec<_> = j["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| {
                let s = |k: &str| m[k].as_str().unwrap_or_default().to_string();
                (s("template"), s("to"), s("channel"))
            })
            .collect();
        v.sort();
        v
    }

    async fn clock(&self, t: &Seeded, at: &str) {
        let (st, j) = self
            .call(
                "POST",
                "/test/clock",
                t.tok("admin"),
                Some(json!({ "set": at })),
            )
            .await;
        assert_eq!(st, 200, "{j}");
    }

    async fn run_timers(&self, t: &Seeded) {
        let (st, j) = self
            .call("POST", "/test/timers/run", t.tok("admin"), None)
            .await;
        assert_eq!(st, 200, "{j}");
        assert_eq!(
            (&j["jobs"]["dead"], &j["jobs"]["retried"]),
            (&json!(0), &json!(0)),
            "job failures: {j}"
        );
    }

    async fn done(self) {
        let W { db, s, .. } = self;
        drop(s);
        db.drop_db().await;
    }
}

fn msg(template: &str, to: uuid::Uuid, channel: &str) -> (String, String, String) {
    (template.into(), to.to_string(), channel.into())
}

/// The seed itself: both agencies are built, the move and the cancel went through their commands (history for
/// the browser tests), and the remote agency holds a pair and its series.
#[tokio::test]
async fn the_cut_scenarios_are_seeded_through_real_commands() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let (st, moved) = w
        .get(
            &format!("/v1/occurrences/{}", a.id("series_a.1")),
            a.tok("admin"),
        )
        .await;
    assert_eq!(st, 200, "{moved}");
    assert_eq!(moved["starts_at"], "2026-12-16T16:00:00Z", "{moved}");
    let (_, cancelled) = w
        .get(
            &format!("/v1/occurrences/{}", a.id("series_a.2")),
            a.tok("admin"),
        )
        .await;
    assert_eq!(cancelled["status"], "cancelled", "{cancelled}");
    // The room is on the record (no occurrence route takes one yet, so the seed writes it through the records port).
    let in_room = w
        .db
        .scalar(&format!(
            "SELECT count(*) FROM occurrences WHERE tenant_id = '{}' AND id = '{}' AND classroom_id = '{}'",
            a.tenant.0,
            a.id("room_session"),
            a.id("room_north")
        ))
        .await;
    assert_eq!(in_room, 1);
    let r = &w.r;
    let (st, pair) = w
        .get(
            &format!("/v1/records/engagement/{}", r.id("pair")),
            r.tok("remote"),
        )
        .await;
    assert_eq!(
        (st, &pair["delivery_mode"]),
        (200, &json!("remote")),
        "{pair}"
    );
    assert_eq!(w.listed(r.tok("parent_r")).await.len(), 4);
    w.done().await;
}

/// T12 (replay): the golden first run sends exactly one message per flow step, recipient and channel (the move,
/// the cancel and the one-off sessions of the seed); replaying every job of the tenant then sends and writes nothing new.
#[tokio::test]
async fn t12_golden_run_then_replaying_every_event_sends_nothing_new() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let mut want = vec![];
    for t in [MOVED, CANCELLED] {
        want.push(msg(t, a.id("child_1"), "in_app"));
        want.push(msg(t, a.id("tutor_a"), "in_app"));
    }
    // The family is told of the move, not of the cancel: the seed's cancel is a staff one (`coord_north`), and the
    // family hears of a provider's cancel only (F18, `event_actor.rs` asserts the provider case sends it).
    want.push(msg(MOVED, a.id("parent_1"), "sms"));
    // The seed's three one-off sessions are each announced to the child, the family and the tutor; its series once.
    for people in [
        ["child_1", "parent_1", "tutor_b"],
        ["child_2", "parent_1", "tutor_b"],
        ["child_3", "parent_2", "tutor_a"],
    ] {
        want.extend(people.map(|p| msg("message.occurrence.scheduled", a.id(p), "in_app")));
    }
    want.extend(
        ["child_1", "parent_1", "tutor_a"]
            .map(|p| msg("message.series.planned", a.id(p), "in_app")),
    );
    want.sort();
    let first = w.sent(a).await;
    assert_eq!(first, want, "golden first run");
    let rows = w.db.deliveries(a.tenant).await.len();
    let done = |v: Vec<kernel::testkit::JobEntry>| v.iter().filter(|j| j.state == "done").count();
    let ran = done(w.db.jobs(a.tenant).await);
    assert!(ran > 0, "jobs ran in the first run");
    // Replay: every finished job runs again.
    w.db.exec(&format!(
        "UPDATE jobs SET state = 'pending', next_at = '2000-01-01T00:00:00Z', lease_owner = NULL, lease_until = NULL \
         WHERE tenant_id = '{}' AND state = 'done'",
        a.tenant.0
    ))
    .await;
    w.run_timers(a).await;
    assert_eq!(
        done(w.db.jobs(a.tenant).await),
        ran,
        "every replayed job ran again"
    );
    assert_eq!(w.sent(a).await, first, "nothing new is sent");
    assert_eq!(
        w.db.deliveries(a.tenant).await.len(),
        rows,
        "nothing new is written"
    );
    w.done().await;
}

/// P1: a family member lists and opens only their own children's occurrences (both children); another family's
/// occurrence is 404 on get, move, cancel and report, including a report its own family reads once signed.
#[tokio::test]
async fn p1_families_reach_only_their_childrens_occurrences() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let all = w.listed(a.tok("admin")).await;
    assert_eq!(all.len(), 6 + 3, "series and three one-offs");
    let south = a.id("south_a").to_string();
    let mut want: Vec<String> = all.iter().filter(|i| **i != south).cloned().collect();
    want.sort();
    assert_eq!(
        w.listed(a.tok("parent_1")).await,
        want,
        "parent_1: both children"
    );
    assert_eq!(
        w.listed(a.tok("parent_2")).await,
        vec![south.clone()],
        "parent_2: their child"
    );
    for k in ["series_a.0", "oneoff_b"] {
        let id = a.id(k);
        let (st, _) = w
            .get(&format!("/v1/occurrences/{id}"), a.tok("parent_1"))
            .await;
        assert_eq!(st, 200, "own child {k}");
        // parent_1 sees it but may not act on it (403): parent_2's 404 below is scope, not role.
        for (c, b) in [
            ("move", mv("2027-02-02T15:00:00Z", "2027-02-02T16:00:00Z")),
            ("cancel", cancel()),
        ] {
            let p = format!("/v1/commands/occurrences/{id}/{c}");
            let (st, j) = w.call("POST", &p, a.tok("parent_1"), Some(b)).await;
            assert_eq!(st, 403, "parent_1 {c} {k}: {j}");
        }
        let refused = [
            ("GET", format!("/v1/occurrences/{id}"), None),
            (
                "POST",
                format!("/v1/commands/occurrences/{id}/move"),
                Some(mv("2027-02-02T15:00:00Z", "2027-02-02T16:00:00Z")),
            ),
            (
                "POST",
                format!("/v1/commands/occurrences/{id}/cancel"),
                Some(cancel()),
            ),
        ];
        for (m, p, b) in refused {
            let (st, j) = w.call(m, &p, a.tok("parent_2"), b).await;
            assert_eq!(st, 404, "parent_2 {m} {p}: {j}");
        }
    }
    // Report: series_a.0 (2026-12-08 15:00-16:00 UTC) is delivered, its report signed by the tutor; the
    // family reads it, the other family gets 404.
    let id = a.id("series_a.0");
    w.clock(a, "2026-12-08T15:01:00Z").await;
    for party in ["tutor_a", "child_1"] {
        let body =
            json!({ "occurrence_id": id, "party_id": a.id(party), "at": "2026-12-08T15:01:00Z" });
        let (st, j) = w
            .call("POST", "/test/webhooks/joined", a.tok("admin"), Some(body))
            .await;
        assert!((200..300).contains(&st), "{st} {j}");
    }
    w.clock(a, "2026-12-08T16:16:00Z").await;
    w.run_timers(a).await;
    let report = format!("/v1/occurrences/{id}/report");
    let (st, r) = w.get(&report, a.tok("tutor_a")).await;
    assert_eq!((st, &r["status"]), (200, &json!("draft")), "{r}");
    let rid = r["id"].as_str().unwrap();
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/reports/{rid}/sign"),
            a.tok("tutor_a"),
            None,
        )
        .await;
    assert_eq!(st, 200, "{j}");
    let (st, r) = w.get(&report, a.tok("parent_1")).await;
    assert_eq!((st, &r["status"]), (200, &json!("signed")), "{r}");
    let (st, j) = w.get(&report, a.tok("parent_2")).await;
    assert_eq!(st, 404, "parent_2 on the report: {j}");
    w.done().await;
}

/// P4: a provider moves and cancels only the sessions they deliver; providers and family members cannot create
/// an occurrence (deny by default).
#[tokio::test]
async fn p4_providers_act_on_their_own_sessions_only() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let path = |k: &str, c: &str| format!("/v1/commands/occurrences/{}/{c}", a.id(k));
    let slot = || mv("2027-01-07T15:00:00Z", "2027-01-07T16:00:00Z");
    // Someone else's session: 404 for both commands.
    for (who, k) in [("tutor_b", "series_a.3"), ("tutor_a", "oneoff_b")] {
        for (c, b) in [("move", slot()), ("cancel", cancel())] {
            let (st, j) = w.call("POST", &path(k, c), a.tok(who), Some(b)).await;
            assert_eq!(st, 404, "{who} {c} {k}: {j}");
        }
    }
    // Their own: both succeed.
    let (st, j) = w
        .call(
            "POST",
            &path("series_a.3", "move"),
            a.tok("tutor_a"),
            Some(slot()),
        )
        .await;
    assert_eq!(st, 200, "{j}");
    let (st, j) = w
        .call(
            "POST",
            &path("oneoff_b", "cancel"),
            a.tok("tutor_b"),
            Some(cancel()),
        )
        .await;
    assert_eq!(st, 200, "{j}");
    let create = json!({ "site_id": a.id("north"), "provider_id": a.id("tutor_a"),
                         "beneficiary_id": a.id("child_1"), "title": "Extra",
                         "starts_at": "2027-01-08T15:00:00Z", "ends_at": "2027-01-08T16:00:00Z" });
    let (st, j) = w
        .call(
            "POST",
            "/v1/occurrences",
            a.tok("coord_north"),
            Some(create.clone()),
        )
        .await;
    assert_eq!(st, 201, "staff create: {j}");
    for who in ["tutor_a", "parent_1"] {
        let (st, j) = w
            .call("POST", "/v1/occurrences", a.tok(who), Some(create.clone()))
            .await;
        assert_eq!(st, 403, "{who} create: {j}");
    }
    w.done().await;
}

/// The reports scenario (`tests/seed/reports.json`, for the reports screens and their live tests): one past session
/// with its section written, handed in and validated, one with its section opened as a draft. Staff read both; the
/// family of the validated one reads it without its internal fields.
#[tokio::test]
async fn the_reports_scenario_seeds_a_draft_and_a_validated_section() {
    let Some((db, s)) = seed::world().await else {
        return;
    };
    let spec: J = serde_json::from_str(seed::REPORTS).expect("reports.json");
    let (_, t) = seed::seed(&db, &s, &spec).await.remove(0);
    let section = |k: &str| format!("/v1/records/report_section/{}", t.id(k));
    let get = |path: String, who: &'static str| {
        let (s, t) = (&s, &t);
        async move { seed::call(s, "GET", &path, t.tok(who), None, None).await }
    };
    let (st, done) = get(section("section_done.0"), "coordinator").await;
    assert_eq!((st, &done["status"]), (200, &json!("validated")), "{done}");
    let (st, draft) = get(section("section_draft.0"), "tutor").await;
    assert_eq!((st, &draft["status"]), (200, &json!("draft")), "{draft}");
    // The family of the validated section reads what is written for it (the messages), never its internal fields
    // (who wrote it, why it was returned, the assessment); the other family reads neither, and nobody's family reads
    // the draft. Staff read the summary.
    assert_eq!(done["summary"], json!("Fractions and decimals"), "{done}");
    let (st, j) = get(section("section_done.0"), "parent").await;
    assert_eq!(
        (st, &j["message_to_parent"], &j["summary"], &j["author_id"]),
        (200, &json!("A good start to the term"), &J::Null, &J::Null),
        "{j}"
    );
    for (k, who) in [
        ("section_done.0", "parent2"),
        ("section_draft.0", "parent2"),
        ("section_draft.0", "parent"),
    ] {
        assert_eq!(get(section(k), who).await.0, 404, "{who} on {k}");
    }
    db.drop_db().await;
}
