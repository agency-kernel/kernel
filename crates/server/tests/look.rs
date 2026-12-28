//! The app's theme files in the agency's own colours (`crates/server/src/look.rs`), on a real database: each agency's
//! own, asked without a sign-in, readable whatever the pack's look became, as built in every other case, and never more
//! than one read of the database at a time.
#![cfg(feature = "testkit")]

use std::sync::Arc;
use std::time::Duration;

use adapter_channels::CaptureChannels;
use axum::Router;
use axum::body::Body;
use axum::http::Request;
use chrono::TimeDelta;
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, RequestCtx, TenantId, Uuid};
use manifest::Manifest;
use serde_json::{Value as J, json};
use server::ui::{Builds, Snapshot};
use server::{AppState, DevAuth, Shared, app_with};
use tower::ServiceExt;

fn state(db: &TestDb, man: &'static Manifest) -> Shared {
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    Arc::new(AppState {
        kernel: Arc::new(db.kernel(clock.clone()).with_manifest(man)),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    })
}

/// A new agency and its admin.
async fn agency(db: &TestDb) -> RequestCtx {
    let (t, net) = (TenantId(Uuid::new_v4()), Uuid::new_v4());
    db.add_tenant(t, true).await;
    db.add_org(t, &[(net, None)]).await;
    let admin = ActorId(Uuid::new_v4());
    db.bootstrap_member(t, admin, net, "coordinator", &[net])
        .await;
    RequestCtx::user(t, admin)
}

const BUILT: &str = "#010101";

/// A build for each named agency: its theme files as the UI compiler writes them, over the look of `pack` (`<pack>`, or
/// `<pack> <look>` for one that is not the classic look).
fn build(agencies: &[(&str, &str, TenantId)]) -> Arc<Snapshot> {
    let dir = std::env::temp_dir().join(format!("look-{}", Uuid::new_v4()));
    let put = |path: String, body: J| {
        let at = dir.join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, body.to_string()).unwrap();
    };
    put("index.html".into(), json!("page"));
    for (name, pack, tenant) in agencies {
        put(
            format!("data/{name}.json"),
            json!({ "kernel_tenant": tenant.0 }),
        );
        let (pack, look) = pack.split_once(' ').unwrap_or((pack, "classic"));
        put(
            format!("theme/{name}/pack.json"),
            json!({ "pack": pack, "look": look }),
        );
        put(
            format!("theme/{name}/brand.json"),
            json!({ "light": { "color.link": BUILT } }),
        );
        let files = [
            ("light-comfortable", "light", None),
            ("dark-compact", "dark", None),
            ("light-comfortable-large", "light", Some("large")),
        ];
        for (file, scheme, size) in files {
            let mut built = json!({ "mode.scheme": scheme, "color.brand.primary": BUILT, "color.link": BUILT,
                "color.surface.clear": BUILT, "sheet.frame": BUILT, "font.size.body": "15px" });
            if let Some(size) = size {
                built["mode.size"] = json!(size);
            }
            put(format!("theme/{name}/{file}.json"), built);
        }
    }
    let app = Snapshot::load(&dir).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    Arc::new(app)
}

/// The whole server over the build, as the web app and as the usager app.
fn served(s: &Shared, app: &Arc<Snapshot>) -> Router {
    let builds = Builds {
        web: Some(app.clone()),
        native: Some(app.clone()),
    };
    app_with(s.clone(), builds)
}

async fn ask(r: &Router, path: &str) -> J {
    let req = Request::get(path).body(Body::empty()).unwrap();
    let res = r.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), 200, "{path}");
    let h = res.headers().clone();
    assert_eq!(
        h["cache-control"], "no-cache",
        "a change shows at the next load"
    );
    assert_eq!(h["content-type"], "application/json");
    let body = res.into_body().collect().await.unwrap().to_bytes();
    let length = h["content-length"].to_str().unwrap();
    assert_eq!(length, body.len().to_string(), "ANOTHER FILE'S LENGTH");
    serde_json::from_slice(&body).unwrap()
}

/// A theme file of the web app, asked with no sign-in.
async fn theme(r: &Router, name: &str, file: &str) -> J {
    ask(r, &format!("/app/theme/{name}/{file}.json")).await
}

async fn set(s: &Shared, c: &RequestCtx, palette: J) {
    let set = s
        .kernel
        .set_tenant_setting(c, "brand.palette", palette)
        .await;
    set.unwrap();
}

fn later(s: &Shared, seconds: i64) {
    s.test_clock
        .advance(TenantId(Uuid::nil()), TimeDelta::seconds(seconds));
}

const LIGHT: &str = "light-comfortable";
const PRIMARY: &str = "color.brand.primary";

