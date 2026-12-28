//! The agency's config groups over HTTP (ADR 011, 26 Dec; row k-config-groups): groups published through the draft
//! routes, read for one record with `GET /v1/settings/explain?entity=&id=`. The record's own mode and site decide
//! which group holds (`level: group, group: <id>`); a safety key reads the strictest value whatever the order, with
//! every value that applied listed; two groups that overlap are refused at publish, and flagged and refused at read
//! after a unit move; another tenant's record is not found and its groups never show.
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
use server::{AppState, DevAuth, app};
use tower::ServiceExt;

const KEY: &str = "booking.default_places";
/// `safety: lower`: fewer late minutes is stricter.
const LATE: &str = "occurrence.late_alert_minutes";
const DRAFT: &str = "/v1/settings/draft";

fn pack() -> &'static manifest::Manifest {
    let reg = "packs/core/config-registry.yaml";
    let targets = "    targets: [mode, org_unit]\n";
    let edits = [
        (
            reg,
            "    label: config.booking.default_places\n".to_string(),
            format!("    label: config.booking.default_places\n{targets}"),
        ),
        (
            reg,
            "    label: config.occurrence.late_alert_minutes\n".to_string(),
            format!(
                "    label: config.occurrence.late_alert_minutes\n{targets}    safety: lower\n"
            ),
        ),
    ];
    let owned: Vec<(String, String)> = manifest::tutoring_sources()
        .files
        .iter()
        .map(|(p, t)| {
            let mut t = t.to_string();
            for (path, from, to) in &edits {
                if p == path {
                    assert!(t.contains(from.as_str()), "{path} lost {from:?}");
                    t = t.replacen(from.as_str(), to, 1);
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

/// A tenant: a network over sites A and B, school C under A, and its coordinator over the network.
struct T {
    id: TenantId,
    a: Uuid,
    b: Uuid,
    c: Uuid,
    admin: String,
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
        let id = TenantId(Uuid::new_v4());
        self.db.add_tenant(id, true).await;
        let (net, a, b, c) = (
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4(),
        );
        self.db
            .add_org_named(
                id,
                &[
                    (net, None, "Network"),
                    (a, Some(net), "A"),
                    (b, Some(net), "B"),
                    (c, Some(a), "C"),
                ],
            )
            .await;
        let boss = ActorId(Uuid::new_v4());
        self.db
            .bootstrap_member(id, boss, net, "coordinator", &[net])
            .await;
        let admin = self.s.auth.issue(id, boss, 3600).unwrap();
        T { id, a, b, c, admin }
    }

    /// Saves `changes` as the draft over the current version and publishes it: the publish's answer.
    async fn publish(&self, t: &T, changes: J) -> (u16, J) {
        let (_, d) = self.call("GET", DRAFT, &t.admin, None).await;
        let draft = json!({ "base_version": d["version"], "changes": changes });
        let (st, d) = self.call("PUT", DRAFT, &t.admin, Some(draft)).await;
        if st != 200 {
            return (st, d);
        }
        let reason = json!({ "reason": "term" });
        self.call("POST", "/v1/settings/draft/publish", &t.admin, Some(reason))
            .await
    }

    async fn learner(&self, t: &T, site: Uuid, mode: &str) -> Uuid {
        let id = Uuid::new_v4();
        self.db
            .exec(&format!(
                "INSERT INTO learners (tenant_id, id, site_id, first_name, last_name, level, status, mode) \
                 VALUES ('{}', '{id}', '{site}', 'Ada', 'Brook', 'high', 'active', '{mode}')",
                t.id.0
            ))
            .await;
        id
    }

    /// The read of `key` for one learner, as the explain answer gives it.
    async fn for_learner(&self, tok: &str, id: Uuid, key: &str) -> (u16, J) {
        let path = format!("/v1/settings/explain?entity=learners&id={id}");
        let (st, d) = self.call("GET", &path, tok, None).await;
        if st != 200 {
            return (st, d);
        }
        (st, item(&d, key)["in_record"].clone())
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

fn item(d: &J, key: &str) -> J {
    d["items"]
        .as_array()
        .unwrap_or_else(|| panic!("no items: {d}"))
        .iter()
        .find(|i| i["key"] == key)
        .unwrap_or_else(|| panic!("no item {key}: {d}"))
        .clone()
}

fn group(label: &str, when: J) -> J {
    json!({ "label": label, "when": when })
}

fn code(d: &J) -> Option<&str> {
    d["code"].as_str()
}

/// Modes and sites: the record's own mode and site pick the group, and the answer names it.
#[tokio::test]
async fn a_record_reads_the_group_of_its_own_mode_and_site() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    // A remote group anywhere and a group of site B overlap (remote at B) and disagree: refused at publish.
    let (st, d) = w
        .publish(
            &t,
            json!({
                KEY: 4,
                "group:distance": group("Remote", json!({ "mode": ["remote"] })),
                format!("group:distance:{KEY}"): 6,
                "group:site_b": group("B", json!({ "org_unit": [t.b.to_string()] })),
                format!("group:site_b:{KEY}"): 7,
            }),
        )
        .await;
    assert_eq!(
        (st, code(&d)),
        (422, Some("config.ambiguous_group")),
        "TWO OVERLAPPING GROUPS WERE PUBLISHED: {d}"
    );
    let (st, d) = w
        .publish(
            &t,
            json!({
                KEY: 4,
                "group:distance_a": group("Remote at A", json!({ "mode": ["remote"], "org_unit": [t.a.to_string()] })),
                format!("group:distance_a:{KEY}"): 6,
                "group:site_b": group("B", json!({ "org_unit": [t.b.to_string()] })),
                format!("group:site_b:{KEY}"): 7,
            }),
        )
        .await;
    assert_eq!(st, 200, "{d}");
    let remote_c = w.learner(&t, t.c, "remote").await;
    let present_c = w.learner(&t, t.c, "in_person").await;
    let remote_b = w.learner(&t, t.b, "remote").await;
    let (st, x) = w.for_learner(&t.admin, remote_c, KEY).await;
    assert_eq!(st, 200, "{x}");
    assert_eq!(
        (&x["value"], &x["level"], &x["group"]),
        (&json!(6), &json!("group"), &json!("distance_a")),
        "A REMOTE RECORD UNDER A DID NOT READ ITS GROUP: {x}"
    );
    let (_, x) = w.for_learner(&t.admin, present_c, KEY).await;
    assert_eq!(
        (&x["value"], &x["level"], &x["group"]),
        (&json!(4), &json!("tenant"), &J::Null),
        "AN IN-PERSON RECORD READ THE REMOTE GROUP: {x}"
    );
    let (_, x) = w.for_learner(&t.admin, remote_b, KEY).await;
    assert_eq!(
        (&x["value"], &x["group"]),
        (&json!(7), &json!("site_b")),
        "A RECORD AT B DID NOT READ B'S GROUP: {x}"
    );
    // B moves under A: both groups now hold for the remote learner at B. The read fails closed, and both settings
    // answers flag the pair.
    w.db.exec(&format!(
        "INSERT INTO org_closure (tenant_id, ancestor, descendant) VALUES ('{}', '{}', '{}')",
        t.id.0, t.a, t.b
    ))
    .await;
    let (_, x) = w.for_learner(&t.admin, remote_b, KEY).await;
    assert_eq!(
        x["refused"]["code"],
        json!("config.ambiguous_group"),
        "A READ WHERE TWO GROUPS DISAGREE WAS ANSWERED: {x}"
    );
    let (_, d) = w.call("GET", "/v1/settings", &t.admin, None).await;
    assert_eq!(
        item(&d, KEY)["ambiguous"],
        json!(["distance_a", "site_b"]),
        "THE SETTINGS READ DID NOT FLAG THE PAIR"
    );
}

/// A safety key takes the strictest value in either order, and lists every value that applied.
#[tokio::test]
async fn a_safety_key_reads_the_strictest_whichever_level_sets_it() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let remote_a = |late: i64, agency: i64| {
        json!({
            LATE: agency,
            "group:distance_a": group("Remote at A", json!({ "mode": ["remote"], "org_unit": [t.a.to_string()] })),
            format!("group:distance_a:{LATE}"): late,
        })
    };
    let (st, d) = w.publish(&t, remote_a(2, 3)).await;
    assert_eq!(st, 200, "{d}");
    let learner = w.learner(&t, t.c, "remote").await;
    let (_, x) = w.for_learner(&t.admin, learner, LATE).await;
    assert_eq!(
        (&x["value"], &x["level"], &x["group"]),
        (&json!(2), &json!("group"), &json!("distance_a")),
        "THE STRICTER GROUP WAS NOT TAKEN: {x}"
    );
    let levels: Vec<&str> = x["applied"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|a| a["level"].as_str())
        .collect();
    assert_eq!(
        levels,
        ["group", "tenant", "pack", "default"],
        "NOT EVERY VALUE THAT APPLIED WAS LISTED: {x}"
    );
    // The other order: the agency's value is now the stricter one, and precedence (the group first) does not decide.
    let (st, d) = w.publish(&t, remote_a(3, 1)).await;
    assert_eq!(st, 200, "{d}");
    let (_, x) = w.for_learner(&t.admin, learner, LATE).await;
    assert_eq!(
        (&x["value"], &x["level"]),
        (&json!(1), &json!("tenant")),
        "PRECEDENCE DECIDED A SAFETY KEY: {x}"
    );
    let (_, d) = w.call("GET", "/v1/settings", &t.admin, None).await;
    assert_eq!(
        (&item(&d, LATE)["value"], &item(&d, LATE)["source"]),
        (&json!(1), &json!("tenant")),
        "{d}"
    );
}

/// The tenant wall: another agency cannot read a record's settings, nor see the groups.
#[tokio::test]
async fn another_agency_reads_neither_the_record_nor_the_groups() {
    let Some(w) = world().await else { return };
    let (t, other) = (w.tenant().await, w.tenant().await);
    let (st, d) = w
        .publish(
            &t,
            json!({
                "group:distance_a": group("Remote at A", json!({ "mode": ["remote"], "org_unit": [t.a.to_string()] })),
                format!("group:distance_a:{KEY}"): 6,
            }),
        )
        .await;
    assert_eq!(st, 200, "{d}");
    let learner = w.learner(&t, t.c, "remote").await;
    let (st, d) = w.for_learner(&other.admin, learner, KEY).await;
    assert_eq!(st, 404, "ANOTHER AGENCY READ A RECORD'S SETTINGS: {d}");
    let (_, d) = w
        .call("GET", "/v1/settings/explain", &other.admin, None)
        .await;
    assert_eq!(
        item(&d, KEY)["levels"]["groups"],
        json!([]),
        "ANOTHER AGENCY SAW THE GROUPS"
    );
    // A target in the query is never one: only the record decides.
    let path = format!("/v1/settings/explain?entity=learners&id={learner}&mode=in_person");
    let (_, d) = w.call("GET", &path, &t.admin, None).await;
    assert_eq!(
        item(&d, KEY)["in_record"]["group"],
        json!("distance_a"),
        "{d}"
    );
    // An id without its entity, or the other way round, is refused, never read as the tenant-wide answer.
    let (st, d) = w
        .call(
            "GET",
            "/v1/settings/explain?entity=learners",
            &t.admin,
            None,
        )
        .await;
    assert_eq!(
        (st, d["params"]["field"].as_str()),
        (422, Some("id")),
        "{d}"
    );
    let path = format!("/v1/settings/explain?id={learner}");
    let (st, d) = w.call("GET", &path, &t.admin, None).await;
    assert_eq!(
        (st, d["params"]["field"].as_str()),
        (422, Some("entity")),
        "AN ID WITHOUT ITS ENTITY WAS NOT REFUSED ON ITS ENTITY: {d}"
    );
}

/// 3c pre-review: within one agency, a reader of site B alone cannot read a record at A through the explain answer
/// (not found, as the record read answers), and reads a record at B with the group that holds there.
#[tokio::test]
async fn a_reader_of_one_site_reads_only_the_records_it_can_see() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let (st, d) = w
        .publish(
            &t,
            json!({
                "group:site_b": group("B", json!({ "org_unit": [t.b.to_string()] })),
                format!("group:site_b:{KEY}"): 7,
            }),
        )
        .await;
    assert_eq!(st, 200, "{d}");
    let reader = ActorId(Uuid::new_v4());
    w.db.bootstrap_member(t.id, reader, t.b, "coordinator", &[t.b])
        .await;
    let tok = w.s.auth.issue(t.id, reader, 3600).unwrap();
    let at_a = w.learner(&t, t.a, "remote").await;
    let at_b = w.learner(&t, t.b, "remote").await;
    let (st, d) = w.for_learner(&tok, at_a, KEY).await;
    assert_eq!(st, 404, "A READER OF B READ A RECORD AT A: {d}");
    let (st, x) = w.for_learner(&tok, at_b, KEY).await;
    assert_eq!(
        (st, &x["value"], &x["group"]),
        (200, &json!(7), &json!("site_b")),
        "A READER OF B DID NOT READ ITS OWN RECORD: {x}"
    );
}

/// rev1 #262: the read for a record keeps the settings view check of the plain read. A tutor reads their own session
/// (the record route would answer) but holds no settings view: the read for that record is the same 403 as the plain
/// GET, and no value of the record's group reaches them.
#[tokio::test]
async fn a_role_without_settings_view_is_refused_on_a_record_it_reads() {
    use kernel_api::{RecordId, Records, RequestCtx};
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let tutor = ActorId(Uuid::new_v4());
    w.db.bootstrap_member(t.id, tutor, t.a, "tutor", &[t.a])
        .await;
    let rec = Uuid::new_v4();
    w.db.exec(&format!(
        "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, status, title, starts_at, \
         ends_at, delivery_mode) VALUES ('{}', '{rec}', '{}', '{}', '{}', 'planned', 'S', \
         '2026-09-01T10:00:00Z', '2026-09-01T11:00:00Z', 'remote')",
        t.id.0, t.a, tutor.0, tutor.0
    ))
    .await;
    assert!(
        w.s.kernel
            .get(&RequestCtx::user(t.id, tutor), "occurrences", RecordId(rec))
            .await
            .is_ok(),
        "the tutor does not read their own session"
    );
    let tok = w.s.auth.issue(t.id, tutor, 3600).unwrap();
    let (plain, _) = w.call("GET", "/v1/settings/explain", &tok, None).await;
    assert_eq!(plain, 403, "a tutor reads the settings");
    let path = format!("/v1/settings/explain?entity=occurrences&id={rec}");
    let (st, d) = w.call("GET", &path, &tok, None).await;
    assert_eq!(
        (st, code(&d)),
        (403, Some("access.forbidden")),
        "A ROLE WITHOUT SETTINGS VIEW READ THE SETTINGS FOR A RECORD: {d}"
    );
}
