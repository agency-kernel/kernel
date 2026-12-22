//! Tenant config drafts over HTTP (ADR 029 decision 6, `kernel::config_versions`): one draft per tenant saved with
//! the settings checks and nothing applied, a stale draft refused, discard, the settings access (a tutor's and a
//! parent's answers are the settings document's 403), and a secret key's value never answered by a draft.
//! Cross-tenant and no-action probes of these routes run in `tests/settings.rs`.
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

/// Marked secret in this test's pack: its value must never reach a draft answer.
const SECRET_KEY: &str = "tenant.week_starts_on";
const SECRET_VALUE: &str = "saturday";

/// The tutoring pack with `tenant.week_starts_on` declared secret.
fn pack() -> &'static manifest::Manifest {
    let edits = [(
        "packs/core/config-registry.yaml",
        "    label: config.tenant.week_starts_on",
        "    label: config.tenant.week_starts_on\n    secret: true",
    )];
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

/// A tenant with a network and one site under it, a coordinator (the pack's admin role) over the network, one
/// over the site only (Cedar `edit`, not tenant-wide), a tutor and a parent.
struct T {
    admin: String,
    site_admin: String,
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
        for (role, unit, scope) in [
            ("coordinator", net, vec![net]),
            ("coordinator", site, vec![site]),
            ("tutor", net, vec![]),
            ("parent", net, vec![]),
        ] {
            let a = ActorId(Uuid::new_v4());
            self.db
                .bootstrap_member(tenant, a, unit, role, &scope)
                .await;
            actors.push(a);
        }
        let tok = |a: ActorId| self.s.auth.issue(tenant, a, 3600).unwrap();
        T {
            admin: tok(actors[0]),
            site_admin: tok(actors[1]),
            tutor: tok(actors[2]),
            parent: tok(actors[3]),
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

const DRAFT: &str = "/v1/settings/draft";

fn code(d: &J) -> Option<&str> {
    d["code"].as_str()
}

#[tokio::test]
async fn a_draft_is_saved_with_the_settings_checks_and_applies_nothing() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let (st, d) = w.call("GET", DRAFT, &t.admin, None).await;
    assert_eq!((st, &d), (200, &json!({ "draft": null, "version": 0 })));
    // Saved with the settings checks: every refusal at once.
    let (st, d) = w
        .call(
            "PUT",
            DRAFT,
            &t.admin,
            Some(json!({ "base_version": 0,
            "changes": { "series.max_occurrences": 0, "admin.roles": ["tutor"] } })),
        )
        .await;
    assert_eq!(
        (st, code(&d)),
        (422, Some("config.not_tenant_scoped")),
        "{d}"
    );
    assert_eq!(d["errors"].as_array().map(Vec::len), Some(2), "{d}");
    let (st, d) = w
        .call(
            "PUT",
            DRAFT,
            &t.admin,
            Some(json!({ "base_version": 0, "changes": {} })),
        )
        .await;
    assert_eq!(
        (st, code(&d)),
        (422, Some("record.nothing_to_change")),
        "{d}"
    );
    let changes = json!({ "tenant.time_zone": "Europe/Paris", "series.max_occurrences": null });
    let (st, d) = w
        .call(
            "PUT",
            DRAFT,
            &t.admin,
            Some(json!({ "base_version": 0, "changes": changes })),
        )
        .await;
    assert_eq!(st, 200, "{d}");
    let saved = json!({ "draft": { "base_version": 0, "changes": changes }, "version": 0 });
    assert_eq!(d, saved);
    let (_, d) = w.call("GET", DRAFT, &t.admin, None).await;
    assert_eq!(d, saved);
    // Nothing applies: the settings document is unchanged.
    let (_, doc) = w.call("GET", "/v1/settings", &t.admin, None).await;
    assert_eq!(doc["version"], json!(0));
    // Saving again replaces the draft (one per tenant).
    let (st, d) = w
        .call(
            "PUT",
            DRAFT,
            &t.admin,
            Some(json!({ "base_version": 0, "changes": { "series.max_occurrences": 20 } })),
        )
        .await;
    assert_eq!(st, 200, "{d}");
    let (_, d) = w.call("GET", DRAFT, &t.admin, None).await;
    assert_eq!(
        d["draft"]["changes"],
        json!({ "series.max_occurrences": 20 })
    );
    let (st, d) = w.call("DELETE", DRAFT, &t.admin, None).await;
    assert_eq!((st, &d), (200, &json!({ "draft": null })), "{d}");
    let (st, d) = w.call("DELETE", DRAFT, &t.admin, None).await;
    assert_eq!((st, code(&d)), (404, Some("config.no_draft")), "{d}");
}

#[tokio::test]
async fn a_stale_draft_is_refused_at_save() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    // Someone changes a setting directly: version 0 is no longer the current one.
    let (st, d) = w
        .call(
            "PATCH",
            "/v1/settings",
            &t.admin,
            Some(json!({ "version": 0, "values": { "series.max_occurrences": 20 } })),
        )
        .await;
    assert_eq!(st, 200, "{d}");
    let body = json!({ "base_version": 0, "changes": { "tenant.time_zone": "Europe/Paris" } });
    let (st, d) = w.call("PUT", DRAFT, &t.admin, Some(body)).await;
    assert_eq!(
        (st, code(&d)),
        (409, Some("record.stale")),
        "STALE DRAFT SAVED: {d}"
    );
    assert_eq!(
        d["params"],
        json!({ "entity": "settings", "expected": 0, "current": 1 })
    );
    let (_, d) = w.call("GET", DRAFT, &t.admin, None).await;
    assert_eq!(d, json!({ "draft": null, "version": 1 }), "nothing saved");
}

