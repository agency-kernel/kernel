//! Tenant config drafts and versions over HTTP (ADR 029 decision 6, `kernel::config_versions`): one draft per
//! tenant saved with the settings checks, publish with a reason as one new version (a stale draft refused, checks run
//! again at publish against today's ceilings), history newest first, restore as a new version, the settings access
//! (a tutor's and a parent's answers are the settings document's 403), and a secret key's value never answered by a
//! draft or a version. Cross-tenant and no-action probes of these routes run in `tests/settings.rs`.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, app};
use tower::ServiceExt;

/// Marked secret in this test's pack: its value must never reach a draft or a version answer.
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
    tenant: TenantId,
    boss: RequestCtx,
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
            if role == "coordinator" {
                // The admin role (`admin.roles`) is the manager: each admin holds it beside the coordinator role.
                self.db.bootstrap_admin(tenant, a, unit, &scope).await;
            } else {
                self.db
                    .bootstrap_member(tenant, a, unit, role, &scope)
                    .await;
            }
            actors.push(a);
        }
        let tok = |a: ActorId| self.s.auth.issue(tenant, a, 3600).unwrap();
        T {
            tenant,
            boss: RequestCtx::user(tenant, actors[0]),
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
async fn a_draft_publishes_as_one_version_and_a_version_restores_as_a_new_one() {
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
    let v1 = json!({ "base_version": 0, "changes": { "tenant.time_zone": "Europe/Paris", "series.max_occurrences": 50 } });
    let (st, d) = w.call("PUT", DRAFT, &t.admin, Some(v1)).await;
    assert_eq!(st, 200, "{d}");
    // Nothing applies before publish.
    let (_, doc) = w.call("GET", "/v1/settings", &t.admin, None).await;
    assert_eq!(doc["version"], json!(0));
    // A reason is required.
    let (st, d) = w
        .call(
            "POST",
            "/v1/settings/draft/publish",
            &t.admin,
            Some(json!({ "reason": "  " })),
        )
        .await;
    assert_eq!(
        (st, code(&d)),
        (422, Some("config.reason_required")),
        "PUBLISH WITHOUT A REASON: {d}"
    );
    let (st, d) = w
        .call(
            "POST",
            "/v1/settings/draft/publish",
            &t.admin,
            Some(json!({ "reason": "new term" })),
        )
        .await;
    assert_eq!((st, &d), (200, &json!({ "version": 1 })), "{d}");
    let (_, d) = w.call("GET", DRAFT, &t.admin, None).await;
    assert_eq!(
        d,
        json!({ "draft": null, "version": 1 }),
        "the draft is gone"
    );
    // Version 2: another zone, the series limit removed.
    for (changes, reason) in [(
        json!({ "tenant.time_zone": "Europe/London", "series.max_occurrences": null }),
        "london",
    )] {
        let (st, d) = w
            .call(
                "PUT",
                DRAFT,
                &t.admin,
                Some(json!({ "base_version": 1, "changes": changes })),
            )
            .await;
        assert_eq!(st, 200, "{d}");
        let (st, d) = w
            .call(
                "POST",
                "/v1/settings/draft/publish",
                &t.admin,
                Some(json!({ "reason": reason })),
            )
            .await;
        assert_eq!((st, &d), (200, &json!({ "version": 2 })), "{d}");
    }
    // Restore 1: a new version 3 whose overlay is version 1's.
    let (st, d) = w
        .call(
            "POST",
            "/v1/settings/restore",
            &t.admin,
            Some(json!({ "version": 1, "reason": "back" })),
        )
        .await;
    assert_eq!((st, &d), (200, &json!({ "version": 3 })), "{d}");
    let (st, h) = w.call("GET", "/v1/settings/versions", &t.admin, None).await;
    assert_eq!(st, 200, "{h}");
    let items = h["items"].as_array().unwrap();
    let got: Vec<(J, J, J)> = items
        .iter()
        .map(|i| {
            (
                i["version"].clone(),
                i["reason"].clone(),
                i["restored_from"].clone(),
            )
        })
        .collect();
    assert_eq!(
        got,
        vec![
            (json!(3), json!("back"), json!(1)),
            (json!(2), json!("london"), J::Null),
            (json!(1), json!("new term"), J::Null),
        ]
    );
    assert_eq!(
        items[0]["overlay"], items[2]["overlay"],
        "restore brings version 1 back"
    );
    assert_eq!(
        items[2]["overlay"],
        json!({ "tenant.time_zone": "Europe/Paris", "series.max_occurrences": 50 })
    );
    let (_, doc) = w.call("GET", "/v1/settings", &t.admin, None).await;
    assert_eq!(doc["version"], json!(3));
    // An unknown version, a discard with no draft.
    let (st, d) = w
        .call(
            "POST",
            "/v1/settings/restore",
            &t.admin,
            Some(json!({ "version": 9, "reason": "x" })),
        )
        .await;
    assert_eq!((st, code(&d)), (404, Some("config.unknown_version")), "{d}");
    let (st, d) = w.call("DELETE", DRAFT, &t.admin, None).await;
    assert_eq!((st, code(&d)), (404, Some("config.no_draft")), "{d}");
}

#[tokio::test]
async fn a_stale_draft_is_refused_at_save_and_at_publish() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let body = json!({ "base_version": 0, "changes": { "tenant.time_zone": "Europe/Paris" } });
    let (st, d) = w.call("PUT", DRAFT, &t.admin, Some(body.clone())).await;
    assert_eq!(st, 200, "{d}");
    // Someone changes a setting directly: the draft's version is no longer the current one.
    let (st, d) = w
        .call(
            "PATCH",
            "/v1/settings",
            &t.admin,
            Some(json!({ "version": 0, "values": { "series.max_occurrences": 20 } })),
        )
        .await;
    assert_eq!(st, 200, "{d}");
    let (st, d) = w
        .call(
            "POST",
            "/v1/settings/draft/publish",
            &t.admin,
            Some(json!({ "reason": "go" })),
        )
        .await;
    assert_eq!(
        (st, code(&d)),
        (409, Some("record.stale")),
        "STALE DRAFT PUBLISHED: {d}"
    );
    assert_eq!(
        d["params"],
        json!({ "entity": "settings", "expected": 0, "current": 1 })
    );
    let (st, d) = w.call("PUT", DRAFT, &t.admin, Some(body)).await;
    assert_eq!(
        (st, code(&d)),
        (409, Some("record.stale")),
        "STALE DRAFT SAVED: {d}"
    );
    let (_, doc) = w.call("GET", "/v1/settings", &t.admin, None).await;
    assert_eq!(doc["version"], json!(1), "nothing published");
}

