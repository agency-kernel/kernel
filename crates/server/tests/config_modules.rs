//! `GET /v1/config/modules` over HTTP on a real database: the console's Modules page. Each agency reads its own values
//! beside the pack's and the platform's; who does not see the settings is refused.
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
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

const PATH: &str = "/v1/config/modules";

async fn world() -> Option<(TestDb, Shared)> {
    let db = TestDb::new().await?;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let man = manifest::tutoring();
    let s = Arc::new(AppState {
        kernel: Arc::new(
            db.kernel(clock.clone())
                .with_manifest(man)
                .with_platform_setting("automations.paused", json!(["evening_reminder"]))
                .and_then(|k| k.with_platform_setting("modules.enabled", json!(["roster"])))
                .unwrap(),
        ),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    Some((db, s))
}

/// A new agency's coordinator and tutor, as tokens.
async fn agency(db: &TestDb, s: &Shared) -> (String, String) {
    let (t, net) = (TenantId(Uuid::new_v4()), Uuid::new_v4());
    db.add_tenant(t, true).await;
    db.add_org(t, &[(net, None)]).await;
    let [admin, tutor] = [(); 2].map(|_| ActorId(Uuid::new_v4()));
    db.bootstrap_member(t, admin, net, "coordinator", &[net])
        .await;
    db.bootstrap_member(t, tutor, net, "tutor", &[]).await;
    let tok = |a| s.auth.issue(t, a, 3600).unwrap();
    (tok(admin), tok(tutor))
}

async fn call(s: &Shared, method: &str, path: &str, tok: &str, body: Option<J>) -> (u16, J) {
    let req = Request::builder()
        .method(method)
        .uri(path)
        .header("authorization", format!("Bearer {tok}"))
        .header("content-type", "application/json")
        .body(body.map_or(Body::empty(), |b| Body::from(b.to_string())))
        .unwrap();
    let resp = app(s.clone()).oneshot(req).await.unwrap();
    let st = resp.status().as_u16();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
}

fn by_id<'a>(list: &'a J, id: &str) -> &'a J {
    let all = list.as_array().expect("a list");
    all.iter().find(|x| x["id"] == id).expect("declared")
}

#[tokio::test]
async fn each_agency_reads_its_modules_and_automations() {
    let Some((db, s)) = world().await else { return };
    let ((a, tutor), (b, _)) = (agency(&db, &s).await, agency(&db, &s).await);
    let (st, page) = call(&s, "GET", PATH, &a, None).await;
    assert_eq!(st, 200, "{page}");
    let pack = page["enabled"]["pack"].clone();
    assert_eq!(
        Some(&pack),
        s.manifest.pack_config.get("modules.enabled"),
        "the pack's modules, over the platform's"
    );
    assert_eq!(
        (&page["version"], &page["enabled"]["tenant"]),
        (&json!(0), &J::Null)
    );
    assert_eq!(
        page["paused"],
        json!({ "platform": ["evening_reminder"], "tenant": [] })
    );

    let mine = json!({ "version": 0, "values": {
        "modules.enabled": ["scheduling"], "automations.paused": ["session_reminder"], "automations.shadow": ["report_nudge"],
    } });
    let (st, j) = call(&s, "PATCH", "/v1/settings", &a, Some(mine)).await;
    assert_eq!(st, 200, "{j}");
    let (_, page) = call(&s, "GET", PATH, &a, None).await;
    assert_eq!(page["version"], 1);
    assert_eq!(
        page["enabled"],
        json!({ "pack": pack, "tenant": ["scheduling"] })
    );
    assert_eq!(
        page["paused"],
        json!({ "platform": ["evening_reminder"], "tenant": ["session_reminder"] }),
        "THE PLATFORM'S OWN LIST mixes with the agency's"
    );
    assert_eq!(
        page["shadow"],
        json!({ "platform": [], "tenant": ["report_nudge"] })
    );
    let (_, other) = call(&s, "GET", PATH, &b, None).await;
    assert_eq!(
        (&other["enabled"]["tenant"], &other["paused"]["tenant"]),
        (&J::Null, &json!([])),
        "ANOTHER AGENCY'S VALUES show"
    );

    // Every module off is a choice, not the lack of one.
    let none = json!({ "version": 1, "values": { "modules.enabled": [] } });
    let (st, j) = call(&s, "PATCH", "/v1/settings", &a, Some(none)).await;
    assert_eq!(st, 200, "{j}");
    let (_, off) = call(&s, "GET", PATH, &a, None).await;
    assert_eq!(off["enabled"]["tenant"], json!([]), "{off}");

    // The pack's own part: names in the reader's language, what each needs and brings.
    let (_, fr) = call(&s, "GET", &format!("{PATH}?locale=fr"), &a, None).await;
    let (en, matching) = (
        by_id(&page["modules"], "matching"),
        by_id(&fr["modules"], "matching"),
    );
    assert_ne!(en["label"], matching["label"], "the reader's language");
    assert_eq!(matching["needs"], json!(["scheduling"]));
    assert_eq!(
        matching["provides"],
        json!({ "entities": 2, "pages": 0, "automations": 0 })
    );
    let scheduling = by_id(&page["modules"], "scheduling");
    let autos = page["automations"].as_array().unwrap();
    let of = autos.iter().filter(|x| x["module"] == "scheduling").count();
    assert!(of > 0);
    assert_eq!(scheduling["provides"]["automations"], json!(of));
    assert_eq!(scheduling["provides"]["pages"], 1);
    let nudge = |p: &J| by_id(&p["automations"], "report_nudge")["label"].clone();
    assert_ne!(nudge(&page), nudge(&fr));
    assert_ne!(nudge(&page), "report_nudge");
    // One line per automation, however many versions the pack still declares.
    let declared = &s.manifest.automations.automations;
    let ids: std::collections::BTreeSet<&str> = declared.iter().map(|x| x.id.as_str()).collect();
    assert!(
        declared.len() > ids.len(),
        "the pack has an automation in two versions"
    );
    assert_eq!(autos.len(), ids.len(), "AN OLD VERSION is listed");

    let (st, j) = call(&s, "GET", PATH, &tutor, None).await;
    assert_eq!(st, 403, "A TUTOR READS THE MODULES: {j}");
    let (st, j) = call(&s, "GET", &format!("{PATH}?x=1"), &a, None).await;
    assert_eq!((st, &j["code"]), (422, &json!("field.unknown")), "{j}");
    drop(s);
    db.drop_db().await;
}