fn own() -> J {
    json!({ "set": { "ref.color.primary.600": "#0F5E5A" }, "schemes": { "dark": { "ref.color.primary.400": "#7fd0cb" } } })
}

#[tokio::test]
async fn the_app_opens_in_the_agencys_own_colours() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let s = state(&db, manifest::tutoring());
    let (a, b) = (agency(&db).await, agency(&db).await);
    let unknown = TenantId(Uuid::new_v4());
    let app = build(&[
        ("one", "tutoring", a.tenant),
        ("two", "tutoring", b.tenant),
        ("none", "tutoring", unknown),
        ("elsewhere", "another", a.tenant),
    ]);
    let r = served(&s, &app);
    let built = theme(&r, "one", LIGHT).await;
    assert_eq!(built[PRIMARY], BUILT, "no colours of its own: as built");

    set(&s, &a, own()).await;
    later(&s, 29);
    assert_eq!(
        theme(&r, "one", LIGHT).await,
        built,
        "READ AGAIN before its time: anyone may ask"
    );
    later(&s, 2);
    let light = theme(&r, "one", LIGHT).await;
    assert_eq!(light[PRIMARY], "#0f5e5a", "NOT THE AGENCY'S COLOUR");
    assert_eq!(
        light["color.link"], "#a33d1a",
        "NOT THE PACK'S LOOK under it"
    );
    assert_eq!(light["color.surface.clear"], "transparent");
    assert_eq!(light["font.size.body"], "15px", "only colours change");
    let names = |j: &J| j.as_object().unwrap().len();
    assert_eq!(
        names(&light),
        names(&built),
        "NAMES the app's build has not"
    );
    let dark = theme(&r, "one", "dark-compact").await;
    assert_eq!(dark[PRIMARY], "#7fd0cb", "NOT ITS SCHEME'S COLOUR");
    let usager = ask(&r, &format!("/app/native/theme/one/{LIGHT}.json")).await;
    assert_eq!(usager, light, "NOT IN THE USAGER APP");
    let encoded = ask(&r, "/app/theme/%6Fne/light%2Dcomfortable.json").await;
    assert_eq!(encoded, light, "ANOTHER SPELLING of the path");

    for (name, why) in [
        ("two", "ANOTHER AGENCY'S COLOURS"),
        ("none", "no such agency"),
        ("elsewhere", "OVER A LOOK it was not checked on"),
    ] {
        assert_eq!(theme(&r, name, LIGHT).await, built, "{why}");
    }
    let brand = ask(&r, "/app/theme/one/brand.json").await;
    assert_eq!(
        brand,
        json!({ "light": { "color.link": BUILT } }),
        "not a theme file"
    );
    drop((s, r));
    db.drop_db().await;
}

/// A newer pack: another look, and another time between two reads.
#[tokio::test]
async fn colours_follow_the_look_of_the_day() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let (a, b) = (agency(&db).await, agency(&db).await);
    let app = build(&[("one", "tutoring", a.tenant), ("two", "tutoring", b.tenant)]);
    let now = state(&db, manifest::tutoring());
    set(&now, &a, own()).await;
    set(
        &now,
        &b,
        json!({ "set": { "ref.color.neutral.600": "#6e6e6e" } }),
    )
    .await;
    let r = served(&now, &app);
    let faint = theme(&r, "two", LIGHT).await;
    assert_ne!(faint[PRIMARY], BUILT, "readable today");

    let mut newer = manifest::tutoring().clone();
    let look = json!({ "set": { "ref.color.neutral.50": "#f6e6d0" }, "sizes": { "large": { "schemes": { "light": { "color.brand.primary": "#123456" } } } } });
    let look: manifest::theme::Theme = serde_json::from_value(look).unwrap();
    newer.theme.set.extend(look.set);
    let key = newer
        .registry
        .iter_mut()
        .find(|k| k.key == "ui.look_cache_seconds");
    key.unwrap().default = json!(5);
    let mut sized = newer.clone();
    sized.theme.set.remove("ref.color.neutral.50");
    sized.theme.sizes = look.sizes;
    let [newer, sized] = [newer, sized].map(|m| state(&db, Box::leak(Box::new(m))));
    let kept = theme(&served(&newer, &app), "two", LIGHT).await;
    assert_eq!(kept[PRIMARY], BUILT, "AN UNREADABLE PALETTE is drawn");

    let r = served(&sized, &app);
    let large = theme(&r, "one", "light-comfortable-large").await;
    assert_eq!(large[PRIMARY], "#123456", "NOT ITS SIZE'S COLOUR");
    set(&sized, &a, json!({})).await;
    later(&sized, 6);
    assert_eq!(
        theme(&r, "one", LIGHT).await[PRIMARY],
        BUILT,
        "NOT AFTER THE TIME the platform sets"
    );
    drop((now, newer, sized, r));
    db.drop_db().await;
}

