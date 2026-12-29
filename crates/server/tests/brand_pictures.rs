//! An agency's own logos and tab icon (`crates/kernel/src/brand.rs`, `crates/server/src/look.rs`) over HTTP on a real
//! database: only its administrators upload, only a picture is taken and only what is published is seen by anyone;
//! a version always finds its pictures again.
#![cfg(feature = "testkit")]

use std::sync::Arc;
use std::time::Duration;

use adapter_channels::CaptureChannels;
use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request};
use chrono::TimeDelta;
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::config_versions::ConfigDraft;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, RequestCtx, TenantId, Uuid};
use manifest::Manifest;
use serde_json::{Value as J, json};
use server::ui::{Builds, Snapshot};
use server::{AppState, DevAuth, Shared, app_with};
use tower::ServiceExt;

const UPLOAD: &str = "/v1/config/theme/pictures";
const KEY: &str = "brand.pictures";

/// A small pack: 64 KB a picture at most, 1 MB of files.
fn state(db: &TestDb) -> Shared {
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let mut man = manifest::tutoring().clone();
    for (key, value) in [
        ("brand.picture_max_bytes", 65_536),
        ("files.tenant_max_bytes", 1_048_576),
    ] {
        let d = man.registry.iter_mut().find(|k| k.key == key).unwrap();
        (d.min, d.default) = (Some(1), json!(value));
    }
    let man: &'static Manifest = Box::leak(Box::new(man));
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

struct Agency {
    admin: String,
    /// An administrator of one site only.
    site: String,
    tutor: String,
    ctx: RequestCtx,
}

async fn agency(db: &TestDb, s: &Shared) -> Agency {
    let t = TenantId(Uuid::new_v4());
    let [net, unit] = [(); 2].map(|_| Uuid::new_v4());
    db.add_tenant(t, true).await;
    db.add_org(t, &[(net, None), (unit, Some(net))]).await;
    let [admin, site, tutor] = [(); 3].map(|_| ActorId(Uuid::new_v4()));
    db.bootstrap_member(t, admin, net, "coordinator", &[net])
        .await;
    db.bootstrap_member(t, site, unit, "coordinator", &[unit])
        .await;
    db.bootstrap_member(t, tutor, net, "tutor", &[]).await;
    let tok = |a| s.auth.issue(t, a, 36_000_000).unwrap();
    Agency {
        admin: tok(admin),
        site: tok(site),
        tutor: tok(tutor),
        ctx: RequestCtx::user(t, admin),
    }
}

/// A web app built for the agencies, with logos and a font of its own.
fn app(s: &Shared, agencies: &[(&str, &Agency)]) -> Router {
    let dir = std::env::temp_dir().join(format!("pictures-{}", Uuid::new_v4()));
    let put = |path: String, body: J| {
        let at = dir.join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, body.to_string()).unwrap();
    };
    put("index.html".into(), json!("page"));
    for (name, a) in agencies {
        put(
            format!("data/{name}.json"),
            json!({ "kernel_tenant": a.ctx.tenant.0 }),
        );
        // Another look than the server's: its colours stay, its logos are the agency's all the same.
        put(
            format!("theme/{name}/pack.json"),
            json!({ "pack": "another" }),
        );
        put(format!("theme/{name}/brand.json"), built());
    }
    let app = Arc::new(Snapshot::load(&dir).unwrap());
    std::fs::remove_dir_all(&dir).unwrap();
    let builds = Builds {
        web: Some(app.clone()),
        native: Some(app),
    };
    app_with(s.clone(), builds)
}

fn built() -> J {
    let one = json!({ "logo": { "full": "brand/one/full.svg", "mark": "brand/one/mark.svg" }, "fonts": [{ "family": "Own" }] });
    json!({ "light": one, "dark": one })
}