/// A value saved under one platform ceiling is checked again at publish and at restore, under today's.
#[tokio::test]
async fn publish_and_restore_check_todays_ceiling() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let k = &w.s.kernel;
    let draft = |v: i64, base| kernel::config_versions::ConfigDraft {
        base_version: base,
        changes: [("bulk.max_items".to_string(), Some(json!(v)))].into(),
    };
    k.save_config_draft(&t.boss, draft(100, 0)).await.unwrap();
    assert_eq!(k.publish_config_draft(&t.boss, "a").await.unwrap(), 1);
    k.save_config_draft(&t.boss, draft(200, 1)).await.unwrap();
    // The platform lowers the ceiling to 50 (another kernel on the same database, as after a redeploy).
    let lowered =
        w.db.kernel(w.s.clock.clone())
            .with_manifest(w.s.manifest)
            .with_platform_setting("bulk.max_items", json!(50))
            .unwrap();
    let r = lowered.publish_config_draft(&t.boss, "b").await;
    assert!(
        r.as_ref()
            .is_err_and(|e| format!("{e:?}").contains("config.out_of_range")),
        "DRAFT PUBLISHED ABOVE TODAY'S CEILING: {r:?}"
    );
    let r = lowered.restore_config_version(&t.boss, 1, "c").await;
    assert!(
        r.as_ref()
            .is_err_and(|e| format!("{e:?}").contains("config.out_of_range")),
        "VERSION RESTORED ABOVE TODAY'S CEILING: {r:?}"
    );
}

#[tokio::test]
async fn drafts_and_versions_have_the_settings_access() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let denied = w.call("GET", "/v1/settings", &t.tutor, None).await;
    assert_eq!(denied.0, 403);
    for tok in [&t.tutor, &t.parent] {
        for (m, p, b) in [
            ("GET", DRAFT, None),
            ("GET", "/v1/settings/versions", None),
            (
                "PUT",
                DRAFT,
                Some(
                    json!({ "base_version": 0, "changes": { "tenant.time_zone": "Europe/Paris" } }),
                ),
            ),
            ("DELETE", DRAFT, None),
            (
                "POST",
                "/v1/settings/draft/publish",
                Some(json!({ "reason": "x" })),
            ),
            (
                "POST",
                "/v1/settings/restore",
                Some(json!({ "version": 1, "reason": "x" })),
            ),
        ] {
            assert_eq!(
                w.call(m, p, tok, b).await,
                denied,
                "{m} {p}: not the settings document's 403"
            );
        }
    }
}

