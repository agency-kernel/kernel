//! `GET /v1/settings/automations` over HTTP (ADR 008 amendment of 22 Dec, point 5): each live flow with what a
//! tenant may change and its range, the declared and the effective timing, off, paused and shadow with their level,
//! and the burst a drafted timing would cause on publish; the same access as `GET /v1/settings` (a tutor's answer is
//! the GET's 403). Cross-tenant and no-action probes of this route run with every `Settings` route of `routes.yaml`
//! in `tests/settings.rs`.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, Record, Records, RequestCtx, TenantId, Uuid, Value};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, app};
use tower::ServiceExt;

const PATH: &str = "/v1/settings/automations";
const AUTO: &str = "packs/tutoring/automations.yaml";

/// The header of the live (highest) version of `flow` in the tutoring pack, and its number: the `tenant:` block goes on
/// the version that runs, whichever version main adds next (rev8 #369).
fn live(flow: &str) -> (String, u32) {
    let sources = manifest::tutoring_sources();
    let text = sources
        .files
        .iter()
        .find(|(p, _)| *p == AUTO)
        .unwrap_or_else(|| panic!("no {AUTO}"))
        .1;
    let head = format!("  - id: {flow}\n    version: ");
    let n = text
        .match_indices(&head)
        .filter_map(|(i, _)| {
            text[i + head.len()..]
                .split('\n')
                .next()?
                .parse::<u32>()
                .ok()
        })
        .max()
        .unwrap_or_else(|| panic!("no {flow} in {AUTO}"));
    (format!("{head}{n}\n"), n)
}

/// The tutoring pack with a `tenant:` block on the live session reminder (a day offset from -3 to -1, can be turned
/// off) and on the live evening reminder (a time from 16:00 to 20:00).
fn pack() -> &'static manifest::Manifest {
    let (rel, _) = live("session_reminder");
    let (sch, _) = live("evening_reminder");
    let edits = [
        (
            AUTO,
            rel.clone(),
            format!(
                "{rel}    tenant: {{ can_turn_off: true, offset: {{ days: {{ min: -3, max: -1 }} }} }}\n"
            ),
        ),
        (
            AUTO,
            sch.clone(),
            format!("{sch}    tenant: {{ at: {{ from: \"16:00\", to: \"20:00\" }} }}\n"),
        ),
    ];
    let owned: Vec<(String, String)> = manifest::tutoring_sources()
        .files
        .iter()
        .map(|(p, t)| {
            let mut t = t.to_string();
            for (path, from, to) in &edits {
                if p == path {
                    assert!(t.contains(from), "{path} lost {from:?}");
                    t = t.replacen(from, to, 1);
                }
            }
            (p.to_string(), t)
        })
        .collect();
    let m = manifest::Manifest::from_sources(&manifest::Sources {
        files: owned
            .iter()
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect(),
    })
    .unwrap_or_else(|e| panic!("{e}"));
    Box::leak(Box::new(m))
}

struct W {
    db: TestDb,
    s: Arc<AppState>,
}

/// A tenant with a network and one site under it, a coordinator (the pack's admin role) over the network, a tutor
/// and a parent.
struct T {
    site: Uuid,
    boss: RequestCtx,
    admin: String,
    tutor: String,
    parent: String,
}

