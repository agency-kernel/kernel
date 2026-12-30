//! Media items (back office D11, `packs/tutoring/blueprints/media_item.yaml`) over HTTP on a real database: every
//! member reads them; only managers create, change, archive and reactivate them (on the edge and on the command
//! routes); an archived item is read-only; the address is https or a pack asset with a strict path (core format
//! `https_or_asset`, no `@`, IP literal or localhost); another agency reads, writes and lists none of ours. Every
//! refusal follows the positive case.
#![cfg(feature = "testkit")]

use std::collections::BTreeMap;
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

/// `coord`, `tutor`, `parent` and `child` are at the site, the manager on the network; `other` manages another agency.
const PEOPLE: [&str; 6] = ["manager", "coord", "tutor", "parent", "child", "other"];
/// Every member who may read but not write.
const READERS: [&str; 4] = ["coord", "tutor", "parent", "child"];
/// Who reads them and keeps none.
const MEMBERS: [&str; 3] = ["tutor", "parent", "child"];

struct W {
    s: Shared,
    _db: TestDb,
    tok: BTreeMap<&'static str, String>,
}

async fn world() -> Option<W> {
    world_on(manifest::tutoring()).await
}

/// The tutoring pack with media_item's audience on roles only.
fn roles_only() -> &'static manifest::Manifest {
    tutoring_with(&[(
        "packs/tutoring/blueprints/media_item.yaml",
        "audience: { roles: roles, mode: mode }",
        "audience: { roles: roles }",
    )])
}

/// The tutoring pack with, in each named file, one text put in place of another.
fn tutoring_with(edits: &[(&str, &str, &str)]) -> &'static manifest::Manifest {
    let mut files: Vec<(String, String)> = manifest::tutoring_sources()
        .files
        .iter()
        .map(|(p, t)| (p.to_string(), t.to_string()))
        .collect();
    for (path, from, to) in edits {
        let f = files.iter_mut().find(|(p, _)| p == path).unwrap();
        assert!(f.1.contains(from), "{path} does not contain {from:?}");
        f.1 = f.1.replacen(from, to, 1);
    }
    let m = manifest::Manifest::from_sources(&manifest::Sources {
        files: files
            .iter()
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect(),
    })
    .expect("the edited pack loads");
    Box::leak(Box::new(m))
}

async fn world_on(man: &'static manifest::Manifest) -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org_named(
        tenant,
        &[(net, None, "Network"), (site, Some(net), "North site")],
    )
    .await;
    let id: BTreeMap<&'static str, Uuid> = PEOPLE.iter().map(|k| (*k, Uuid::new_v4())).collect();
    for (who, unit, role, scope) in [
        ("manager", net, "manager", vec![]),
        ("coord", site, "coordinator", vec![site]),
        ("tutor", site, "tutor", vec![]),
        ("parent", site, "parent", vec![]),
        ("child", site, "learner", vec![]),
    ] {
        db.bootstrap_member(tenant, ActorId(id[who]), unit, role, &scope)
            .await;
    }
    let other_tenant = TenantId(Uuid::new_v4());
    db.add_tenant(other_tenant, true).await;
    let other_site = Uuid::new_v4();
    db.add_org(other_tenant, &[(other_site, None)]).await;
    db.bootstrap_member(
        other_tenant,
        ActorId(id["other"]),
        other_site,
        "manager",
        &[],
    )
    .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let s = Arc::new(AppState {
        // The address test writes about ninety times as one manager: the edge's rate keys at their declared maximum.
        kernel: Arc::new(
            server::edge::widest_rates(man)
                .into_iter()
                .fold(db.kernel_on(clock.clone(), man), |k, (key, v)| {
                    k.with_platform_setting(key, v).unwrap()
                }),
        ),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        test_clock,
        edge: Default::default(),
    });
    let mut tok = BTreeMap::new();
    for who in PEOPLE {
        let t = if who == "other" { other_tenant } else { tenant };
        tok.insert(who, s.auth.issue(t, ActorId(id[who]), 3600).unwrap());
    }
    Some(W { s, _db: db, tok })
}

