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
use kernel_api::{ActorId, Clock, TenantId, Uuid};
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

    /// A tenant with a coordinator (the pack's admin role), a tutor and a parent: their tokens.
    async fn tenant(&self) -> [String; 3] {
        let tenant = TenantId(Uuid::new_v4());
        self.db.add_tenant(tenant, true).await;
        let net = Uuid::new_v4();
        self.db
            .add_org_named(tenant, &[(net, None, "Network")])
            .await;
        let mut toks = vec![];
        for (role, scope) in [
            ("coordinator", vec![net]),
            ("tutor", vec![]),
            ("parent", vec![]),
        ] {
            let a = ActorId(Uuid::new_v4());
            self.db.bootstrap_member(tenant, a, net, role, &scope).await;
            toks.push(self.s.auth.issue(tenant, a, 3600).unwrap());
        }
        toks.try_into().unwrap()
    }
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let man = manifest::tutoring();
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

const PATH: &str = "/v1/languages";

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
    let [admin, tutor, parent] = w.tenant().await;
    let [b_admin, b_tutor, _] = w.tenant().await;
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
    let [admin, tutor, _] = w.tenant().await;
    let (st, d) = set(&w, &admin, json!({ "tenant.languages": ["fr"] })).await;
    assert_eq!(st, 200, "{d}");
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
