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
use kernel_api::{ActorId, Clock, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

/// `coord`, `tutor`, `parent` and `child` are at the site, the manager on the network; `other` manages another agency.
/// `admin` manages the whole network (the pack's admin role), so sets the agency's settings.
const PEOPLE: [&str; 7] = [
    "manager", "coord", "tutor", "parent", "child", "admin", "other",
];
/// Every member who may read but not write.
const READERS: [&str; 4] = ["coord", "tutor", "parent", "child"];
/// Who reads them and keeps none.
const MEMBERS: [&str; 3] = ["tutor", "parent", "child"];

struct W {
    s: Shared,
    db: TestDb,
    /// `admin`, calling the kernel itself.
    admin: RequestCtx,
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
        ("admin", net, "manager", vec![net, site]),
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
    let admin = RequestCtx::user(tenant, ActorId(id["admin"]));
    Some(W { s, db, admin, tok })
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
/// The first bytes of a PNG, then the size and colour the upload check reads.
fn png() -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0".to_vec();
    b.extend([0u8; 64]);
    b
}

impl W {
    /// A raw call on the item's picture.
    async fn picture(&self, method: &str, id: &str, who: &str, bytes: Vec<u8>) -> (StatusCode, J) {
        let req = Request::builder()
            .method(method)
            .uri(format!("/v1/files/media_item/{id}/picture?name=sky.png"))
            .header("authorization", format!("Bearer {}", self.tok[who]))
            .body(Body::from(bytes))
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    async fn post(&self, who: &str, body: J) -> (StatusCode, J) {
        self.call("POST", "/v1/records/media_item", who, Some(body))
            .await
    }

    async fn command(&self, id: &str, name: &str) -> (StatusCode, J) {
        let path = format!("/v1/commands/media_items/{id}/{name}");
        self.call("POST", &path, "manager", Some(json!({}))).await
    }

    /// The names of `kind` in the list's own order.
    async fn names(&self, kind: &str) -> Vec<String> {
        let path = format!("/v1/records/media_item?f.kind={kind}");
        let (st, j) = self.call("GET", &path, "tutor", None).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let items = j["items"].as_array().unwrap();
        (items.iter())
            .map(|i| i["name"].as_str().unwrap().to_string())
            .collect()
    }

    async fn order_of(&self, id: &str) -> i64 {
        let path = format!("/v1/records/media_item/{id}");
        let (_, j) = self.call("GET", &path, "manager", None).await;
        j["sort_order"].as_i64().unwrap()
    }
}

/// A background takes an uploaded picture in place of an address: managers put it, every member of the agency reads
/// it, another agency reaches nothing. A video has an address and no picture.
#[tokio::test]
async fn a_background_takes_an_uploaded_picture() {
    let Some(w) = world().await else { return };
    let bg = w
        .create(
            "manager",
            "media_item",
            json!({ "kind": "background", "name": "Sky" }),
        )
        .await;
    let (st, j) = w.picture("PUT", &bg, "manager", png()).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    for who in READERS.iter().chain(["manager"].iter()) {
        let (st, _) = w.picture("GET", &bg, who, vec![]).await;
        assert_eq!(st, StatusCode::OK, "{who} reads the picture");
    }
    // Who keeps the item keeps its picture: the coordinators too.
    let (st, j) = w.picture("PUT", &bg, "coord", png()).await;
    assert_eq!(st, StatusCode::OK, "A COORDINATOR'S PICTURE: {j}");
    for who in MEMBERS {
        for method in ["PUT", "DELETE"] {
            let (st, j) = w.picture(method, &bg, who, png()).await;
            assert_eq!(
                (st, W::code(&j)),
                (StatusCode::FORBIDDEN, Some("access.forbidden")),
                "picture: {who} {method}: {j}"
            );
        }
    }
    for method in ["GET", "PUT", "DELETE"] {
        let (st, j) = w.picture(method, &bg, "other", png()).await;
        assert_eq!(
            st,
            StatusCode::NOT_FOUND,
            "picture: another agency {method}: {j}"
        );
    }
    let (st, j) = w
        .picture(
            "PUT",
            &bg,
            "manager",
            b"<svg onload=\"alert(1)\"></svg>".to_vec(),
        )
        .await;
    assert_eq!(
        st,
        StatusCode::UNPROCESSABLE_ENTITY,
        "picture: a script in place of a picture: {j}"
    );
    // One or the other, whichever comes second.
    let url = json!({ "url": "https://example.org/sky.jpg" });
    let (st, j) = w.patch("manager", "media_item", &bg, url.clone()).await;
    assert_eq!(
        (st, W::code(&j)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("media_item.one_picture")
        ),
        "an address beside a picture: {j}"
    );
    let (st, j) = w.picture("DELETE", &bg, "manager", vec![]).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{j}");
    let (st, j) = w.patch("manager", "media_item", &bg, url).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = w.picture("PUT", &bg, "manager", png()).await;
    assert_eq!(
        (st, W::code(&j)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("media_item.one_picture")
        ),
        "a picture beside an address: {j}"
    );
    // A video: an address on create and after, never a picture.
    let (st, j) = w
        .post("manager", json!({ "kind": "video", "name": "Welcome" }))
        .await;
    assert_eq!(
        (st, W::code(&j)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("media_item.video_address")
        ),
        "a video with no address: {j}"
    );
    let video = w
        .create(
            "manager",
            "media_item",
            json!({ "kind": "video", "name": "Welcome", "url": "https://example.org/w.mp4" }),
        )
        .await;
    let (st, j) = w.picture("PUT", &video, "manager", png()).await;
    let codes = j.to_string();
    assert!(
        st == StatusCode::UNPROCESSABLE_ENTITY && codes.contains("media_item.picture_background"),
        "a picture on a video: {st} {j}"
    );
}

/// An item no one gave a place goes after the others of its kind, archived ones included; editing two orders changes
/// the list.
#[tokio::test]
async fn a_new_item_goes_last_and_the_order_can_be_changed() {
    let Some(w) = world().await else { return };
    let bg = |name: &str| json!({ "kind": "background", "name": name });
    let a = w.create("manager", "media_item", bg("A")).await;
    let mut far = bg("Far");
    far["sort_order"] = json!(7);
    let far = w.create("manager", "media_item", far).await;
    // The video before it is no neighbour, and another agency's items are not counted.
    w.create("manager", "media_item", json!({ "kind": "video", "name": "V", "url": "https://example.org/v.mp4", "sort_order": 50 }))
        .await;
    let mut theirs = bg("Theirs");
    theirs["sort_order"] = json!(90);
    w.create("other", "media_item", theirs).await;
    let b = w.create("manager", "media_item", bg("B")).await;
    assert_eq!(
        w.order_of(&b).await,
        8,
        "B goes after the last background of its agency"
    );
    // An archived item keeps its place, so it comes back where it was.
    assert_eq!(w.command(&b, "archive").await.0, StatusCode::OK);
    let c = w.create("manager", "media_item", bg("C")).await;
    assert_eq!(w.order_of(&c).await, 9, "C goes after the archived B");
    assert_eq!(w.command(&b, "reactivate").await.0, StatusCode::OK);
    assert_eq!(
        w.names("background").await,
        ["A", "Far", "B", "C"],
        "listed by place"
    );
    // Two orders swapped, the list follows.
    let (first, last) = (w.order_of(&a).await, w.order_of(&c).await);
    for (id, n) in [(&a, last), (&c, first)] {
        let (st, j) = w
            .patch("manager", "media_item", id, json!({ "sort_order": n }))
            .await;
        assert_eq!(st, StatusCode::OK, "{j}");
    }
    assert_eq!(
        w.names("background").await,
        ["C", "Far", "B", "A"],
        "the list follows two orders swapped"
    );
    // Of several creates at once, each has a place of its own.
    let video = || json!({ "kind": "video", "name": "V", "url": "https://example.org/v.mp4" });
    let (x, y, z) = tokio::join!(
        w.post("manager", video()),
        w.post("manager", video()),
        w.post("manager", video()),
    );
    let mut places = vec![];
    for (st, j) in [&x, &y, &z] {
        assert_eq!(*st, StatusCode::CREATED, "{j}");
        places.push(w.order_of(j["id"].as_str().unwrap()).await);
    }
    places.sort();
    assert_eq!(places, [51, 52, 53], "at once: a place each");
    // At the end of the numbers a create still finds a place.
    let (st, j) = w
        .patch(
            "manager",
            "media_item",
            &far,
            json!({ "sort_order": 100000 }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let d = w.create("manager", "media_item", bg("D")).await;
    assert_eq!(w.order_of(&d).await, 100_000);
}

/// An agency keeps so many backgrounds in use: archived ones, videos and other agencies' do not count, a change of one
/// already there stays free, and of several creates at once no more than the number stay.
#[tokio::test]
async fn an_agency_keeps_so_many_backgrounds_in_use() {
    let Some(w) = world().await else { return };
    let bg = |name: String| json!({ "kind": "background", "name": name });
    let mut ids = vec![];
    for n in 0..20 {
        let id = w.create("manager", "media_item", bg(format!("B{n}"))).await;
        ids.push(id);
    }
    let full = (
        StatusCode::CONFLICT,
        Some("media_item.too_many_backgrounds"),
        Some(20),
    );
    let of = |(st, j): &(StatusCode, J)| {
        (
            *st,
            j["code"].as_str().map(str::to_string),
            j["params"]["max"].as_i64(),
        )
    };
    let full = (full.0, full.1.map(str::to_string), full.2);
    let over = w.post("manager", bg("Over".into())).await;
    assert_eq!(of(&over), full, "one background too many: {over:?}");
    // One archived leaves one place.
    assert_eq!(w.command(&ids[1], "archive").await.0, StatusCode::OK);
    // Another create has taken the last place and has not committed yet: this one waits for it, then has no room.
    // Without the lock it counts the nineteen others, long before the other commits. (With an order given, so that nothing but the
    // count makes it wait.)
    let t = w.admin.tenant.0;
    let held =
        w.db.hold(&format!(
            "SELECT pg_advisory_xact_lock(hashtextextended('{t}/placed/media_items', 0)); \
             INSERT INTO media_items (tenant_id, id, kind, name, status) \
             VALUES ('{t}', gen_random_uuid(), 'background', 'Last', 'active')"
        ))
        .await;
    let ours = json!({ "kind": "background", "name": "Ours", "sort_order": 1 });
    let (ours, ()) = tokio::join!(w.post("manager", ours), async {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        held.release().await;
    });
    assert_eq!(
        ours.0,
        StatusCode::CONFLICT,
        "at once: one place left: {ours:?}"
    );
    w.create(
        "manager",
        "media_item",
        json!({ "kind": "video", "name": "V", "url": "https://example.org/v.mp4" }),
    )
    .await;
    w.create("other", "media_item", bg("Theirs".into())).await;
    // The agency lowers its own number: nothing goes, and what is there stays free to change.
    let set = |n: i64| {
        let key = "media.backgrounds_max";
        w.s.kernel.set_tenant_setting(&w.admin, key, json!(n))
    };
    set(5).await.expect("the agency lowers it");
    assert_eq!(
        w.names("background").await.len(),
        21,
        "one of them archived"
    );
    let (st, j) = w
        .patch(
            "manager",
            "media_item",
            &ids[0],
            json!({ "name": "Renamed" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "a full list stays free to change: {j}");
    set(20).await.expect("and puts it back");
    // One archived does not come back once the place is taken.
    assert_eq!(w.command(&ids[0], "archive").await.0, StatusCode::OK);
    w.create("manager", "media_item", bg("In its place".into()))
        .await;
    let back = w.command(&ids[0], "reactivate").await;
    assert_eq!(of(&back), full, "one brought back too many: {back:?}");
}

/// k-media-catalogue-fields: a quiz is a media item without an address, with the two shares that pass it and win its
/// trophy; its questions are records of their own, each with a right answer among those given. Every member of the
/// agency reads them, managers write them, another agency finds nothing.
#[tokio::test]
async fn a_quiz_and_its_questions() {
    let Some(w) = world().await else { return };
    let refused = async |method: &str, path: &str, body: J, want: &str, why: &str| {
        let (st, j) = w.call(method, path, "manager", Some(body)).await;
        assert_eq!(
            (st, W::code(&j)),
            (StatusCode::UNPROCESSABLE_ENTITY, Some(want)),
            "{why}: {j}"
        );
    };
    let items = "/v1/records/media_item";
    let shares =
        json!({ "kind": "quiz", "name": "Fractions", "pass_percent": 60, "trophy_percent": 60 });
    let quiz = w.create("manager", "media_item", shares).await;
    let verbs = w
        .create(
            "manager",
            "media_item",
            json!({ "kind": "quiz", "name": "Verbs" }),
        )
        .await;
    let url = "https://example.org/x.mp4";
    let video = json!({ "kind": "video", "name": "V", "url": url });
    let video = w.create("manager", "media_item", video).await;
    for (body, want, why) in [
        (
            json!({ "kind": "video", "name": "X" }),
            "media_item.video_address",
            "A VIDEO without its address",
        ),
        (
            json!({ "kind": "quiz", "name": "X", "url": url }),
            "media_item.not_for_kind",
            "A QUIZ with an address",
        ),
        (
            json!({ "kind": "video", "name": "X", "url": url, "pass_percent": 50 }),
            "media_item.not_for_kind",
            "A VIDEO with a share",
        ),
        (
            json!({ "kind": "quiz", "name": "X", "pass_percent": 80, "trophy_percent": 50 }),
            "media_item.trophy_below_pass",
            "TROPHY below pass",
        ),
        (
            json!({ "kind": "quiz", "name": "X", "pass_percent": 101 }),
            "field.too_large",
            "OVER a hundred",
        ),
    ] {
        refused("POST", items, body, want, why).await;
    }
    // Later too.
    for (id, body, want, why) in [
        (
            &video,
            json!({ "url": null }),
            "media_item.video_address",
            "ADDRESS taken away",
        ),
        (
            &quiz,
            json!({ "url": url }),
            "media_item.not_for_kind",
            "ADDRESS given to a quiz",
        ),
        (
            &quiz,
            json!({ "trophy_percent": 59 }),
            "media_item.trophy_below_pass",
            "TROPHY lowered",
        ),
    ] {
        let (st, j) = w.patch("manager", "media_item", id, body).await;
        assert_eq!(
            (st, W::code(&j)),
            (StatusCode::UNPROCESSABLE_ENTITY, Some(want)),
            "{why}: {j}"
        );
    }

    let questions = "/v1/records/quiz_question";
    let asked = |extra: J| {
        let mut q = json!({ "quiz_id": quiz, "question": "Half of 6?", "answer_1": "2", "answer_2": "3", "right_answer": 2 });
        q.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        q
    };
    let first = json!({ "answer_3": "4", "right_answer": 3, "sort_order": 2 });
    let first = w.create("manager", "quiz_question", asked(first)).await;
    let second = json!({ "sort_order": 1, "explanation": "3 + 3" });
    let second = w.create("manager", "quiz_question", asked(second)).await;
    for (extra, want, why) in [
        (
            json!({ "right_answer": 4 }),
            "quiz_question.right_answer",
            "RIGHT ANSWER not given",
        ),
        (
            json!({ "answer_2": "  " }),
            "quiz_question.right_answer",
            "RIGHT ANSWER left blank",
        ),
        (
            json!({ "right_answer": 7 }),
            "field.too_large",
            "A SEVENTH answer",
        ),
    ] {
        refused("POST", questions, asked(extra), want, why).await;
    }
    // A video has no questions.
    let (st, j) = w
        .call(
            "POST",
            questions,
            "manager",
            Some(asked(json!({ "quiz_id": video }))),
        )
        .await;
    assert!(st.is_client_error(), "A QUESTION of a video: {j}");
    for (body, want, why) in [
        (
            json!({ "answer_3": null }),
            "quiz_question.right_answer",
            "RIGHT ANSWER taken away",
        ),
        (
            json!({ "answer_3": " " }),
            "quiz_question.right_answer",
            "RIGHT ANSWER blanked",
        ),
        (
            json!({ "quiz_id": verbs }),
            "field.not_updatable",
            "A QUESTION moved to another quiz",
        ),
    ] {
        let (st, j) = w.patch("manager", "quiz_question", &first, body).await;
        assert_eq!(
            (st, W::code(&j)),
            (StatusCode::UNPROCESSABLE_ENTITY, Some(want)),
            "{why}: {j}"
        );
    }

    let list = format!("{questions}?f.quiz_id={quiz}&f.status=active");
    for who in READERS {
        let (st, j) = w.call("GET", &list, who, None).await;
        let rows = j["items"].as_array().unwrap();
        let ids: Vec<&str> = rows.iter().map(|r| r["id"].as_str().unwrap()).collect();
        assert_eq!(
            (st, ids),
            (StatusCode::OK, vec![&*second, &*first]),
            "{who}: {j}"
        );
        assert_eq!(
            rows[0]["right_answer"],
            json!(2),
            "scored on their device: {j}"
        );
        assert_eq!(rows[0]["quiz_label"], json!("Fractions"), "{j}");
        let (st, j) = w.call("POST", questions, who, Some(asked(json!({})))).await;
        assert_eq!(st, StatusCode::FORBIDDEN, "QUESTION: {who} create: {j}");
        let (st, j) = w
            .patch(who, "quiz_question", &first, json!({ "question": "Mine" }))
            .await;
        assert_eq!(st, StatusCode::FORBIDDEN, "QUESTION: {who} edit: {j}");
    }
    // An agency may give its coordinators the questions too, and nobody else.
    let give = |role: &str, action: &str| -> kernel::policy_overlay::Grant {
        let g = json!({ "effect": "permit", "role": role, "action": action, "entity": "QuizQuestion", "reach": "all" });
        serde_json::from_value(g).unwrap()
    };
    let theirs = ["edit", "create"].map(|a| give("coordinator", a));
    let publish = async |g: &[kernel::policy_overlay::Grant]| {
        w.s.kernel
            .publish_overlay(&w.admin, g, "quizzes")
            .await
            .map_err(|e| e.to_string())
    };
    if let Err(e) = publish(&theirs).await {
        panic!("AN AGENCY GIVES ITS COORDINATORS THE QUESTIONS: {e}");
    }
    let third = w
        .create("coord", "quiz_question", asked(json!({ "sort_order": 3 })))
        .await;
    let (st, j) = w
        .patch(
            "coord",
            "quiz_question",
            &third,
            json!({ "question": "Half of six?" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    for who in MEMBERS {
        let (st, j) = w.call("POST", questions, who, Some(asked(json!({})))).await;
        assert_eq!(st, StatusCode::FORBIDDEN, "GIVEN to {who} as well: {j}");
    }
    for role in ["tutor", "parent", "learner"] {
        let r = publish(&[give(role, "edit")]).await;
        assert!(r.is_err(), "GIVEN AWAY to a {role}");
    }
    // Taken back, they are the managers' alone again.
    publish(&[]).await.unwrap();
    let (st, j) = w
        .call("POST", questions, "coord", Some(asked(json!({}))))
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "TAKEN BACK: {j}");
    let path = format!("/v1/commands/quiz_questions/{third}/archive");
    let (st, j) = w.call("POST", &path, "manager", Some(json!({}))).await;
    assert_eq!(st, StatusCode::OK, "{j}");

    let (st, j) = w.call("GET", questions, "other", None).await;
    assert_eq!(
        (st, &j["items"]),
        (StatusCode::OK, &json!([])),
        "ANOTHER AGENCY: {j}"
    );
    let one = format!("{questions}/{first}");
    let (st, _) = w.call("GET", &one, "other", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "ANOTHER AGENCY, by its id");

    for (command, to) in [("archive", "archived"), ("reactivate", "active")] {
        let path = format!("/v1/commands/quiz_questions/{first}/{command}");
        for who in READERS {
            let (st, j) = w.call("POST", &path, who, Some(json!({}))).await;
            assert_eq!(st, StatusCode::FORBIDDEN, "QUESTION: {who} {command}: {j}");
        }
        let (st, j) = w.call("POST", &path, "manager", Some(json!({}))).await;
        assert_eq!(
            (st, j["record"]["status"].as_str()),
            (StatusCode::OK, Some(to)),
            "{j}"
        );
        if to == "archived" {
            let (_, j) = w.call("GET", &list, "tutor", None).await;
            assert_eq!(j["items"].as_array().unwrap().len(), 1, "{j}");
            let (st, _) = w
                .patch(
                    "manager",
                    "quiz_question",
                    &first,
                    json!({ "question": "Again?" }),
                )
                .await;
            assert!(st.is_client_error(), "QUESTION archived is read-only: {st}");
        }
    }
}