impl W {
    async fn call(&self, method: &str, path: &str, who: &str, body: Option<J>) -> (StatusCode, J) {
        let b = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {}", self.tok[who]));
        let req = match body {
            Some(j) => b
                .header("content-type", "application/json")
                .body(Body::from(j.to_string()))
                .unwrap(),
            None => b.body(Body::empty()).unwrap(),
        };
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    /// Creates a record as `who`, expecting 201, and returns its id.
    async fn create(&self, who: &str, entity: &str, body: J) -> String {
        let (st, j) = self
            .call(
                "POST",
                &format!("/v1/records/{entity}"),
                who,
                Some(body.clone()),
            )
            .await;
        assert_eq!(
            st,
            StatusCode::CREATED,
            "{who} creates {entity} {body}: {j}"
        );
        j["id"].as_str().expect("id").to_string()
    }

    /// A PATCH with the version the manager reads first.
    async fn patch(&self, who: &str, entity: &str, id: &str, mut body: J) -> (StatusCode, J) {
        let path = format!("/v1/records/{entity}/{id}");
        let (_, cur) = self.call("GET", &path, "manager", None).await;
        body["version"] = cur["version"].clone();
        self.call("PATCH", &path, who, Some(body)).await
    }

    fn code(j: &J) -> Option<&str> {
        j["code"].as_str()
    }
}

/// Who keeps media items, and what an address may be.
#[tokio::test]
async fn who_keeps_media_items() {
    let Some(w) = world().await else { return };
    let bg = w
        .create("manager", "media_item", json!({ "kind": "background", "name": "Sky", "url": "https://example.org/sky.jpg", "sort_order": 1 }))
        .await;
    let video = w
        .create("manager", "media_item", json!({ "kind": "video", "name": "Welcome", "url": "asset:videos/welcome.mp4", "mode": "remote", "roles": ["learner", "parent"] }))
        .await;
    for who in READERS.iter().chain(["manager"].iter()) {
        let (st, j) = w
            .call("GET", &format!("/v1/records/media_item/{video}"), who, None)
            .await;
        assert_eq!(
            (st, j["name"].as_str()),
            (StatusCode::OK, Some("Welcome")),
            "{who}: {j}"
        );
        let (st, j) = w
            .call("GET", "/v1/records/media_item?f.kind=background", who, None)
            .await;
        assert_eq!(
            (st, j["items"].as_array().map(Vec::len)),
            (StatusCode::OK, Some(1)),
            "{who}: {j}"
        );
    }
    // A coordinator keeps them too (access/grants.d/media_item.yaml).
    let own = w
        .create(
            "coord",
            "media_item",
            json!({ "kind": "video", "name": "Ours", "url": "https://example.org/o.mp4" }),
        )
        .await;
    let (st, j) = w
        .patch("coord", "media_item", &own, json!({ "name": "Ours too" }))
        .await;
    assert_eq!(st, StatusCode::OK, "A COORDINATOR'S MEDIA ITEM: {j}");
    let path = format!("/v1/commands/media_items/{own}/archive");
    let (st, j) = w.call("POST", &path, "coord", Some(json!({}))).await;
    assert_eq!(st, StatusCode::OK, "a coordinator archives: {j}");
    for who in MEMBERS {
        let (st, j) = w
            .call(
                "POST",
                "/v1/records/media_item",
                who,
                Some(
                    json!({ "kind": "video", "name": "Mine", "url": "https://example.org/m.mp4" }),
                ),
            )
            .await;
        assert_eq!(
            (st, W::code(&j)),
            (StatusCode::FORBIDDEN, Some("access.forbidden")),
            "media item: {who} create: {j}"
        );
        let (st, j) = w
            .patch(who, "media_item", &bg, json!({ "name": "Renamed" }))
            .await;
        assert_eq!(
            (st, W::code(&j)),
            (StatusCode::FORBIDDEN, Some("access.forbidden")),
            "{who} edit: {j}"
        );
        for path in [
            format!("/v1/records/media_item/{bg}/archive"),
            format!("/v1/commands/media_items/{bg}/archive"),
        ] {
            let (st, j) = w.call("POST", &path, who, Some(json!({}))).await;
            assert_eq!(
                (st, W::code(&j)),
                (StatusCode::FORBIDDEN, Some("access.forbidden")),
                "{who} POST {path}: {j}"
            );
        }
    }
    // Closed lists: kind, mode, roles (each refused as not an option, naming its field).
    for (field, bad) in [
        (
            "kind",
            json!({ "kind": "audio", "name": "X", "url": "https://example.org/x" }),
        ),
        (
            "mode",
            json!({ "kind": "video", "name": "X", "url": "https://example.org/x", "mode": "hybrid" }),
        ),
        (
            "roles",
            json!({ "kind": "video", "name": "X", "url": "https://example.org/x", "roles": ["admin"] }),
        ),
    ] {
        let (st, j) = w
            .call(
                "POST",
                "/v1/records/media_item",
                "manager",
                Some(bad.clone()),
            )
            .await;
        assert_eq!(
            (st, W::code(&j), j["params"]["field"].as_str()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Some("field.not_an_option"),
                Some(field)
            ),
            "media item {field}: a value outside its list must be refused: {bad}: {j}"
        );
    }
    // The kind is fixed; archive makes it read-only; reactivate brings it back (manager, command route).
    let (st, j) = w
        .patch("manager", "media_item", &bg, json!({ "kind": "video" }))
        .await;
    assert_eq!(
        (st, W::code(&j)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("field.not_updatable")
        ),
        "media item: the kind is fixed after create: {j}"
    );
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/commands/media_items/{bg}/archive"),
            "manager",
            Some(json!({})),
        )
        .await;
    assert_eq!(
        (st, j["record"]["status"].as_str()),
        (StatusCode::OK, Some("archived")),
        "{j}"
    );
    let (st, _) = w
        .patch("manager", "media_item", &bg, json!({ "name": "Night" }))
        .await;
    assert!(st.is_client_error(), "an archived item is read-only: {st}");
    for who in MEMBERS {
        let (st, j) = w
            .call(
                "POST",
                &format!("/v1/commands/media_items/{bg}/reactivate"),
                who,
                Some(json!({})),
            )
            .await;
        assert_eq!(
            (st, W::code(&j)),
            (StatusCode::FORBIDDEN, Some("access.forbidden")),
            "{who} reactivate: {j}"
        );
    }
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/commands/media_items/{bg}/reactivate"),
            "manager",
            Some(json!({})),
        )
        .await;
    assert_eq!(
        (st, j["record"]["status"].as_str()),
        (StatusCode::OK, Some("active")),
        "{j}"
    );
}