#[tokio::test]
async fn drafts_have_the_settings_access() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let denied = w.call("GET", "/v1/settings", &t.tutor, None).await;
    assert_eq!(denied.0, 403);
    for tok in [&t.tutor, &t.parent] {
        for (m, b) in [
            ("GET", None),
            (
                "PUT",
                Some(
                    json!({ "base_version": 0, "changes": { "tenant.time_zone": "Europe/Paris" } }),
                ),
            ),
            ("DELETE", None),
        ] {
            assert_eq!(
                w.call(m, DRAFT, tok, b).await,
                denied,
                "{m} {DRAFT}: not the settings document's 403"
            );
        }
    }
}

/// The tenant's draft holds for every org unit: a site's coordinator (Cedar `edit`, one site) neither saves over
/// nor discards the draft the network coordinator is preparing.
#[tokio::test]
async fn only_a_tenant_wide_admin_writes_the_draft() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let mine = json!({ "base_version": 0, "changes": { "tenant.time_zone": "Europe/Paris" } });
    let (st, d) = w.call("PUT", DRAFT, &t.admin, Some(mine)).await;
    assert_eq!(st, 200, "{d}");
    let (_, before) = w.call("GET", DRAFT, &t.admin, None).await;
    let theirs = json!({ "base_version": 0, "changes": { "tenant.time_zone": "Europe/London" } });
    for (m, b) in [("PUT", Some(theirs)), ("DELETE", None)] {
        let (st, d) = w.call(m, DRAFT, &t.site_admin, b).await;
        assert_eq!(
            (st, code(&d)),
            (403, Some("access.not_admin")),
            "A SITE COORDINATOR WROTE THE TENANT DRAFT: {m} {d}"
        );
    }
    let (_, after) = w.call("GET", DRAFT, &t.admin, None).await;
    assert_eq!(after, before, "A SITE COORDINATOR WROTE THE TENANT DRAFT");
}

#[tokio::test]
async fn a_secret_value_never_reaches_a_draft() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let (st, d) = w
        .call(
            "PUT",
            DRAFT,
            &t.admin,
            Some(json!({ "base_version": 0, "changes": { SECRET_KEY: SECRET_VALUE } })),
        )
        .await;
    assert_eq!(st, 200, "{d}");
    assert_eq!(
        d["draft"]["changes"][SECRET_KEY],
        json!({ "secret": true }),
        "SECRET VALUE IN THE SAVED DRAFT: {d}"
    );
    let (_, d) = w.call("GET", DRAFT, &t.admin, None).await;
    assert_eq!(
        d["draft"]["changes"][SECRET_KEY],
        json!({ "secret": true }),
        "SECRET VALUE IN THE DRAFT: {d}"
    );
    assert!(
        !d.to_string().contains(SECRET_VALUE),
        "SECRET VALUE IN THE DRAFT: {d}"
    );
}