async fn raw(
    r: &Router,
    method: &str,
    path: &str,
    tok: Option<&str>,
    body: Vec<u8>,
) -> (u16, HeaderMap, Vec<u8>) {
    let mut req = Request::builder().method(method).uri(path);
    if let Some(t) = tok {
        req = req.header("authorization", format!("Bearer {t}"));
    }
    let res = r
        .clone()
        .oneshot(req.body(Body::from(body)).unwrap())
        .await
        .unwrap();
    let (st, h) = (res.status().as_u16(), res.headers().clone());
    (
        st,
        h,
        res.into_body().collect().await.unwrap().to_bytes().to_vec(),
    )
}

async fn upload(r: &Router, tok: &str, bytes: &[u8]) -> (u16, J) {
    let (st, _, body) = raw(r, "PUT", UPLOAD, Some(tok), bytes.to_vec()).await;
    (st, serde_json::from_slice(&body).unwrap_or(J::Null))
}

/// Uploads a picture and answers its digest.
async fn kept(r: &Router, a: &Agency, bytes: &[u8]) -> String {
    let (st, j) = upload(r, &a.admin, bytes).await;
    assert_eq!(st, 200, "{j}");
    j["sha256"].as_str().unwrap().to_string()
}

async fn brand(r: &Router, name: &str) -> J {
    let (st, _, body) = raw(
        r,
        "GET",
        &format!("/app/theme/{name}/brand.json"),
        None,
        vec![],
    )
    .await;
    assert_eq!(st, 200);
    serde_json::from_slice(&body).unwrap()
}

fn png(n: u8, size: usize) -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n".to_vec();
    b.resize(size, n);
    b
}

fn later(s: &Shared, by: TimeDelta) {
    s.test_clock.advance(TenantId(Uuid::nil()), by);
}

fn draft(base_version: i64, pictures: J) -> ConfigDraft {
    ConfigDraft {
        base_version,
        changes: [(KEY.to_string(), Some(pictures))].into(),
    }
}

async fn set(s: &Shared, a: &Agency, pictures: J) -> Option<String> {
    let set = s.kernel.set_tenant_setting(&a.ctx, KEY, pictures).await;
    set.err().map(|e| e.reason().code)
}