impl W {
    async fn call(&self, method: &str, path: &str, tok: &str, body: Option<J>) -> (u16, J) {
        let b = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {tok}"));
        let req = match body {
            Some(j) => b
                .header("content-type", "application/json")
                .body(Body::from(j.to_string()))
                .unwrap(),
            None => b.body(Body::empty()).unwrap(),
        };
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status().as_u16();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    async fn tenant(&self) -> T {
        let tenant = TenantId(Uuid::new_v4());
        self.db.add_tenant(tenant, true).await;
        let (net, site) = (Uuid::new_v4(), Uuid::new_v4());
        self.db
            .add_org_named(tenant, &[(net, None, "Network"), (site, Some(net), "Site")])
            .await;
        let mut actors = vec![];
        for (role, scope) in [
            ("coordinator", vec![net]),
            ("tutor", vec![]),
            ("parent", vec![]),
        ] {
            let a = ActorId(Uuid::new_v4());
            if role == "coordinator" {
                // The admin role (`admin.roles`) is the manager: the admin holds it beside the coordinator role.
                self.db.bootstrap_admin(tenant, a, net, &scope).await;
            } else {
                self.db.bootstrap_member(tenant, a, net, role, &scope).await;
            }
            actors.push(a);
        }
        let tok = |a: ActorId| self.s.auth.issue(tenant, a, 3600).unwrap();
        T {
            site,
            boss: RequestCtx::user(tenant, actors[0]),
            admin: tok(actors[0]),
            tutor: tok(actors[1]),
            parent: tok(actors[2]),
        }
    }
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let man = pack();
    let s = Arc::new(AppState {
        kernel: Arc::new(db.kernel(clock.clone()).with_manifest(man)),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    Some(W { db, s })
}

fn flow(d: &J, id: &str) -> J {
    d["flows"]
        .as_array()
        .unwrap_or_else(|| panic!("no flows: {d}"))
        .iter()
        .find(|f| f["id"] == id)
        .unwrap_or_else(|| panic!("no flow {id}: {d}"))
        .clone()
}

#[tokio::test]
async fn each_flow_says_whether_it_may_be_paused_and_whether_it_sends() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let (st, d) = w.call("GET", PATH, &t.admin, None).await;
    assert_eq!(st, 200, "{d}");
    // A reminder, a command that may be paused, and a duty that always runs and sends nothing.
    let of = |id: &str| {
        let f = flow(&d, id);
        (f["can_pause"].clone(), f["sends"].clone())
    };
    let (rel, cmd, duty) = (
        of("session_reminder"),
        of("requested_cancellation"),
        of("guest_retention"),
    );
    assert_eq!(
        (&rel.0, &cmd.0, &duty.0),
        (&json!(true), &json!(true), &json!(false)),
        "A FLOW THAT ALWAYS RUNS IS OFFERED NO PAUSE: {d}"
    );
    assert_eq!(
        (&rel.1, &cmd.1, &duty.1),
        (&json!(true), &json!(false), &json!(false)),
        "A FLOW SENDS ONLY WHEN ITS LIVE VERSION NOTIFIES: {d}"
    );
}

#[tokio::test]
async fn the_console_reads_each_flow_its_range_its_timing_and_a_drafted_burst() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let (st, d) = w.call("GET", PATH, &t.admin, None).await;
    assert_eq!(st, 200, "{d}");
    let rel = flow(&d, "session_reminder");
    assert_eq!(
        (
            &rel["version"],
            &rel["trigger"],
            &rel["label"],
            &rel["changeable"]["can_turn_off"],
            &rel["changeable"]["offset"]["days"],
            &rel["declared"]["offset"],
            &rel["effective"]["offset"],
            &rel["off"],
        ),
        (
            &json!(live("session_reminder").1),
            &json!("relative_time"),
            &json!("Session reminder the day before"),
            &json!(true),
            &json!({ "min": -3, "max": -1 }),
            &json!({ "days": -1 }),
            &json!({ "days": -1 }),
            &json!(false),
        ),
        "{rel}"
    );
    let (_, fr) = w
        .call("GET", &format!("{PATH}?locale=fr"), &t.admin, None)
        .await;
    assert_eq!(
        flow(&fr, "session_reminder")["label"],
        json!("Rappel de séance la veille")
    );

    // Off, a tenant timing and a tenant pause: the effective timing and the levels say so.
    let (st, e) = w
        .call(
            "PATCH",
            "/v1/settings",
            &t.admin,
            Some(json!({ "version": 0, "values": {
                "automations.off": ["session_reminder"],
                "automations.timing": { "evening_reminder": { "at": "19:30" } },
                "automations.paused": ["evening_reminder"],
            } })),
        )
        .await;
    assert_eq!(st, 200, "{e}");
    let (_, d) = w.call("GET", PATH, &t.admin, None).await;
    let rel = flow(&d, "session_reminder");
    let sch = flow(&d, "evening_reminder");
    assert_eq!(
        (&rel["off"], &rel["off_ignored"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(
        (
            &sch["declared"]["at"],
            &sch["effective"]["at"],
            &sch["timing_ignored"]
        ),
        (&json!("18:00"), &json!("19:30"), &json!(false)),
        "{sch}"
    );
    assert_eq!(
        sch["paused"],
        json!({ "version": false, "platform": false, "tenant": true })
    );
    assert!(rel.get("burst").is_none(), "a burst without a draft: {rel}");

    // A reminder 30 hours ahead is due in 6 hours; a draft moving it two days earlier makes it due at once.
    let starts = chrono::Utc::now() + chrono::TimeDelta::hours(30);
    let fields = Record::from([
        ("site_id".to_string(), Value::Uuid(t.site)),
        ("provider_id".to_string(), Value::Uuid(Uuid::new_v4())),
        ("beneficiary_id".to_string(), Value::Uuid(Uuid::new_v4())),
        ("title".to_string(), Value::Text("Maths".into())),
        ("starts_at".to_string(), Value::Time(starts)),
        (
            "ends_at".to_string(),
            Value::Time(starts + chrono::TimeDelta::hours(1)),
        ),
    ]);
    w.s.kernel
        .create(&t.boss, "occurrences", fields)
        .await
        .unwrap();
    let (st, e) = w
        .call(
            "PUT",
            "/v1/settings/draft",
            &t.admin,
            Some(json!({ "base_version": 1, "changes": {
                "automations.timing": { "session_reminder": { "offset": { "days": -2 } } },
            } })),
        )
        .await;
    assert_eq!(st, 200, "{e}");
    let (_, d) = w.call("GET", PATH, &t.admin, None).await;
    assert_eq!(
        flow(&d, "session_reminder")["burst"],
        json!(1),
        "A DRAFTED TIMING DOES NOT SHOW ITS BURST"
    );
    assert_eq!(flow(&d, "evening_reminder")["burst"], json!(0));
    // The draft is not live: the effective timing is still the published one.
    assert_eq!(
        flow(&d, "session_reminder")["effective"]["offset"],
        json!({ "days": -1 })
    );

    // The same access as the settings document.
    for tok in [&t.tutor, &t.parent] {
        let got = w.call("GET", PATH, tok, None).await;
        let doc = w.call("GET", "/v1/settings", tok, None).await;
        assert_eq!(
            got.0, 403,
            "THE CONSOLE READ OPENED TO A ROLE THAT DOES NOT VIEW SETTINGS: {}",
            got.1
        );
        assert_eq!(got.0, doc.0, "{}", got.1);
    }
}