/// A pack declares a multi-select as `kind: list` and its policies read it (ADR 004): from the blueprint to the
/// answer, the list and each single read name the same items. A tutor sees an item with no list, an empty one or one
/// that holds their role; a parent only one that holds theirs.
#[tokio::test]
async fn a_declared_list_decides_who_reads_a_record() {
    let man = tutoring_with(&[
        (
            "packs/tutoring/blueprints/media_item.yaml",
            "    status: { field: status, kind: string }\n",
            "    status: { field: status, kind: string }\n    shown_to: { field: roles, kind: list }\n",
        ),
        (
            "packs/tutoring/access/policies.cedar",
            "permit (principal, action == Action::\"view\", resource is MediaItem)\nwhen { resource.tenant == principal.tenant };",
            r#"permit (principal in Role::"tutor", action == Action::"view", resource is MediaItem)
when { resource.tenant == principal.tenant && (if resource has shown_to then resource.shown_to.isEmpty() || resource.shown_to.contains("tutor") else true) };
@id("parents-see-their-media-items")
permit (principal in Role::"parent", action == Action::"view", resource is MediaItem)
when { resource.tenant == principal.tenant && resource has shown_to && resource.shown_to.contains("parent") };"#,
        ),
    ]);
    let Some(w) = world_on(man).await else { return };
    let item =
        |name: &str| json!({ "kind": "video", "name": name, "url": "https://example.org/v.mp4" });
    let mut ids = vec![(
        "absent",
        w.create("manager", "media_item", item("absent")).await,
    )];
    for (name, roles) in [
        ("null", J::Null),
        ("empty", json!([])),
        ("tutor", json!(["tutor"])),
        ("learner", json!(["learner"])),
        ("all", json!(["learner", "parent", "tutor"])),
    ] {
        let mut b = item(name);
        b["roles"] = roles;
        ids.push((name, w.create("manager", "media_item", b).await));
    }
    for (who, sees) in [
        ("tutor", vec!["absent", "null", "empty", "tutor", "all"]),
        ("parent", vec!["all"]),
        ("child", vec![]),
    ] {
        let (st, j) = w
            .call("GET", "/v1/records/media_item?limit=100", who, None)
            .await;
        assert_eq!(st, StatusCode::OK, "{who}: {j}");
        let listed = j["items"].as_array().unwrap().iter();
        let listed: Vec<&str> = listed.filter_map(|r| r["name"].as_str()).collect();
        for (name, id) in &ids {
            let (st, j) = w
                .call("GET", &format!("/v1/records/media_item/{id}"), who, None)
                .await;
            let want = sees.contains(name);
            assert_eq!(
                (listed.contains(name), st == StatusCode::OK),
                (want, want),
                "A DECLARED LIST: {who} reads {name}, in the list and alone: {st} {j}"
            );
        }
    }
}