#[tokio::test]
async fn an_agency_shows_its_own_logos() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let s = state(&db);
    let (a, b) = (agency(&db, &s).await, agency(&db, &s).await);
    let r = app(&s, &[("one", &a), ("two", &b)]);
    let (light, dark) = (png(1, 900), b"\xff\xd8\xff\xe0 dark".to_vec());
    let (l, d) = (kept(&r, &a, &light).await, kept(&r, &a, &dark).await);
    assert_eq!(
        kept(&r, &a, &light).await,
        l,
        "the same picture twice is one"
    );
    assert_eq!(
        db.scalar("SELECT count(*) FROM files").await,
        2,
        "KEPT TWICE"
    );

    // Uploaded, not published: its administrators see it, and nobody else.
    let one = format!("{UPLOAD}/{l}");
    let (st, h, bytes) = raw(&r, "GET", &one, Some(&a.admin), vec![]).await;
    assert_eq!(
        (st, &h["content-type"], bytes),
        (200, &"image/png".parse().unwrap(), light.clone())
    );
    assert_eq!(h["cache-control"], "private, no-store");
    assert_eq!(
        raw(&r, "GET", &one, Some(&a.tutor), vec![]).await.0,
        403,
        "A TUTOR SEES A DRAFT LOGO"
    );
    assert_eq!(
        raw(&r, "GET", &one, Some(&b.admin), vec![]).await.0,
        404,
        "ANOTHER AGENCY'S PICTURE"
    );
    let public = |sha: &str, ext: &str| format!("/app/theme/one/logo/{sha}.{ext}");
    assert_eq!(
        raw(&r, "GET", &public(&l, "png"), None, vec![]).await.0,
        404,
        "SEEN BEFORE IT IS PUBLISHED"
    );
    assert_eq!(brand(&r, "one").await, built());

    let own = json!({ "logo": { "full": { "light": l, "dark": d } }, "favicon": l });
    assert_eq!(set(&s, &a, own.clone()).await, None);
    later(&s, TimeDelta::seconds(31));
    let now = brand(&r, "one").await;
    let url = |sha: &str, ext: &str| json!(format!("theme/one/logo/{sha}.{ext}"));
    assert_eq!(now["light"]["logo"]["full"], url(&l, "png"), "NOT ITS LOGO");
    assert_eq!(
        now["dark"]["logo"]["full"],
        url(&d, "jpg"),
        "NOT ITS DARK LOGO"
    );
    assert_eq!(now["dark"]["favicon"], url(&l, "png"), "NOT ITS TAB ICON");
    assert_eq!(
        now["light"]["logo"]["mark"], "brand/one/mark.svg",
        "as built where it chose none"
    );
    assert_eq!(now["light"]["fonts"], built()["light"]["fonts"]);
    let (st, h, bytes) = raw(&r, "GET", &public(&l, "png"), None, vec![]).await;
    assert_eq!((st, bytes), (200, light), "the picture itself");
    assert_eq!(
        (&h["content-type"], &h["x-content-type-options"]),
        (&"image/png".parse().unwrap(), &"nosniff".parse().unwrap())
    );
    assert_eq!(
        raw(&r, "POST", &public(&l, "png"), None, vec![]).await.0,
        405
    );
    assert_eq!(
        raw(
            &r,
            "GET",
            &format!("/app/theme/two/logo/{l}.png"),
            None,
            vec![]
        )
        .await
        .0,
        404,
        "UNDER ANOTHER AGENCY"
    );
    assert_eq!(brand(&r, "two").await, built(), "ANOTHER AGENCY'S LOGO");
    let (_, _, page) = raw(&r, "GET", "/v1/config/theme", Some(&a.admin), vec![]).await;
    assert_eq!(serde_json::from_slice::<J>(&page).unwrap()["pictures"], own);

    // The light one alone stands for the other modes; and without any, as built again.
    set(&s, &a, json!({ "logo": { "full": { "light": l } } })).await;
    later(&s, TimeDelta::seconds(31));
    assert_eq!(
        brand(&r, "one").await["dark"]["logo"]["full"],
        url(&l, "png"),
        "NO LOGO in the dark"
    );
    assert_eq!(
        raw(&r, "GET", &public(&d, "jpg"), None, vec![]).await.0,
        404,
        "STILL SHOWN once replaced"
    );
    set(&s, &a, json!({})).await;
    later(&s, TimeDelta::seconds(31));
    assert_eq!(brand(&r, "one").await, built());

    // A WebP too; in both apps, by HEAD as well, and nothing but the picture under its path.
    let mut webp = b"RIFF\0\0\0\0WEBP".to_vec();
    webp.resize(90, 7);
    let w = kept(&r, &a, &webp).await;
    set(&s, &a, json!({ "logo": { "icon": { "light": w } } })).await;
    later(&s, TimeDelta::seconds(31));
    for (at, why) in [
        ("/app", "NOT IN THE WEB APP"),
        ("/app/native", "NOT IN THE USAGER APP"),
    ] {
        let (_, _, body) = raw(
            &r,
            "GET",
            &format!("{at}/theme/one/brand.json"),
            None,
            vec![],
        )
        .await;
        let brand: J = serde_json::from_slice(&body).unwrap();
        let file = format!("theme/one/logo/{w}.webp");
        assert_eq!(brand["dark"]["logo"]["icon"], json!(file), "{why}");
        for method in ["GET", "HEAD"] {
            let (st, h, body) = raw(&r, method, &format!("{at}/{file}"), None, vec![]).await;
            assert_eq!(
                (st, &h["content-type"]),
                (200, &"image/webp".parse().unwrap()),
                "{why} {method}"
            );
            assert_eq!(
                body,
                if method == "GET" {
                    webp.clone()
                } else {
                    vec![]
                }
            );
        }
        let (st, ..) = raw(
            &r,
            "GET",
            &format!("{at}/theme/one/logo/{l}.png"),
            None,
            vec![],
        )
        .await;
        assert_eq!(st, 404, "ANOTHER ANSWER for what is not published, {at}");
    }
    // An agency no longer served shows nothing of its own.
    db.exec(&format!(
        "UPDATE tenants SET suspended_at = now() WHERE id = '{}'",
        a.ctx.tenant.0
    ))
    .await;
    later(&s, TimeDelta::seconds(31));
    assert_eq!(
        brand(&r, "one").await,
        built(),
        "STILL SHOWN once suspended"
    );
    drop((s, r));
    db.drop_db().await;
}

