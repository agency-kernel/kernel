//! `GET /v1/languages` (f-app-language): the languages the caller's agency offers in its apps and the one they open
//! in, read by every member of the agency (Cedar `view` on `Languages`), set by its admin in the settings
//! (`tenant.languages`, `tenant.default_language`). Another agency's values never reach it.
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

struct W {
    db: TestDb,
    s: Arc<AppState>,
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

    /// A tenant with a coordinator (the pack's admin role), a tutor and a parent: their tokens, and the admin's ctx.
    async fn tenant(&self) -> ([String; 3], RequestCtx) {
        let tenant = TenantId(Uuid::new_v4());
        self.db.add_tenant(tenant, true).await;
        let net = Uuid::new_v4();
        self.db
            .add_org_named(tenant, &[(net, None, "Network")])
            .await;
        let (mut toks, mut ids) = (vec![], vec![]);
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
            toks.push(self.s.auth.issue(tenant, a, 3600).unwrap());
            ids.push(a);
        }
        (toks.try_into().unwrap(), RequestCtx::user(tenant, ids[0]))
    }
}

async fn world() -> Option<W> {
    world_with(manifest::tutoring()).await
}

async fn world_with(man: &'static manifest::Manifest) -> Option<W> {
    let db = TestDb::new().await?;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let s = Arc::new(AppState {
        kernel: Arc::new(db.kernel_on(clock.clone(), man)),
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

const PATH: &str = "/v1/languages";

/// A stored default outside the list, as a value written before `member_of` was checked leaves it.
async fn drift(w: &W, ctx: &RequestCtx, default: &str) {
    let sql = format!(
        "UPDATE config_values SET value = '\"{default}\"' WHERE tenant_id = '{}' AND key = 'tenant.default_language'",
        ctx.tenant.0
    );
    w.db.exec(&sql).await;
}

async fn set(w: &W, admin: &str, values: J) -> (u16, J) {
    let (_, d) = w.call("GET", "/v1/settings", admin, None).await;
    w.call(
        "PATCH",
        "/v1/settings",
        admin,
        Some(json!({ "version": d["version"], "values": values })),
    )
    .await
}

#[tokio::test]
async fn every_member_reads_the_languages_their_agency_offers() {
    let Some(w) = world().await else { return };
    let ([admin, tutor, parent], _) = w.tenant().await;
    let ([b_admin, b_tutor, _], _) = w.tenant().await;
    // Nothing set: no choice, the default as declared (as before).
    for tok in [&admin, &tutor, &parent] {
        let (st, d) = w.call("GET", PATH, tok, None).await;
        assert_eq!(
            (st, &d),
            (200, &json!({ "offered": [], "default": "en" })),
            "LANGUAGES: EVERY MEMBER READS THEM (none set): {d}"
        );
    }
    let (st, d) = set(
        &w,
        &admin,
        json!({ "tenant.languages": ["fr", "en"], "tenant.default_language": "fr" }),
    )
    .await;
    assert_eq!(st, 200, "{d}");
    for tok in [&admin, &tutor, &parent] {
        let (st, d) = w.call("GET", PATH, tok, None).await;
        assert_eq!(
            (st, &d),
            (200, &json!({ "offered": ["fr", "en"], "default": "fr" })),
            "LANGUAGES: EVERY MEMBER READS THEM: {d}"
        );
    }
    // Another agency keeps its own (none), and its admin's change does not reach this one.
    let (st, d) = w.call("GET", PATH, &b_tutor, None).await;
    assert_eq!(
        (st, &d),
        (200, &json!({ "offered": [], "default": "en" })),
        "LANGUAGES: ANOTHER AGENCY'S OWN: {d}"
    );
    let (st, d) = set(&w, &b_admin, json!({ "tenant.languages": ["en"] })).await;
    assert_eq!(st, 200, "{d}");
    let (_, d) = w.call("GET", PATH, &tutor, None).await;
    assert_eq!(d["offered"], json!(["fr", "en"]));
}

#[tokio::test]
async fn the_apps_never_open_in_a_language_the_agency_does_not_offer() {
    let Some(w) = world().await else { return };
    let ([admin, tutor, _], ctx) = w.tenant().await;
    let both = json!({ "tenant.languages": ["fr"], "tenant.default_language": "fr" });
    let (st, d) = set(&w, &admin, both).await;
    assert_eq!(st, 200, "{d}");
    drift(&w, &ctx, "en").await;
    let (_, d) = w.call("GET", PATH, &tutor, None).await;
    assert_eq!(
        d,
        json!({ "offered": ["fr"], "default": "fr" }),
        "LANGUAGES: THE DEFAULT IS AN OFFERED ONE: {d}"
    );
    // Only languages the core pack has text for.
    let (st, d) = set(&w, &admin, json!({ "tenant.languages": ["fr", "de"] })).await;
    assert_eq!((st, &d["code"]), (422, &json!("config.bad_value")), "{d}");
    let (st, d) = set(&w, &admin, json!({ "tenant.default_language": "de" })).await;
    assert_eq!((st, &d["code"]), (422, &json!("config.bad_value")), "{d}");
}

#[test]
fn the_offered_languages_are_those_the_core_pack_has_text_for() {
    let reg: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(include_str!("../../../packs/core/config-registry.yaml")).unwrap();
    let allowed = |key: &str| -> Vec<String> {
        let k = reg["keys"]
            .as_sequence()
            .unwrap()
            .iter()
            .find(|k| k["key"] == key)
            .unwrap();
        serde_yaml_ng::from_value::<Vec<String>>(k["allowed"].clone()).unwrap()
    };
    let mut texts: Vec<String> = std::fs::read_dir(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../packs/core/i18n"
    ))
    .unwrap()
    .filter_map(|e| e.unwrap().file_name().into_string().ok())
    .filter_map(|n| {
        n.strip_suffix(".yaml")
            .filter(|l| l.len() == 2)
            .map(String::from)
    })
    .collect();
    texts.sort();
    let mut offered = allowed("tenant.languages");
    offered.sort();
    assert_eq!(offered, texts);
    assert_eq!(
        allowed("tenant.default_language"),
        allowed("tenant.languages")
    );
}

/// rev1 #260: the read fails closed. A pack whose permit leaves parents out answers them 403, and the others still read.
#[tokio::test]
async fn a_member_the_pack_does_not_permit_is_refused() {
    let permit = "when { resource.tenant == principal.tenant };\n// ---- end: app languages";
    let src = manifest::tutoring_sources();
    let owned: Vec<(&str, String)> = src
        .files
        .iter()
        .map(
            |(p, t)| match *p == "packs/tutoring/access/policies.cedar" {
                true => (
                    *p,
                    t.replacen(
                        permit,
                        &permit.replace("};", "&& !(principal in Role::\"parent\") };"),
                        1,
                    ),
                ),
                false => (*p, t.to_string()),
            },
        )
        .collect();
    let files = owned.iter().map(|(p, t)| (*p, t.as_str())).collect();
    let man = manifest::Manifest::from_sources(&manifest::Sources { files }).unwrap();
    let Some(w) = world_with(Box::leak(Box::new(man))).await else {
        return;
    };
    let ([admin, tutor, parent], _) = w.tenant().await;
    let (st, d) = w.call("GET", PATH, &parent, None).await;
    assert_eq!(st, 403, "LANGUAGES: NOT PERMITTED, REFUSED: {d}");
    for tok in [&admin, &tutor] {
        assert_eq!(w.call("GET", PATH, tok, None).await.0, 200);
    }
}

/// Part 2: a tenant's default language stays one of the languages it offers, on every write: the settings, a
/// draft's save and its publish (checked again: the values may have moved since), and the kernel's own setter.
#[tokio::test]
async fn the_default_stays_one_of_the_offered_languages_on_every_write() {
    let Some(w) = world().await else { return };
    let ([admin, ..], ctx) = w.tenant().await;
    let not_member = |(st, d): (u16, J), what: &str| {
        assert_eq!(
            (st, &d["code"]),
            (422, &json!("config.not_member")),
            "MEMBER_OF: {what}: {d}"
        );
        assert_eq!(d["params"]["key"], json!("tenant.default_language"), "{d}");
    };
    not_member(
        set(&w, &admin, json!({ "tenant.languages": ["fr"] })).await,
        "list without the default",
    );
    let both = json!({ "tenant.languages": ["fr"], "tenant.default_language": "fr" });
    assert_eq!(set(&w, &admin, both).await.0, 200);
    not_member(
        set(&w, &admin, json!({ "tenant.default_language": "en" })).await,
        "default outside the list",
    );
    not_member(
        set(&w, &admin, json!({ "tenant.default_language": null })).await,
        "default back to en",
    );
    let r =
        w.s.kernel
            .set_tenant_setting(&ctx, "tenant.languages", json!(["en"]))
            .await;
    assert!(
        format!("{r:?}").contains("config.not_member"),
        "MEMBER_OF: KERNEL SETTER: {r:?}"
    );
    // No list: any default, kept by the draft below.
    let none = json!({ "tenant.languages": null, "tenant.default_language": "fr" });
    assert_eq!(set(&w, &admin, none).await.0, 200);
    let draft = |changes: J, v: J| json!({ "base_version": v, "changes": changes });
    let (_, d) = w.call("GET", "/v1/settings", &admin, None).await;
    let v = d["version"].clone();
    let saved = w.call(
        "PUT",
        "/v1/settings/draft",
        &admin,
        Some(draft(json!({ "tenant.languages": ["en"] }), v.clone())),
    );
    not_member(saved.await, "DRAFT SAVE");
    let ok = w.call(
        "PUT",
        "/v1/settings/draft",
        &admin,
        Some(draft(json!({ "tenant.languages": ["fr"] }), v)),
    );
    assert_eq!(ok.await.0, 200);
    // The stored default moves after the save, and no version with it: the publish checks again.
    drift(&w, &ctx, "en").await;
    let published = w.call(
        "POST",
        "/v1/settings/draft/publish",
        &admin,
        Some(json!({ "reason": "term" })),
    );
    not_member(published.await, "DRAFT PUBLISH");
}

/// rev8 #291: a restore is a tenant write too, so a version holding a default outside its list does not come back;
/// and a form opened before a colleague's change is told it is stale before its values are judged.
#[tokio::test]
async fn a_restore_keeps_the_default_offered_and_a_stale_form_is_stale() {
    let Some(w) = world().await else { return };
    let ([admin, ..], ctx) = w.tenant().await;
    let both = json!({ "tenant.languages": ["fr"], "tenant.default_language": "fr" });
    assert_eq!(set(&w, &admin, both).await.0, 200);
    let (_, d) = w.call("GET", "/v1/settings", &admin, None).await;
    let opened = d["version"].clone();
    let sunday = json!({ "tenant.week_starts_on": "sunday" });
    assert_eq!(set(&w, &admin, sunday).await.0, 200);
    let stale = json!({ "version": opened, "values": { "tenant.default_language": "en" } });
    let (st, d) = w.call("PATCH", "/v1/settings", &admin, Some(stale)).await;
    assert_eq!(
        (st, &d["code"]),
        (409, &json!("record.stale")),
        "MEMBER_OF: STALE FORM: {d}"
    );
    // A version published over a default stored before the check: it holds the pair the list does not offer.
    drift(&w, &ctx, "en").await;
    let (_, d) = w.call("GET", "/v1/settings", &admin, None).await;
    let changes = json!({ "tenant.week_starts_on": "monday" });
    let draft = json!({ "base_version": d["version"], "changes": changes });
    let saved = w.call("PUT", "/v1/settings/draft", &admin, Some(draft));
    assert_eq!(saved.await.0, 200);
    // Intended: a publish checks only the keys in its change, or their list; the drifted default is not one, so 200.
    let week = Some(json!({ "reason": "week" }));
    let (st, d) = w
        .call("POST", "/v1/settings/draft/publish", &admin, week)
        .await;
    assert_eq!(st, 200, "{d}");
    let held = d["version"].clone();
    let back = json!({ "tenant.default_language": "fr" });
    assert_eq!(set(&w, &admin, back).await.0, 200);
    let restore = json!({ "version": held, "reason": "back" });
    let (st, d) = w
        .call("POST", "/v1/settings/restore", &admin, Some(restore))
        .await;
    assert_eq!(
        (st, &d["code"]),
        (422, &json!("config.not_member")),
        "MEMBER_OF: RESTORE: {d}"
    );
}
