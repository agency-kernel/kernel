//! `GET /v1/config/theme` and the setting `brand.palette` over HTTP on a real database: each agency its own colours over
//! the pack's look; what would reach a stylesheet as anything but a colour, or leave a text too faint, is refused.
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
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

const PATH: &str = "/v1/config/theme";

async fn world() -> Option<(TestDb, Shared)> {
    world_of(manifest::tutoring()).await
}

async fn world_of(man: &'static manifest::Manifest) -> Option<(TestDb, Shared)> {
    let db = TestDb::new().await?;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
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
    Some((db, s))
}

/// A new agency's coordinator and tutor, as tokens; the coordinator's own context.
async fn agency(db: &TestDb, s: &Shared) -> (String, String, RequestCtx) {
    let (t, net) = (TenantId(Uuid::new_v4()), Uuid::new_v4());
    db.add_tenant(t, true).await;
    db.add_org(t, &[(net, None)]).await;
    let [admin, tutor] = [(); 2].map(|_| ActorId(Uuid::new_v4()));
    db.bootstrap_member(t, admin, net, "coordinator", &[net])
        .await;
    db.bootstrap_member(t, tutor, net, "tutor", &[]).await;
    let tok = |a| s.auth.issue(t, a, 3600).unwrap();
    (tok(admin), tok(tutor), RequestCtx::user(t, admin))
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

const PRIMARY: &str = "ref.color.primary.600";

#[tokio::test]
async fn each_agency_has_its_own_colours() {
    let Some((db, s)) = world().await else { return };
    let ((a, tutor, admin), (b, ..)) = (agency(&db, &s).await, agency(&db, &s).await);
    let set = async |tok: &str, version: i64, palette: J| {
        let body = json!({ "version": version, "values": { "brand.palette": palette } });
        call(&s, "PATCH", "/v1/settings", tok, Some(body)).await
    };
    let (st, page) = call(&s, "GET", PATH, &a, None).await;
    assert_eq!(st, 200, "{page}");
    assert_eq!(page["overlay"], json!({ "set": {}, "schemes": {} }));
    assert_eq!(page["pack"]["id"], "tutoring");
    assert_eq!(
        page["pack"]["set"][PRIMARY], "#b4441f",
        "the pack's own look"
    );
    let colours = page["colours"].as_array().unwrap();
    assert!(colours.contains(&json!(PRIMARY)));
    assert!(!colours.contains(&json!("ref.color.transparent")));

    let own =
        json!({ "set": { PRIMARY: "#9c3a1a" }, "schemes": { "dark": { PRIMARY: "#8c3416" } } });
    let (st, j) = set(&a, 0, own.clone()).await;
    assert_eq!(st, 200, "{j}");
    let (_, page) = call(&s, "GET", PATH, &a, None).await;
    assert_eq!((&page["overlay"], &page["version"]), (&own, &json!(1)));
    let (_, other) = call(&s, "GET", PATH, &b, None).await;
    assert_eq!(
        other["overlay"]["set"],
        json!({}),
        "ANOTHER AGENCY'S COLOURS show"
    );

    for (palette, code) in [
        (
            json!({ "set": { PRIMARY: "#fff; } body { display: none" } }),
            "theme.not_a_colour",
        ),
        (
            json!({ "set": { "color.brand.primary": "#9c3a1a" } }),
            "theme.colour_unknown",
        ),
        // Readable over the core's look, not over the pack's own ground.
        (
            json!({ "set": { "ref.color.neutral.600": "#707070" } }),
            "theme.contrast_low",
        ),
        (
            json!({ "schemes": { "sepia": {} } }),
            "theme.scheme_unknown",
        ),
        (
            json!({ "schemes": { "light": { PRIMARY: "#f2c4b0" } } }),
            "theme.contrast_low",
        ),
        (
            json!({ "assets": { "logo": "https://example.test/x" } }),
            "config.bad_value",
        ),
        (json!([]), "config.bad_value"),
    ] {
        let (st, j) = set(&a, 1, palette.clone()).await;
        assert_eq!(
            (st, &j["code"]),
            (422, &json!(code)),
            "TAKEN: {palette} {j}"
        );
        let key = "brand.palette";
        let one = s
            .kernel
            .set_tenant_setting(&admin, key, palette.clone())
            .await;
        let got = one.err().map(|e| e.reason().code);
        assert_eq!(got.as_deref(), Some(code), "TAKEN ONE AT A TIME: {palette}");
    }
    let (_, page) = call(&s, "GET", PATH, &a, None).await;
    assert_eq!(page["overlay"], own, "a refused colour changes nothing");

    let (st, j) = call(&s, "GET", PATH, &tutor, None).await;
    assert_eq!(st, 403, "A TUTOR READS THE SETTINGS: {j}");
    drop(s);
    db.drop_db().await;
}

/// A pack that chooses a look: the page is told which, from what brand, and the colours that look lets an agency change.
#[tokio::test]
async fn a_packs_look_and_its_own_colours_are_told() {
    let mut man = manifest::tutoring().clone();
    let look = json!({ "look": "modern", "brand": { "color": "#0f766e" } });
    let look: manifest::theme::Theme = serde_json::from_value(look).unwrap();
    (man.theme.look, man.theme.brand) = (look.look, look.brand);
    let Some((db, s)) = world_of(Box::leak(Box::new(man))).await else {
        return;
    };
    let (a, ..) = agency(&db, &s).await;
    let (st, page) = call(&s, "GET", PATH, &a, None).await;
    assert_eq!(st, 200, "{page}");
    let told = (&page["pack"]["look"], &page["pack"]["brand"]);
    let want = (&json!("modern"), &json!({ "color": "#0f766e" }));
    assert_eq!(told, want, "THE LOOK is not told");
    let colours = page["colours"].as_array().unwrap();
    assert!(
        colours.contains(&json!("sheet.frame")),
        "THE LOOK'S OWN COLOURS are not offered"
    );
    drop(s);
    db.drop_db().await;
}