#[tokio::test]
async fn only_an_administrator_uploads_and_only_pictures() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let s = state(&db);
    let (a, b) = (agency(&db, &s).await, agency(&db, &s).await);
    let r = app(&s, &[("one", &a)]);
    let (st, j) = upload(&r, &a.tutor, &png(1, 90)).await;
    let refused = (403, &json!("access.forbidden"));
    assert_eq!((st, &j["code"]), refused, "A TUTOR UPLOADS: {j}");
    let (st, j) = upload(&r, &a.site, &png(1, 90)).await;
    assert_eq!(st, 403, "ONE SITE'S ADMINISTRATOR UPLOADS: {j}");
    let (st, _) = upload(&r, &a.tutor, b"<svg/>").await;
    assert_eq!(st, 403, "told what is taken before who may");
    assert_eq!(raw(&r, "PUT", UPLOAD, None, png(1, 90)).await.0, 401);
    for (bytes, code, why) in [
        (
            b"<svg xmlns='http://www.w3.org/2000/svg' onload='x()'/>".to_vec(),
            "file.type_refused",
            "A SCRIPT",
        ),
        (b"%PDF-1.7".to_vec(), "file.type_refused", "NOT A PICTURE"),
    ] {
        let (st, j) = upload(&r, &a.admin, &bytes).await;
        assert_eq!((st, &j["code"]), (422, &json!(code)), "TAKEN: {why}");
    }
    assert_eq!(
        upload(&r, &a.admin, &png(1, 65_536)).await.0,
        200,
        "at the limit"
    );
    let (st, j) = upload(&r, &a.admin, &png(1, 65_537)).await;
    assert_eq!(
        (st, &j["code"]),
        (413, &json!("edge.body_too_large")),
        "READ OVER THE ROUTE'S LIMIT"
    );
    let big = s.kernel.put_picture(&a.ctx, png(1, 65_537)).await;
    assert_eq!(
        big.err().map(|e| e.reason().code).as_deref(),
        Some("file.too_large"),
        "TAKEN OVER THE LIMIT"
    );
    assert_eq!(
        db.scalar("SELECT count(*) FROM files").await,
        1,
        "a refused picture leaves nothing"
    );

    // The setting names a picture the agency has, and nothing else.
    let theirs = kept(&r, &b, &png(9, 90)).await;
    let logo = |v: &str| json!({ "logo": { "full": { "light": v } } });
    for (value, code, why) in [
        (
            logo(&theirs),
            "brand.picture_unknown",
            "ANOTHER AGENCY'S PICTURE AS LOGO",
        ),
        (
            json!({ "favicon": theirs }),
            "brand.picture_unknown",
            "ANOTHER'S AS TAB ICON",
        ),
        (
            logo("https://example.test/logo.png"),
            "config.bad_value",
            "AN OUTSIDE ADDRESS",
        ),
        (
            logo(&theirs.to_uppercase()),
            "config.bad_value",
            "ANOTHER SPELLING",
        ),
        (
            json!({ "logo": { "page": { "light": theirs } } }),
            "config.bad_value",
            "AN UNKNOWN PLACE",
        ),
        (
            json!({ "logo": { "full": { "sepia": theirs } } }),
            "config.bad_value",
            "AN UNKNOWN MODE",
        ),
        (json!({ "fonts": [] }), "config.bad_value", "A FONT"),
        (json!([]), "config.bad_value", "A LIST"),
    ] {
        let got = set(&s, &a, value.clone()).await;
        assert_eq!(got.as_deref(), Some(code), "TAKEN: {why}");
        let saved = s.kernel.save_config_draft(&a.ctx, draft(0, value)).await;
        assert_eq!(saved.unwrap_err().reason().code, code, "DRAFTED: {why}");
    }

    // All its files together, those of its records too: fourteen more of 64 KB fill the megabyte.
    file(&db, &a, &"c".repeat(64), 65_536).await;
    for n in 2..=15 {
        kept(&r, &a, &png(n, 65_536)).await;
    }
    let (st, j) = upload(&r, &a.admin, &png(17, 90)).await;
    assert_eq!(
        (st, &j["code"]),
        (409, &json!("file.tenant_full")),
        "OVER THE AGENCY'S TOTAL"
    );
    kept(&r, &b, &png(17, 90)).await;
    drop((s, r));
    db.drop_db().await;
}