/// Another agency reads, edits and lists none of our media items.
#[tokio::test]
async fn another_agency_never_reaches_our_media() {
    let Some(w) = world().await else { return };
    let item = w
        .create(
            "manager",
            "media_item",
            json!({ "kind": "video", "name": "Ours", "url": "https://example.org/o.mp4" }),
        )
        .await;
    let path = format!("/v1/records/media_item/{item}");
    let (st, j) = w.call("GET", &path, "other", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{j}");
    let (st, j) = w
        .call(
            "PATCH",
            &path,
            "other",
            Some(json!({ "version": 1, "name": "x" })),
        )
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{j}");
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/commands/media_items/{item}/archive"),
            "other",
            Some(json!({})),
        )
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{j}");
    let (st, j) = w.call("GET", "/v1/records/media_item", "other", None).await;
    assert_eq!(
        (st, j["items"].as_array().map(Vec::len)),
        (StatusCode::OK, Some(0)),
        "{j}"
    );
}

/// The address is an https URL or a pack asset, as the core format `https_or_asset` and the `url` rule hold it on
/// every write that sets it (kd2 #8, #9; wall checklist "URLs"). Each family is refused after the positive case, on
/// create and on update: a scheme other than https (any case), user info or `@` anywhere, an IP literal, localhost
/// (with a trailing dot or as a parent name), a port, characters that would leave a CSS `url()`, whitespace, and an
/// asset path outside `[a-z0-9_./-]` (`..`, a leading `/`, a scheme or a host, uppercase, a backslash).
#[tokio::test]
async fn addresses_are_https_or_a_pack_asset() {
    let Some(w) = world().await else { return };
    let mut ok = vec![];
    for url in [
        "https://example.org/sky.jpg",
        "https://cdn.example.test/img/Sky-1.jpg?w=1200&h=800#top",
        "https://xn--caf-dma.example.test",
        "asset:backgrounds/sky-1.jpg",
        "asset:videos/intro_v2.mp4",
        "asset:logo.svg",
    ] {
        let (st, j) = w
            .call(
                "POST",
                "/v1/records/media_item",
                "manager",
                Some(json!({ "kind": "background", "name": "Good", "url": url })),
            )
            .await;
        assert_eq!(st, StatusCode::CREATED, "{url} is a good address: {j}");
        ok.push(j["id"].as_str().expect("id").to_string());
    }
    const BAD_FORMAT: &str = "field.bad_format";
    const LOCALHOST: &str = "media_item.url";
    for (family, url, code) in [
        ("scheme", "http://example.org/a.jpg", BAD_FORMAT),
        ("scheme", "javascript:alert(1)", BAD_FORMAT),
        ("scheme", "data:image/png;base64,AAAA", BAD_FORMAT),
        ("scheme", "ftp://example.org/a", BAD_FORMAT),
        ("scheme", "/static/a.jpg", BAD_FORMAT),
        ("scheme", "//evil.example.test/a.jpg", BAD_FORMAT),
        ("scheme", "HTTPS://example.org/a.jpg", BAD_FORMAT),
        ("scheme", "Https://example.org/a.jpg", BAD_FORMAT),
        (
            "at",
            "https://good.example.test@evil.example.test/",
            BAD_FORMAT,
        ),
        ("at", "https://user:pass@example.test/a.jpg", BAD_FORMAT),
        ("at", "https://example.test/a@b.jpg", BAD_FORMAT),
        (
            "at",
            "https://example.test/a.jpg?u=x@evil.example.test",
            BAD_FORMAT,
        ),
        ("ip", "https://127.0.0.1/a.jpg", BAD_FORMAT),
        ("ip", "https://10.0.0.1", BAD_FORMAT),
        ("ip", "https://[::1]/a.jpg", BAD_FORMAT),
        ("ip", "https://2130706433/a.jpg", BAD_FORMAT),
        ("ip", "https://127.0.0.0x1/", BAD_FORMAT),
        ("ip", "https://0x7f.0.0.0x1/", BAD_FORMAT),
        ("ip", "https://192.168.1.0x1/x.jpg", BAD_FORMAT),
        ("ip", "https://169.254.169.0xfe/", BAD_FORMAT),
        ("ip", "https://0.0.0.0x0/", BAD_FORMAT),
        ("localhost", "https://localhost/a.jpg", BAD_FORMAT),
        ("localhost", "https://localhost./a.jpg", BAD_FORMAT),
        ("localhost", "https://example.test./a.jpg", BAD_FORMAT),
        ("localhost", "https://app.localhost/a.jpg", LOCALHOST),
        ("localhost", "https://app.localhost", LOCALHOST),
        ("localhost", "https://LOCALHOST/a.jpg", BAD_FORMAT),
        ("port", "https://example.test:8443/a.jpg", BAD_FORMAT),
        ("css", "https://example.test/a'b.jpg", BAD_FORMAT),
        ("css", "https://example.test/a(b).jpg", BAD_FORMAT),
        ("css", "https://example.test/a\"b.jpg", BAD_FORMAT),
        ("space", " https://example.test/a.jpg", BAD_FORMAT),
        ("space", "https://example.test/a.jpg ", BAD_FORMAT),
        ("space", "https://example.test/a b.jpg", BAD_FORMAT),
        ("asset", "asset:../../x", BAD_FORMAT),
        ("asset", "asset:a/../b.jpg", BAD_FORMAT),
        ("asset", "asset:a/..", BAD_FORMAT),
        ("asset", "asset:..", BAD_FORMAT),
        ("asset", "asset://evil.example/v.mp4", BAD_FORMAT),
        ("asset", "asset:javascript:alert(1)", BAD_FORMAT),
        ("asset", "asset:/etc/passwd", BAD_FORMAT),
        ("asset", "asset:a\\b.jpg", BAD_FORMAT),
        ("asset", "asset:Sky.jpg", BAD_FORMAT),
        ("asset", "asset:a//b.jpg", BAD_FORMAT),
        ("asset", "asset:a/b.jpg/", BAD_FORMAT),
        ("asset", "asset:a@b.jpg", BAD_FORMAT),
        ("asset", "asset: a.jpg", BAD_FORMAT),
        ("asset", "ASSET:a.jpg", BAD_FORMAT),
    ] {
        let (st, j) = w
            .call(
                "POST",
                "/v1/records/media_item",
                "manager",
                Some(json!({ "kind": "background", "name": "Bad", "url": url })),
            )
            .await;
        assert_eq!(
            (st, W::code(&j)),
            (StatusCode::UNPROCESSABLE_ENTITY, Some(code)),
            "{family}: {url:?} must be refused on create: {j}"
        );
        let (st, j) = w
            .patch("manager", "media_item", &ok[0], json!({ "url": url }))
            .await;
        assert_eq!(
            (st, W::code(&j)),
            (StatusCode::UNPROCESSABLE_ENTITY, Some(code)),
            "{family}: {url:?} must be refused on update: {j}"
        );
    }
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// G97: reads stay open (every member reads every item); a page shows the items for its role by filtering on
/// `roles`: the role among them, or none set (every role). A page for parents does not list an item limited to
/// learners, whoever reads it; `roles` serves the multi-select operators.
#[tokio::test]
async fn pages_list_the_items_of_their_role() {
    let Some(w) = world().await else { return };
    let mut ids = BTreeMap::new();
    for (name, roles) in [
        ("Learners only", json!(["learner"])),
        ("Parents and tutors", json!(["parent", "tutor"])),
        ("Everyone", J::Null),
    ] {
        let id = w
            .create("manager", "media_item", json!({ "kind": "video", "name": name, "url": "https://example.org/v.mp4", "roles": roles }))
            .await;
        ids.insert(name, id);
    }
    let (st, m) = w.call("GET", "/v1/meta/media_item", "manager", None).await;
    assert_eq!(st, StatusCode::OK, "{m}");
    assert_eq!(
        m["list"]["operators"]["roles"],
        json!(["contains_any", "is_empty", "is_not_empty"]),
        "roles is filterable as a multi-select: {m}"
    );
    let page_for = |role: &str| {
        let f = json!({ "or": [
            { "field": "roles", "op": "contains_any", "values": [role] },
            { "field": "roles", "op": "is_empty" },
        ] });
        format!(
            "/v1/records/media_item?limit=100&filter={}",
            urlencode(&f.to_string())
        )
    };
    for (role, want) in [
        ("parent", vec!["Everyone", "Parents and tutors"]),
        ("learner", vec!["Everyone", "Learners only"]),
        ("coordinator", vec!["Everyone"]),
    ] {
        for who in READERS.iter().chain(["manager"].iter()) {
            let (st, j) = w.call("GET", &page_for(role), who, None).await;
            assert_eq!(st, StatusCode::OK, "{who}: {j}");
            let mut got: Vec<&str> = j["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|x| x["name"].as_str().unwrap())
                .collect();
            got.sort();
            assert_eq!(
                got, want,
                "a page for {role} read by {who} lists only the items of its role"
            );
        }
    }
    // reads stay open by design: the item limited to learners is still read directly by a parent
    let (st, j) = w
        .call(
            "GET",
            &format!("/v1/records/media_item/{}", ids["Learners only"]),
            "parent",
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
}

/// G-PCL-20: an item may say what it teaches and at which school level. Every member lists the items of one subject or
/// of one level, with their names; each takes only an item of its own kind, still offered when it is chosen.
#[tokio::test]
async fn items_are_listed_by_subject_and_level() {
    let Some(w) = world().await else { return };
    let mut list = BTreeMap::new();
    for (kind, code) in [
        ("subject", "maths"),
        ("subject", "english"),
        ("level", "year-7"),
        ("level", "year-8"),
    ] {
        let b = json!({ "kind": kind, "code": code, "label": code });
        list.insert(code, w.create("manager", "ref_item", b).await);
    }
    let item = |name: &str, more: J| {
        let mut b = json!({ "kind": "video", "name": name, "url": "https://example.org/v.mp4" });
        for (k, v) in more.as_object().unwrap() {
            b[k] = v.clone();
        }
        b
    };
    let mut ids = BTreeMap::new();
    for (name, more) in [
        (
            "Fractions",
            json!({ "subject_id": list["maths"], "level_id": list["year-7"] }),
        ),
        ("Equations", json!({ "subject_id": list["maths"] })),
        ("Year 7 welcome", json!({ "level_id": list["year-7"] })),
        ("Any", json!({})),
    ] {
        ids.insert(
            name,
            w.create("manager", "media_item", item(name, more)).await,
        );
    }
    let names = async |who: &str, q: String| {
        let path = format!("/v1/records/media_item?limit=100&{q}");
        let (st, j) = w.call("GET", &path, who, None).await;
        assert_eq!(st, StatusCode::OK, "{who} {q}: {j}");
        let rows = j["items"].as_array().unwrap().iter();
        let mut got: Vec<String> = rows
            .map(|x| x["name"].as_str().unwrap().to_string())
            .collect();
        got.sort();
        got
    };
    let (maths, year) = (&list["maths"], &list["year-7"]);
    for who in READERS.into_iter().chain(["manager"]) {
        for (q, want) in [
            (
                format!("f.subject_id={maths}"),
                vec!["Equations", "Fractions"],
            ),
            (
                format!("f.level_id={year}"),
                vec!["Fractions", "Year 7 welcome"],
            ),
            (
                format!("f.subject_id={maths}&f.level_id={year}"),
                vec!["Fractions"],
            ),
            (format!("f.subject_id={}", list["english"]), vec![]),
            (
                String::new(),
                vec!["Any", "Equations", "Fractions", "Year 7 welcome"],
            ),
        ] {
            assert_eq!(names(who, q.clone()).await, want, "{who} lists {q}");
        }
        let path = format!("/v1/records/media_item/{}", ids["Fractions"]);
        let (_, j) = w.call("GET", &path, who, None).await;
        assert_eq!(
            (&j["subject_label"], &j["level_label"]),
            (&json!("maths"), &json!("year-7")),
            "their names for {who}: {j}"
        );
    }
    // Each takes its own kind only, at create and later; an item may change its level or lose it.
    for (field, code) in [("subject_id", "year-7"), ("level_id", "maths")] {
        let more = json!({ field: list[code] });
        let b = Some(item("Wrong", more.clone()));
        let (st, j) = w.call("POST", "/v1/records/media_item", "manager", b).await;
        assert_eq!(
            st,
            StatusCode::NOT_FOUND,
            "WRONG KIND: {code} as {field}: {j}"
        );
        let (st, j) = w.patch("manager", "media_item", &ids["Any"], more).await;
        assert_eq!(
            st,
            StatusCode::NOT_FOUND,
            "WRONG KIND, later: {code} as {field}: {j}"
        );
    }
    for level in [json!(list["year-8"]), J::Null] {
        let b = json!({ "level_id": level });
        let (st, j) = w.patch("manager", "media_item", &ids["Fractions"], b).await;
        assert_eq!((st, &j["level_id"]), (StatusCode::OK, &level), "{j}");
    }
}

/// G108: `audience=me` lists the items meant for the reader, from the reader's own roles (never a role the client
/// names): `roles` empty or holding one of theirs, and with `audience_mode`, `mode` empty or that mode. Presentation
/// only: every item stays readable. An entity without `list.audience` refuses it, and so does a wrong value.
#[tokio::test]
async fn audience_me_lists_the_items_meant_for_the_reader() {
    let Some(w) = world().await else { return };
    for (name, roles, mode) in [
        ("Tutors remote", json!(["tutor"]), json!("remote")),
        ("Tutors on site", json!(["tutor"]), json!("in_person")),
        ("Parents", json!(["parent"]), J::Null),
        ("Everyone", J::Null, J::Null),
        ("Everyone remote", J::Null, json!("remote")),
    ] {
        w.create("manager", "media_item", json!({ "kind": "video", "name": name, "url": "https://example.org/v.mp4", "roles": roles, "mode": mode }))
            .await;
    }
    let names = |who: &'static str, q: &'static str| {
        let w = &w;
        async move {
            let (st, j) = w
                .call(
                    "GET",
                    &format!("/v1/records/media_item?limit=100&sort=name{q}"),
                    who,
                    None,
                )
                .await;
            assert_eq!(st, StatusCode::OK, "{who} {q}: {j}");
            j["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|x| x["name"].as_str().unwrap().to_string())
                .collect::<Vec<_>>()
        }
    };
    assert_eq!(
        names("tutor", "&audience=me").await,
        [
            "Everyone",
            "Everyone remote",
            "Tutors on site",
            "Tutors remote"
        ],
        "a tutor's audience: the tutors' items and everyone's"
    );
    assert_eq!(
        names("tutor", "&audience=me&audience_mode=remote").await,
        ["Everyone", "Everyone remote", "Tutors remote"],
        "a tutor's remote audience"
    );
    assert_eq!(
        names("parent", "&audience=me").await,
        ["Everyone", "Everyone remote", "Parents"],
        "a parent's audience"
    );
    // A role the items never name (the manager's): only everyone's.
    assert_eq!(
        names("manager", "&audience=me&audience_mode=in_person").await,
        ["Everyone"],
        "the manager's in-person audience"
    );
    // A client cannot claim another role: a role filter it adds narrows further, never widens.
    let f = urlencode(
        &json!({ "field": "roles", "op": "contains_any", "values": ["tutor"] }).to_string(),
    );
    let (st, j) = w
        .call(
            "GET",
            &format!("/v1/records/media_item?audience=me&filter={f}"),
            "parent",
            None,
        )
        .await;
    assert_eq!(
        (st, &j["items"]),
        (StatusCode::OK, &json!([])),
        "a parent reads the tutors' items as their audience: {j}"
    );
    // Without it, every item, as before.
    assert_eq!(names("parent", "").await.len(), 5, "reads stay open");
    for (q, code) in [
        (
            "/v1/records/media_item?audience=everyone",
            "field.wrong_type",
        ),
        (
            "/v1/records/media_item?audience_mode=remote",
            "field.wrong_type",
        ),
        ("/v1/records/ref_item?audience=me", "list.no_audience"),
        // A mode outside the options would answer only the items with no mode.
        (
            "/v1/records/media_item?audience=me&audience_mode=remot",
            "filter.not_an_option",
        ),
    ] {
        let (st, j) = w.call("GET", q, "tutor", None).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some(code)),
            "{q}: {j}"
        );
    }
}

/// G108: `audience_mode` on a list whose audience declares no mode is refused, as a mode without `audience` is; it
/// would otherwise be dropped without a word.
#[tokio::test]
async fn a_mode_without_an_audience_mode_is_refused() {
    let Some(w) = world_on(roles_only()).await else {
        return;
    };
    let (st, j) = w
        .call("GET", "/v1/records/media_item?audience=me", "tutor", None)
        .await;
    assert_eq!(st, StatusCode::OK, "roles alone still narrow: {j}");
    let (st, j) = w
        .call(
            "GET",
            "/v1/records/media_item?audience=me&audience_mode=remote",
            "tutor",
            None,
        )
        .await;
    assert_eq!(
        (st, j["code"].as_str(), j["params"]["field"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("field.wrong_type"),
            Some("audience_mode")
        ),
        "a mode asked of an audience without one is refused: {j}"
    );
}

/// RULE-GAP-057 (scr-console-tick): the agency reorders its media items. A manager changes `sort_order`, and every
/// list of them, read by staff or a family, follows the new order (the list's `default_sort`).
#[tokio::test]
async fn a_manager_reorders_media_items_and_every_list_follows() {
    let Some(w) = world().await else { return };
    let mut ids = Vec::new();
    for (name, at) in [("Sky", 1), ("Sea", 2), ("Hill", 3)] {
        ids.push(
            w.create("manager", "media_item", json!({ "kind": "background", "name": name, "url": format!("https://example.org/{name}.jpg"), "sort_order": at }))
                .await,
        );
    }
    let names = |j: &J| -> Vec<String> {
        j["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["name"].as_str().unwrap().to_string())
            .collect()
    };
    let (_, j) = w
        .call(
            "GET",
            "/v1/records/media_item?f.kind=background",
            "parent",
            None,
        )
        .await;
    assert_eq!(
        names(&j),
        ["Sky", "Sea", "Hill"],
        "the order first set: {j}"
    );
    // Hill to the front, Sky to the back
    for (id, at) in [(&ids[2], 0), (&ids[0], 9)] {
        let (st, j) = w
            .patch("manager", "media_item", id, json!({ "sort_order": at }))
            .await;
        assert_eq!(st, StatusCode::OK, "the manager reorders: {j}");
    }
    for who in READERS.iter().chain(["manager"].iter()) {
        let (st, j) = w
            .call("GET", "/v1/records/media_item?f.kind=background", who, None)
            .await;
        assert_eq!(
            (st, names(&j)),
            (
                StatusCode::OK,
                vec!["Hill".to_string(), "Sea".into(), "Sky".into()]
            ),
            "MEDIA: A NEW ORDER IS WHAT {who} LISTS: {j}"
        );
    }
}