/// The tenant's draft holds for every org unit: a site's coordinator (Cedar `edit`, one site) neither saves over,
/// discards nor publishes the draft the network coordinator is preparing, nor restores a version.
#[tokio::test]
async fn only_a_tenant_wide_admin_writes_the_draft() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let mine = json!({ "base_version": 0, "changes": { "tenant.time_zone": "Europe/Paris" } });
    let (st, d) = w.call("PUT", DRAFT, &t.admin, Some(mine)).await;
    assert_eq!(st, 200, "{d}");
    let (_, before) = w.call("GET", DRAFT, &t.admin, None).await;
    let theirs = json!({ "base_version": 0, "changes": { "tenant.time_zone": "Europe/London" } });
    for (m, p, b) in [
        ("PUT", DRAFT, Some(theirs)),
        ("DELETE", DRAFT, None),
        (
            "POST",
            "/v1/settings/draft/publish",
            Some(json!({ "reason": "x" })),
        ),
        (
            "POST",
            "/v1/settings/restore",
            Some(json!({ "version": 1, "reason": "x" })),
        ),
    ] {
        let (st, d) = w.call(m, p, &t.site_admin, b).await;
        assert_eq!(
            (st, code(&d)),
            (403, Some("access.not_admin")),
            "A SITE COORDINATOR WROTE THE TENANT DRAFT: {m} {p} {d}"
        );
    }
    let (_, after) = w.call("GET", DRAFT, &t.admin, None).await;
    assert_eq!(after, before, "A SITE COORDINATOR WROTE THE TENANT DRAFT");
    let (_, doc) = w.call("GET", "/v1/settings", &t.admin, None).await;
    assert_eq!(
        doc["version"],
        json!(0),
        "A SITE COORDINATOR WROTE THE TENANT DRAFT: published"
    );
    let (_, h) = w.call("GET", "/v1/settings/versions", &t.admin, None).await;
    assert_eq!(
        h,
        json!({ "items": [], "version": 0 }),
        "A SITE COORDINATOR WROTE THE TENANT DRAFT: a snapshot"
    );
}

#[tokio::test]
async fn a_secret_value_never_reaches_a_draft_or_a_version() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    // A secret key's value is set only in the secret store (ADR 034): a draft never takes one.
    let (st, d) = w
        .call(
            "PUT",
            DRAFT,
            &t.admin,
            Some(json!({ "base_version": 0, "changes": { SECRET_KEY: SECRET_VALUE } })),
        )
        .await;
    assert_eq!(
        (st, d["code"].as_str()),
        (422, Some("settings.secret_key")),
        "A DRAFT TOOK A SECRET KEY: {d}"
    );
    // A draft written before that (or by hand) still never shows its value: it is put there directly.
    w.db.exec(&format!(
        "INSERT INTO config_drafts (tenant_id, id, base_version, changes) VALUES ('{}', '{}', 0, '{{\"{SECRET_KEY}\": \"{SECRET_VALUE}\"}}')",
        t.tenant.0,
        Uuid::new_v4()
    ))
    .await;
    let (st, d) = w.call("GET", DRAFT, &t.admin, None).await;
    assert_eq!(st, 200, "{d}");
    assert_eq!(
        d["draft"]["changes"][SECRET_KEY],
        json!({ "secret": true }),
        "SECRET VALUE IN THE SAVED DRAFT: {d}"
    );
    let (_, d) = w.call("GET", DRAFT, &t.admin, None).await;
    assert!(
        !d.to_string().contains(SECRET_VALUE),
        "SECRET VALUE IN THE DRAFT: {d}"
    );
    // Publish checks the changes again: a secret key in a draft is refused there too, and nothing is written.
    let (st, d) = w
        .call(
            "POST",
            "/v1/settings/draft/publish",
            &t.admin,
            Some(json!({ "reason": "r" })),
        )
        .await;
    assert_eq!(
        (st, d["code"].as_str()),
        (422, Some("settings.secret_key")),
        "A DRAFT WITH A SECRET KEY PUBLISHED: {d}"
    );
    // A version written before that rule still never shows the value: it is put there directly.
    w.db.exec(&format!(
        "INSERT INTO config_snapshots (tenant_id, id, version, overlay, reason, published_by, published_at) VALUES ('{}', '{}', 1, '{{\"{SECRET_KEY}\": \"{SECRET_VALUE}\"}}', 'r', '{}', now())",
        t.tenant.0,
        Uuid::new_v4(),
        Uuid::new_v4()
    ))
    .await;
    let (_, h) = w.call("GET", "/v1/settings/versions", &t.admin, None).await;
    assert_eq!(
        h["items"][0]["overlay"][SECRET_KEY],
        json!({ "secret": true }),
        "SECRET VALUE IN THE HISTORY overlay: {h}"
    );
    assert!(
        !h.to_string().contains(SECRET_VALUE),
        "SECRET VALUE IN THE HISTORY: {h}"
    );
}