/// A file of a record of the agency, stored long ago.
async fn file(db: &TestDb, a: &Agency, sha: &str, size: usize) {
    db.exec(&format!(
        "INSERT INTO files (tenant_id, entity, record_id, field, id, size, sha256, bytes) VALUES \
         ('{}', 'partner', gen_random_uuid(), 'agreement', '00000000-0000-7000-8000-000000000001', {size}, '{sha}', '\\x{}')",
        a.ctx.tenant.0,
        "89504e470d0a1a0a"
    ))
    .await;
}

/// The files of the agency's records are no logos: never taken as one, shown as one or cleaned up with them.
#[tokio::test]
async fn a_records_file_is_no_logo() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let s = state(&db);
    let a = agency(&db, &s).await;
    let r = app(&s, &[("one", &a)]);
    let theirs = "c".repeat(64);
    file(&db, &a, &theirs, 8).await;
    let (st, ..) = raw(
        &r,
        "GET",
        &format!("{UPLOAD}/{theirs}"),
        Some(&a.admin),
        vec![],
    )
    .await;
    assert_eq!(st, 404, "A RECORD'S FILE IS READ by its digest");
    let got = set(&s, &a, json!({ "favicon": theirs })).await;
    assert_eq!(
        got.as_deref(),
        Some("brand.picture_unknown"),
        "A RECORD'S FILE IS PUBLISHED"
    );

    // Set by a single key: no version names it, only the value.
    let live = kept(&r, &a, &png(1, 90)).await;
    assert_eq!(set(&s, &a, json!({ "favicon": live })).await, None);
    db.exec("DELETE FROM config_snapshots").await;
    s.test_clock.advance(a.ctx.tenant, TimeDelta::days(8));
    kept(&r, &a, &png(2, 90)).await;
    assert!(
        s.kernel.picture(&a.ctx, &live).await.is_ok(),
        "THE LIVE LOGO IS CLEANED UP"
    );
    let left = db
        .scalar("SELECT count(*) FROM files WHERE entity = 'partner'")
        .await;
    assert_eq!(left, 1, "A RECORD'S FILE IS CLEANED UP");
    let b = agency(&db, &s).await;
    file(&db, &b, &theirs, 1_048_576).await;
    let (st, j) = upload(&r, &b.admin, &png(1, 90)).await;
    let full = (409, &json!("file.tenant_full"));
    assert_eq!((st, &j["code"]), full, "RECORDS' FILES ARE NOT COUNTED");
    drop((s, r));
    db.drop_db().await;
}