/// A pack that chooses the modern look: its colours are the look's, mixed from its brand, and the agency's go over them.
#[tokio::test]
async fn a_modern_app_keeps_its_look_under_the_agencys_colours() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let mut modern = manifest::tutoring().clone();
    let look = json!({ "look": "modern", "brand": { "color": "#0f766e" } });
    let look: manifest::theme::Theme = serde_json::from_value(look).unwrap();
    (modern.theme.look, modern.theme.brand) = (look.look, look.brand);
    let s = state(&db, Box::leak(Box::new(modern)));
    let (a, b) = (agency(&db).await, agency(&db).await);
    let app = build(&[
        ("one", "tutoring modern", a.tenant),
        ("two", "tutoring", b.tenant),
    ]);
    let frame = json!({ "schemes": { "light": { "sheet.frame": "#e8f1f0" } } });
    set(&s, &a, frame.clone()).await;
    set(&s, &b, frame).await;
    let r = served(&s, &app);
    let light = theme(&r, "one", LIGHT).await;
    assert_eq!(
        light[PRIMARY], "#0f766e",
        "THE CLASSIC COLOURS over a modern app"
    );
    assert_eq!(
        light["sheet.frame"], "#e8f1f0",
        "NOT THE AGENCY'S OWN SHEET"
    );
    let dark = theme(&r, "one", "dark-compact").await;
    assert_ne!(dark["sheet.frame"], "#e8f1f0", "A LIGHT SHEET in the dark");
    assert_ne!(dark["sheet.frame"], BUILT);
    let two = theme(&r, "two", LIGHT).await;
    assert_eq!(two[PRIMARY], BUILT, "OVER ANOTHER LOOK than the build's");
    drop((s, r));
    db.drop_db().await;
}

/// Reads of the agencies' values that wait in the database.
async fn waiting(db: &TestDb) -> i64 {
    let sql = "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() AND wait_event_type = 'Lock'";
    db.scalar(sql).await
}

#[tokio::test]
async fn a_slow_or_failing_database_costs_one_read_and_no_colours() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let s = state(&db, manifest::tutoring());
    let (a, b) = (agency(&db).await, agency(&db).await);
    let app = build(&[("one", "tutoring", a.tenant), ("two", "tutoring", b.tenant)]);
    set(&s, &a, own()).await;
    let r = served(&s, &app);

    // It hangs: whoever leaves half way leaves the read running, and nobody starts another.
    let held = db
        .hold("LOCK TABLE config_values IN ACCESS EXCLUSIVE MODE")
        .await;
    for _ in 0..5 {
        let left = tokio::time::timeout(Duration::from_millis(60), theme(&r, "one", LIGHT));
        assert!(left.await.is_err(), "the first moments are waited for");
    }
    assert_eq!(
        waiting(&db).await,
        1,
        "ONE READ EACH for those who left, or none"
    );
    // Still hanging when the next read would be due: no second one, and whoever comes now has no wait of their own.
    later(&s, 31);
    let since = std::time::Instant::now();
    for _ in 0..6 {
        let asked = tokio::time::timeout(Duration::from_secs(5), theme(&r, "one", LIGHT));
        asked.await.expect("HANGS WITH THE DATABASE");
    }
    assert!(
        since.elapsed() < Duration::from_millis(1500),
        "EACH READER WAITS the whole time"
    );
    assert_eq!(waiting(&db).await, 1, "ANOTHER READ beside one that hangs");
    let other = tokio::time::timeout(Duration::from_secs(5), theme(&r, "two", LIGHT)).await;
    let other = other.expect("ANOTHER AGENCY hangs with it");
    assert_eq!(other[PRIMARY], BUILT, "as built meanwhile");
    held.release().await;
    let mut tries = 0;
    while theme(&r, "one", LIGHT).await[PRIMARY] != "#0f5e5a" {
        tries += 1;
        assert!(tries < 200, "THE READ IS LOST with who asked for it");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // It fails: the colours stay.
    db.exec("ALTER TABLE config_values RENAME TO gone").await;
    later(&s, 31);
    let kept = theme(&r, "one", LIGHT).await;
    assert_eq!(
        kept[PRIMARY], "#0f5e5a",
        "A FAILED READ takes the colours away"
    );
    db.exec("ALTER TABLE gone RENAME TO config_values").await;
    drop((s, r));
    db.drop_db().await;
}