/// ADR 029 amendment of 23 Dec: a publish of only low- and medium-risk changes needs no typed reason (the kernel
/// writes `changed: <keys>` and marks it generated, in the version and the trail); a high-risk change and every
/// restore still need one. The risk is the loaded registry's: no request field changes it.
#[tokio::test]
async fn a_low_risk_publish_gets_a_generated_reason_and_a_high_risk_one_needs_a_typed_one() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let publish = |body: J| w.call("POST", "/v1/settings/draft/publish", &t.admin, Some(body));
    let save = |base: i64, changes: J| {
        w.call(
            "PUT",
            DRAFT,
            &t.admin,
            Some(json!({ "base_version": base, "changes": changes })),
        )
    };
    // `series.max_occurrences` is medium: no reason needed.
    let (st, d) = save(0, json!({ "series.max_occurrences": 50 })).await;
    assert_eq!(st, 200, "{d}");
    let (st, d) = publish(json!({})).await;
    assert_eq!((st, &d), (200, &json!({ "version": 1 })), "{d}");
    // `tenant.time_zone` is high: refused without a typed reason, even beside a medium change.
    let (st, d) = save(
        1,
        json!({ "tenant.time_zone": "Europe/Paris", "series.max_occurrences": 40 }),
    )
    .await;
    assert_eq!(st, 200, "{d}");
    let (st, d) = publish(json!({ "reason": " " })).await;
    assert_eq!(
        (st, code(&d)),
        (422, Some("config.reason_required")),
        "A HIGH-RISK CHANGE PUBLISHED WITHOUT A TYPED REASON: {d}"
    );
    // A request cannot claim the risk or the marker.
    let (st, d) = publish(json!({ "reason": "", "risk": "low", "reason_generated": true })).await;
    assert_eq!(st, 422, "{d}");
    let (st, d) = publish(json!({ "reason": "moved office" })).await;
    assert_eq!((st, &d), (200, &json!({ "version": 2 })), "{d}");
    // A restore needs a typed reason, whatever it brings back (version 1 changed a medium key only).
    let (st, d) = w
        .call(
            "POST",
            "/v1/settings/restore",
            &t.admin,
            Some(json!({ "version": 1 })),
        )
        .await;
    assert_eq!(
        (st, code(&d)),
        (422, Some("config.reason_required")),
        "A RESTORE WITHOUT A TYPED REASON: {d}"
    );
    let (_, h) = w.call("GET", "/v1/settings/versions", &t.admin, None).await;
    let got: Vec<(J, J, J)> = h["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            (
                i["version"].clone(),
                i["reason"].clone(),
                i["reason_generated"].clone(),
            )
        })
        .collect();
    assert_eq!(
        got,
        vec![
            (json!(2), json!("moved office"), json!(false)),
            (
                json!(1),
                json!("changed: series.max_occurrences"),
                json!(true)
            ),
        ],
        "THE GENERATED REASON IS NOT MARKED"
    );
    // A restore is typed, so not marked (rev6 #96), even of a version whose reason was generated.
    let (st, d) = w
        .call(
            "POST",
            "/v1/settings/restore",
            &t.admin,
            Some(json!({ "version": 1, "reason": "back to fifty" })),
        )
        .await;
    assert_eq!((st, &d), (200, &json!({ "version": 3 })), "{d}");
    let (_, h) = w.call("GET", "/v1/settings/versions", &t.admin, None).await;
    let top = &h["items"][0];
    assert_eq!(
        (&top["version"], &top["reason"], &top["reason_generated"]),
        (&json!(3), &json!("back to fifty"), &json!(false)),
        "A RESTORE IS MARKED GENERATED: {h}"
    );
    assert_eq!(
        w.db.scalar(&format!(
            "SELECT count(*) FROM trail WHERE tenant_id = '{}' AND action = 'settings.publish' \
             AND inputs->>'reason_generated' = 'true'",
            t.boss.tenant.0
        ))
        .await,
        1,
        "the trail does not tell a generated reason from a typed one"
    );
}

/// The column keeps its default (rev6 #96): during a rolling deploy the previous image writes versions without naming
/// `reason_generated`, and every version published before the migration has none. Both read as typed.
#[tokio::test]
async fn a_version_written_without_the_marker_reads_as_typed() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    // What the previous image's publish inserts: every column but the new one.
    w.db.exec(&format!(
        "INSERT INTO config_snapshots (tenant_id, id, version, overlay, reason, published_by, published_at) \
         VALUES ('{}', gen_random_uuid(), 1, '{{}}', 'typed before', gen_random_uuid(), now())",
        t.tenant.0
    ))
    .await;
    let (st, h) = w.call("GET", "/v1/settings/versions", &t.admin, None).await;
    assert_eq!(st, 200, "{h}");
    let top = &h["items"][0];
    assert_eq!(
        (&top["version"], &top["reason"], &top["reason_generated"]),
        (&json!(1), &json!("typed before"), &json!(false)),
        "A VERSION WITHOUT THE MARKER READS AS GENERATED: {h}"
    );
}
