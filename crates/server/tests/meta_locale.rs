//! `/v1/meta/{entity}?locale=`: labels, option and state labels and refusal texts in the reader's language, from the
//! pack's `i18n/<lang>.yaml`, falling back to English per key; an unknown locale reads English (manifest `i18n`).
//! The pack here is the tutoring pack plus a small French file of this test's own.
#![cfg(feature = "testkit")]
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, TenantId, Uuid};
use manifest::{Manifest, Sources, tutoring_sources};
use serde_json::Value as J;
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

const FR: &str = "\
entity.occurrence: \"Séance\"
option.occurrence.delivery_mode.remote: \"À distance\"
state.occurrence.planned: \"Prévue\"
";
/// A core refusal text in French, in the core's own French file (a pack's would define it twice).
const CORE_FR: &str = "\
reason.membership.too_many_children: \"Une adhésion liste au plus {max} enfants\"
";

/// The tutoring pack with the French files above, for the life of the test process.
fn french_pack() -> &'static Manifest {
    let mut files = tutoring_sources().files;
    // this test's French labels in place of the pack's own
    files.retain(|(p, _)| *p != "packs/tutoring/i18n/fr.yaml" && *p != "packs/core/i18n/fr.yaml");
    files.push(("packs/tutoring/i18n/fr.yaml", FR));
    files.push(("packs/core/i18n/fr.yaml", CORE_FR));
    Box::leak(Box::new(
        Manifest::from_sources(&Sources { files }).expect("tutoring pack with French labels"),
    ))
}

struct W {
    s: Shared,
    token: String,
    _db: TestDb,
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let net = Uuid::new_v4();
    db.add_org(tenant, &[(net, None)]).await;
    let manager = Uuid::new_v4();
    db.bootstrap_member(tenant, ActorId(manager), net, "manager", &[])
        .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let m = french_pack();
    let s = Arc::new(AppState {
        kernel: Arc::new(db.kernel(clock.clone()).with_manifest(m)),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: m,
        occurrence_blueprint: Arc::new(m.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    let token = s.auth.issue(tenant, ActorId(manager), 3600).unwrap();
    Some(W { s, token, _db: db })
}

impl W {
    async fn meta(&self, query: &str) -> J {
        let req = Request::builder()
            .uri(format!("/v1/meta/occurrence{query}"))
            .header("authorization", format!("Bearer {}", self.token))
            .body(Body::empty())
            .unwrap();
        let r = app(self.s.clone()).oneshot(req).await.unwrap();
        assert_eq!(r.status(), StatusCode::OK, "{query}");
        serde_json::from_slice(&r.into_body().collect().await.unwrap().to_bytes()).unwrap()
    }
}

fn option<'a>(meta: &'a J, field: &str, value: &str) -> &'a str {
    meta["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == field)
        .and_then(|f| f["options"].as_array())
        .and_then(|o| o.iter().find(|o| o["value"] == value))
        .and_then(|o| o["label"].as_str())
        .unwrap_or_else(|| panic!("no option {field}.{value}"))
}

fn state<'a>(meta: &'a J, value: &str) -> &'a str {
    meta["states"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["value"] == value)
        .and_then(|s| s["label"].as_str())
        .unwrap_or_else(|| panic!("no state {value}"))
}

#[tokio::test]
async fn meta_answers_in_the_readers_language_and_falls_back_to_english() {
    let Some(w) = world().await else { return };
    let fr = w.meta("?locale=fr").await;
    assert_eq!(fr["label"], "Séance", "the entity label in French");
    assert_eq!(option(&fr, "delivery_mode", "remote"), "À distance");
    assert_eq!(state(&fr, "planned"), "Prévue");
    assert_eq!(
        fr["messages"]["reason.membership.too_many_children"],
        "Une adhésion liste au plus {max} enfants",
        "refusal texts in French too"
    );
    // A key the French file lacks reads English, key by key.
    assert_eq!(
        option(&fr, "delivery_mode", "in_person"),
        "In person",
        "a missing French key falls back to English"
    );
    assert_eq!(fr["fields"][0]["label"], "Id");
    // A regional reader reads its language, and a tag in any case reads the same file.
    for q in ["?locale=fr-CA", "?locale=FR", "?locale=fr-ca"] {
        assert_eq!(w.meta(q).await["label"], "Séance", "{q:?}");
    }
    // Without a locale, and for a locale the pack has no file for (or no locale at all), everything is English.
    for q in [
        "",
        "?locale=en",
        "?locale=de",
        "?locale=",
        "?locale=xx_YY",
        "?locale=fr_FR",
        "?locale=..%2Ffr",
    ] {
        let en = w.meta(q).await;
        assert_eq!(en["label"], "Session", "{q:?} reads English");
        assert_eq!(option(&en, "delivery_mode", "remote"), "Remote", "{q:?}");
        assert_eq!(state(&en, "planned"), "Planned", "{q:?}");
    }
    // Only the labels change: the rest of the answer is the same in every language.
    let (mut a, mut b) = (fr.clone(), w.meta("").await);
    for m in [&mut a, &mut b] {
        strip_labels(m);
    }
    assert_eq!(a, b, "a locale changes labels and messages only");
}

/// The answer without its labels and messages (every `label` key and `messages`).
fn strip_labels(v: &mut J) {
    match v {
        J::Object(o) => {
            o.remove("label");
            o.remove("messages");
            o.values_mut().for_each(strip_labels);
        }
        J::Array(a) => a.iter_mut().for_each(strip_labels),
        _ => {}
    }
}