/// Uploads (which clean up) and settings that name a picture take turns, one agency at a time.
#[tokio::test]
async fn uploading_and_naming_take_turns() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let s = state(&db);
    let a = agency(&db, &s).await;
    let r = app(&s, &[("one", &a)]);
    let sha = kept(&r, &a, &png(1, 90)).await;
    let turn = format!(
        "SELECT pg_advisory_xact_lock(hashtextextended('kernel.files.{}', 0))",
        a.ctx.tenant.0
    );
    let held = db.hold(&turn).await;
    let (k, c) = (s.clone(), a.ctx);
    let up = tokio::spawn(async move { k.kernel.put_picture(&c, png(2, 90)).await.is_ok() });
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!up.is_finished(), "AN UPLOAD DOES NOT WAIT its turn");
    held.release().await;
    assert!(up.await.unwrap());

    let held = db.hold(&turn).await;
    let (k, c) = (s.clone(), a.ctx);
    let icon = json!({ "favicon": sha });
    let name =
        tokio::spawn(async move { k.kernel.set_tenant_setting(&c, KEY, icon).await.is_ok() });
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!name.is_finished(), "NAMING DOES NOT WAIT its turn");
    held.release().await;
    assert!(name.await.unwrap());
    drop((s, r));
    db.drop_db().await;
}

/// What nothing names goes after its days, at the next upload; what a draft or an old version names stays.
#[tokio::test]
async fn a_version_finds_its_logo_again() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let s = state(&db);
    let (a, b) = (agency(&db, &s).await, agency(&db, &s).await);
    let r = app(&s, &[("one", &a)]);
    let mut shas = vec![];
    kept(&r, &a, &png(7, 90)).await;
    for n in 1..=4 {
        shas.push(kept(&r, &a, &png(n, 90)).await);
    }
    let theirs = kept(&r, &b, &png(1, 90)).await;
    let [old, live, drafted, unused] = &shas[..] else {
        panic!()
    };
    let icon = |sha: &str| json!({ "favicon": sha });
    let publish = async |v: J| {
        let base = s.kernel.config_history(&a.ctx).await.unwrap().1;
        s.kernel
            .save_config_draft(&a.ctx, draft(base, v))
            .await
            .unwrap();
        s.kernel
            .publish_config_draft(&a.ctx, "a new icon")
            .await
            .unwrap()
    };
    let first = publish(icon(old)).await;
    let second = publish(icon(live)).await;
    s.kernel
        .save_config_draft(&a.ctx, draft(second, icon(drafted)))
        .await
        .unwrap();

    let has = async |ctx: &RequestCtx, sha: &str| s.kernel.picture(ctx, sha).await.is_ok();
    s.test_clock.advance(a.ctx.tenant, TimeDelta::days(6));
    let twice = kept(&r, &a, &png(7, 90)).await;
    assert!(has(&a.ctx, unused).await, "GONE BEFORE ITS DAYS");
    s.test_clock.advance(a.ctx.tenant, TimeDelta::days(2));
    let new = kept(&r, &a, &png(6, 90)).await;
    assert!(!has(&a.ctx, unused).await, "KEPT FOR EVER");
    assert!(has(&a.ctx, &new).await);
    assert!(has(&a.ctx, &twice).await, "GONE THOUGH UPLOADED AGAIN");
    for (sha, why) in [
        (live, "PUBLISHED"),
        (drafted, "DRAFTED"),
        (old, "AN OLD VERSION'S"),
    ] {
        assert!(has(&a.ctx, sha).await, "TAKEN AWAY: {why}");
    }
    assert!(has(&b.ctx, &theirs).await, "ANOTHER AGENCY'S");
    let back = s
        .kernel
        .restore_config_version(&a.ctx, first, "the first icon")
        .await;
    back.expect("the first version's icon is still there");
    drop((s, r));
    db.drop_db().await;
}
