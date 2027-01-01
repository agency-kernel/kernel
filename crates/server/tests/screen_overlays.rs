//! Tenant screen overlays, level 2, over HTTP (ADR 030): what `GET /v1/screens/{entity}` answers a reader after the
//! tenant hid and reordered nodes and fields. The wall: an overlay only drops and permutes what the reader's own page
//! holds, so it never shows a field Cedar hides from them; a required field stays in its form; publish refuses
//! unknown ids, a hidden root and a hidden required field; the admin preview shows the draft.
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
    async fn tenant(&self) -> (TenantId, String, String, String) {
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
            if role == "coordinator" {
                // The admin role (`admin.roles`) is the manager: each admin holds it beside the coordinator role.
                self.db.bootstrap_admin(tenant, a, net, &scope).await;
            } else {
                self.db.bootstrap_member(tenant, a, net, role, &scope).await;
            }
            toks.push(self.s.auth.issue(tenant, a, 3600).unwrap());
        }
        let p = toks.pop().unwrap();
        let t = toks.pop().unwrap();
        let c = toks.pop().unwrap();
        (tenant, c, t, p)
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

const ADMIN: &str = "/v1/screen-overlays";

fn codes(d: &J) -> Vec<String> {
    let all = d["errors"]
        .as_array()
        .cloned()
        .unwrap_or_else(|| vec![d.clone()]);
    let mut v: Vec<String> = all
        .iter()
        .map(|r| r["code"].as_str().unwrap_or("").to_string())
        .collect();
    v.sort();
    v
}

/// Saves `nodes` (and `menu`) as the draft at `version` and publishes it; the publish's answer.
async fn publish(w: &W, admin: &str, version: i64, nodes: J, menu: J) -> (u16, J) {
    let draft = json!({ "format": "screen-overlays/1", "nodes": nodes, "menu": menu });
    let (st, d) = w
        .call(
            "PUT",
            &format!("{ADMIN}/draft"),
            admin,
            Some(json!({ "version": version, "draft": draft })),
        )
        .await;
    assert_eq!(st, 200, "save: {d}");
    w.call(
        "POST",
        &format!("{ADMIN}/publish"),
        admin,
        Some(json!({ "version": version + 1, "reason": "test" })),
    )
    .await
}

fn find<'a>(n: &'a J, id: &str) -> Option<&'a J> {
    if n["id"] == id {
        return Some(n);
    }
    n["children"].as_array()?.iter().find_map(|c| find(c, id))
}

fn names(n: &J) -> Vec<String> {
    n["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap().to_string())
        .collect()
}

fn kids(n: &J) -> Vec<String> {
    n["children"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["id"].as_str().unwrap().to_string())
        .collect()
}

async fn learners(w: &W, tok: &str, query: &str) -> J {
    let (st, d) = w
        .call(
            "GET",
            &format!("/v1/screens/learner?route=route.learners{query}"),
            tok,
            None,
        )
        .await;
    assert_eq!(st, 200, "{d}");
    d["root"].clone()
}

#[tokio::test]
async fn an_overlay_never_shows_a_field_cedar_hides_and_only_drops_and_reorders() {
    let Some(w) = world().await else { return };
    let (_, admin, tutor, _) = w.tenant().await;
    // Before any overlay: the pack's page, the internal fields (email, birth date, notes) out for a tutor.
    let root = learners(&w, &tutor, "").await;
    assert_eq!(
        names(find(&root, "detail").unwrap()),
        ["first_name", "last_name", "level", "mode"],
        "a tutor's page without the internal fields Cedar never lets them read"
    );
    let nodes = json!([
        { "page": "page.learners", "node": "root", "child_order": ["list", "detail"] },
        { "page": "page.learners", "node": "detail", "hide_fields": ["level"], "field_order": ["notes", "email", "first_name"] },
        { "page": "page.learners", "node": "list", "hide_fields": ["group_id"], "field_order": ["status"] },
        { "page": "page.learners", "node": "filters", "hidden": true },
    ]);
    let (st, d) = publish(&w, &admin, 0, nodes, json!({})).await;
    assert_eq!(st, 200, "{d}");
    let root = learners(&w, &tutor, "&locale=fr").await;
    assert_eq!(
        names(find(&root, "detail").unwrap()),
        ["first_name", "last_name", "mode"],
        "a tutor's screen shows no field Cedar hides from them, whatever the overlay lists"
    );
    assert_eq!(
        names(find(&root, "list").unwrap()),
        ["status", "last_name", "first_name", "level", "mode"],
        "hidden columns out, the ordered ones first, the rest in the pack's order"
    );
    assert_eq!(
        kids(&root),
        ["list", "detail"],
        "the hidden node is gone, the others in the tenant's order"
    );
    assert_eq!(
        find(&root, "list").unwrap()["fields"][0]["label"],
        json!("Statut"),
        "{root}"
    );
    // The coordinator may read the internal fields: the same overlay orders them first.
    let root = learners(&w, &admin, "").await;
    assert_eq!(
        names(find(&root, "detail").unwrap()),
        [
            "notes",
            "email",
            "first_name",
            "last_name",
            "mode",
            "birth_date"
        ]
    );
    // The pack's own targeted overlays still apply first: on phones the detail is hidden, the order holds.
    let root = learners(&w, &tutor, "&platform=mobile").await;
    assert_eq!(kids(&root), ["list"]);
    assert_eq!(
        names(find(&root, "list").unwrap()),
        ["status", "last_name", "first_name"]
    );
}

#[tokio::test]
async fn publish_refuses_unknown_ids_a_hidden_root_and_a_hidden_required_field() {
    let Some(w) = world().await else { return };
    let (_, admin, _, _) = w.tenant().await;
    let nodes = json!([
        { "page": "page.sessions", "node": "move_form", "hide_fields": ["starts_at"] },
        { "page": "page.sessions", "node": "root", "hidden": true },
        { "page": "page.sessions", "node": "list", "hide_fields": ["no_such_field"], "child_order": ["x"] },
        { "page": "page.sessions", "node": "list" },
        { "page": "page.nowhere", "node": "list" },
        { "page": "page.sessions", "node": "nowhere" },
    ]);
    let (st, d) = publish(&w, &admin, 0, nodes, json!({ "order": ["route.nowhere"] })).await;
    assert_eq!(st, 422, "{d}");
    assert_eq!(
        codes(&d),
        [
            "ui.overlay.format",
            "ui.overlay.required_hidden",
            "ui.overlay.root_hidden",
            "ui.overlay.unknown_id",
            "ui.overlay.unknown_id",
            "ui.overlay.unknown_id",
            "ui.overlay.unknown_id",
            "ui.overlay.unknown_id",
        ],
        "every refusal of the draft at once: {d}"
    );
    let req = d["errors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["code"] == "ui.overlay.required_hidden")
        .unwrap();
    assert_eq!(
        req["params"],
        json!({ "page": "page.sessions", "node": "move_form", "field": "starts_at" })
    );
    // Hiding a whole form, and an optional field of a form, are allowed.
    let ok = json!([{ "page": "page.sessions", "node": "cancel_form", "hidden": true }]);
    let (st, d) = publish(
        &w,
        &admin,
        1,
        ok,
        json!({ "order": ["route.sessions"], "hidden": ["route.reports"] }),
    )
    .await;
    assert_eq!(st, 200, "{d}");
    let menu: Vec<&J> = d["menu"].as_array().unwrap().iter().collect();
    assert_eq!(
        menu[0],
        &json!({ "route": "route.sessions", "hidden": false }),
        "{d}"
    );
    assert!(
        menu.contains(&&json!({ "route": "route.reports", "hidden": true })),
        "{d}"
    );
}

/// A field a command requires (here hand_in's `requires_when`: the ratings and the summary of a remote session) is
/// kept like a create's required field: the element list marks it required and publish refuses to hide it from a form,
/// else a section written there could never be handed in. An optional field of the same form can still be hidden.
#[tokio::test]
async fn a_field_a_command_requires_stays_in_its_form() {
    let Some(w) = world().await else { return };
    let (_, admin, _, _) = w.tenant().await;
    let (st, d) = w
        .call(
            "GET",
            &format!("{ADMIN}/route.reports?platform=web&locale=en"),
            &admin,
            None,
        )
        .await;
    assert_eq!(st, 200, "{d}");
    let form = find(&d["elements"], "write_form").unwrap();
    let required = |name: &str| {
        form["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["name"] == name)
            .unwrap()["required"]
            .clone()
    };
    assert_eq!(
        (
            required("rating_overall"),
            required("summary"),
            required("cross_curricular")
        ),
        (json!(true), json!(true), json!(false)),
        "a command's required field reads as required: {form}"
    );
    let nodes = json!([{ "page": "page.reports", "node": "write_form", "hide_fields": ["rating_overall", "summary"] }]);
    let (st, d) = publish(&w, &admin, 0, nodes, json!({})).await;
    assert_eq!(st, 422, "{d}");
    assert_eq!(
        codes(&d),
        ["ui.overlay.required_hidden", "ui.overlay.required_hidden"],
        "{d}"
    );
    let ok = json!([{ "page": "page.reports", "node": "write_form", "hide_fields": ["cross_curricular"] }]);
    let (st, d) = publish(&w, &admin, 1, ok, json!({})).await;
    assert_eq!(st, 200, "an optional field can still be hidden: {d}");
}

/// Each field of the element list says where its choices come from, as the pack declares it (ADR 035), and a field
/// typed freely says none: the console's Forms tab reads it from here.
#[tokio::test]
async fn each_field_of_the_elements_says_where_its_choices_come_from() {
    let Some(w) = world().await else { return };
    let (_, admin, _, _) = w.tenant().await;
    let (st, d) = w
        .call(
            "GET",
            &format!("{ADMIN}/route.learners?platform=web&locale=en"),
            &admin,
            None,
        )
        .await;
    assert_eq!(st, 200, "{d}");
    let list = find(&d["elements"], "list").unwrap();
    let source = |name: &str| {
        list["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["name"] == name)
            .unwrap()["source"]
            .clone()
    };
    assert_eq!(
        (
            &source("group_id")["kind"],
            &source("group_id")["of"],
            &source("last_name")
        ),
        (&json!("records"), &json!(["cohort"]), &J::Null),
        "elements: a field's source is served beside it: {list}"
    );
}

/// A hide of a kept field stored before the pack made it kept (written here straight into the row, as publish refuses
/// it) is ignored wherever a form is built: the reader's built screen, `/live` the apps apply, and the admin preview.
#[tokio::test]
async fn a_stored_hide_of_a_kept_field_is_ignored_by_every_reader() {
    let Some(w) = world().await else { return };
    let (tenant, admin, tutor, _) = w.tenant().await;
    let nodes = json!([{ "page": "page.reports", "node": "write_form", "hide_fields": ["rating_overall", "cross_curricular"] }]);
    let draft = json!({ "format": "screen-overlays/1", "nodes": nodes });
    let (st, d) = w
        .call(
            "PUT",
            &format!("{ADMIN}/draft"),
            &admin,
            Some(json!({ "version": 0, "draft": draft })),
        )
        .await;
    assert_eq!(st, 200, "{d}");
    w.db.exec(&format!(
        "UPDATE ui_overlays SET live = draft WHERE tenant_id = '{}'",
        tenant.0
    ))
    .await;
    let form = |root: &J| names(find(root, "write_form").unwrap());
    let (st, d) = w
        .call(
            "GET",
            "/v1/screens/report_section?route=route.reports",
            &tutor,
            None,
        )
        .await;
    assert_eq!(st, 200, "{d}");
    let built = form(&d["root"]);
    assert!(
        built.contains(&"rating_overall".into()) && !built.contains(&"cross_curricular".into()),
        "built screen: {built:?}"
    );
    let (st, d) = w
        .call("GET", "/v1/screens/report_section/live", &tutor, None)
        .await;
    assert_eq!(st, 200, "{d}");
    let entry = d["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["node"] == "write_form")
        .unwrap();
    assert_eq!(
        entry["hide_fields"],
        json!(["cross_curricular"]),
        "live: a kept field is never hidden from a form: {d}"
    );
    let (st, d) = w
        .call(
            "GET",
            &format!("{ADMIN}/route.reports?roles=tutor&platform=web"),
            &admin,
            None,
        )
        .await;
    assert_eq!(st, 200, "{d}");
    let preview = form(&d["preview"]);
    assert!(
        preview.contains(&"rating_overall".into()),
        "preview keeps it: {preview:?}"
    );
}

#[tokio::test]
async fn the_admin_preview_applies_the_draft_for_a_chosen_role_and_platform() {
    let Some(w) = world().await else { return };
    let (_, admin, tutor, _) = w.tenant().await;
    let draft = json!({ "format": "screen-overlays/1", "nodes": [{ "page": "page.learners", "node": "list", "hide_fields": ["mode"] }] });
    let (st, _) = w
        .call(
            "PUT",
            &format!("{ADMIN}/draft"),
            &admin,
            Some(json!({ "version": 0, "draft": draft })),
        )
        .await;
    assert_eq!(st, 200);
    let (st, d) = w
        .call(
            "GET",
            &format!("{ADMIN}/route.learners?roles=tutor&platform=web"),
            &admin,
            None,
        )
        .await;
    assert_eq!(st, 200, "{d}");
    assert_eq!(
        names(find(&d["preview"], "list").unwrap()),
        ["last_name", "first_name", "level", "status", "group_id"]
    );
    let detail = find(&d["preview"], "detail").unwrap();
    assert_eq!(
        detail["fields"][4],
        json!({ "name": "email", "label": "Email", "internal": true }),
        "{detail}"
    );
    let list = find(&d["elements"], "list").unwrap();
    assert_eq!(list["draft"]["hide_fields"], json!(["mode"]), "{list}");
    assert_eq!(list["fields"][0]["key"], json!("field.learner.last_name"));
    // The draft is not what readers get.
    let root = learners(&w, &tutor, "").await;
    assert!(names(find(&root, "list").unwrap()).contains(&"mode".to_string()));
    // Bad targets and queries are refused; a route of another entity is not found; a parent may not view learners.
    let (st, d) = w
        .call(
            "GET",
            &format!("{ADMIN}/route.learners?platform=watch"),
            &admin,
            None,
        )
        .await;
    assert_eq!(
        (st, codes(&d)),
        (422, vec!["config.unknown_target".to_string()]),
        "{d}"
    );
    for (q, want) in [
        (
            "/v1/screens/learner?route=route.learners&platform=watch",
            422,
        ),
        (
            "/v1/screens/learner?route=route.learners&audience=manager",
            422,
        ),
        ("/v1/screens/learner", 422),
        ("/v1/screens/learner?route=route.sessions", 404),
        ("/v1/screens/learner?route=route.nowhere", 404),
    ] {
        let (st, d) = w.call("GET", q, &tutor, None).await;
        assert_eq!(st, want, "{q}: {d}");
    }
}

#[tokio::test]
async fn a_tenant_overlay_stays_in_its_tenant() {
    let Some(w) = world().await else { return };
    let (_, a_admin, _, _) = w.tenant().await;
    let (_, _, b_tutor, b_parent) = w.tenant().await;
    let nodes = json!([{ "page": "page.learners", "node": "list", "hide_fields": ["level"] }]);
    let (st, d) = publish(&w, &a_admin, 0, nodes, json!({})).await;
    assert_eq!(st, 200, "{d}");
    let root = learners(&w, &b_tutor, "").await;
    assert!(
        names(find(&root, "list").unwrap()).contains(&"level".to_string()),
        "A's overlay reached B: {root}"
    );
    let (st, d) = w
        .call(
            "GET",
            "/v1/screens/learner?route=route.learners",
            &b_parent,
            None,
        )
        .await;
    assert_eq!(st, 403, "{d}");
}

/// ADR 030 review: the admin preview shows a screen's shape for another role set, never data. A learner of the
/// tenant exists; none of its values is in the preview or the elements, whatever role is previewed.
#[tokio::test]
async fn the_admin_preview_carries_no_record_value() {
    let Some(w) = world().await else { return };
    let (tenant, admin, _, _) = w.tenant().await;
    let marker = "zq-preview-marker";
    w.db.exec(&format!(
        "INSERT INTO learners (tenant_id, id, site_id, first_name, last_name, level, email, notes, status) \
         VALUES ('{}', '{}', '{}', '{marker}-first', '{marker}-last', 'high', '{marker}@example.test', '{marker}', 'active')",
        tenant.0,
        Uuid::new_v4(),
        Uuid::new_v4()
    ))
    .await;
    for roles in ["coordinator", "tutor", "parent"] {
        let (st, d) = w
            .call(
                "GET",
                &format!("{ADMIN}/route.learners?roles={roles}&platform=web"),
                &admin,
                None,
            )
            .await;
        assert_eq!(st, 200, "{d}");
        assert!(
            !d.to_string().contains(marker),
            "the preview for {roles} holds a record value: {d}"
        );
    }
}

/// A tenant's change for some readers only (ADR 030 decision 2): by role, platform and programme.
#[tokio::test]
async fn a_change_for_a_target_reaches_only_its_readers_and_still_only_narrows() {
    let Some(w) = world().await else { return };
    let (_, admin, tutor, _) = w.tenant().await;
    let entry = |who: J, set: J| {
        let mut e = json!({ "page": "page.learners", "node": "detail", "applies_when": who });
        e.as_object_mut()
            .unwrap()
            .extend(set.as_object().unwrap().clone());
        e
    };
    let nodes = json!([
        { "page": "page.learners", "node": "detail", "hide_fields": ["level"] },
        entry(json!({ "audience": "tutor" }), json!({ "hide_fields": ["mode"], "field_order": ["notes", "last_name"] })),
        entry(json!({ "audience": "tutor", "programme": "mentoring" }), json!({ "hidden": true })),
    ]);
    let (st, d) = publish(&w, &admin, 0, nodes.clone(), json!({})).await;
    assert_eq!(st, 200, "{d}");
    assert_eq!(d["live"]["nodes"], nodes, "the entries are kept as written");
    let detail =
        async |tok: &str, query: &str| find(&learners(&w, tok, query).await, "detail").map(names);
    let all = |f: &[&str]| Some(f.iter().map(|x| x.to_string()).collect::<Vec<_>>());
    let office = detail(&admin, "").await;
    assert!(
        office
            .as_ref()
            .is_some_and(|f| f.contains(&"mode".into()) && !f.contains(&"level".into())),
        "TARGET ROLE: a tutor's entry reached another role: {office:?}"
    );
    assert_eq!(
        detail(&tutor, "").await,
        all(&["last_name", "first_name", "level"]),
        "TARGET NARROW: a tutor's entry replaces the general one and shows nothing Cedar hides"
    );
    assert_eq!(detail(&tutor, "&programme=mentoring").await, None);
    assert!(detail(&admin, "&programme=mentoring").await.is_some());
    // The role is the reader's own: a request cannot name one.
    let (st, _) = w
        .call(
            "GET",
            "/v1/screens/learner?route=route.learners&audience=parent",
            &tutor,
            None,
        )
        .await;
    assert_eq!(st, 422);

    // The apps get the same answer from the live changes, never whom an entry is for nor one for others.
    let live = async |tok: &str, query: &str| {
        let path = format!("/v1/screens/learner/live{query}");
        w.call("GET", &path, tok, None).await
    };
    let mentoring = "?programme=mentoring";
    let (st, d) = live(&admin, mentoring).await;
    assert_eq!(st, 200, "{d}");
    assert_eq!(
        d["nodes"],
        json!([nodes[0]]),
        "TARGET LIVE: an app is given an entry for another role"
    );
    let own = |more: J| {
        let mut e = json!({ "page": "page.learners", "node": "detail", "hide_fields": ["mode"], "field_order": ["last_name"] });
        let more = more.as_object().unwrap().clone();
        e.as_object_mut().unwrap().extend(more);
        json!([e])
    };
    assert_eq!(live(&tutor, "").await.1["nodes"], own(json!({})));
    let (_, d) = live(&tutor, mentoring).await;
    assert_eq!(d["nodes"], own(json!({ "hidden": true })));
    assert_eq!(live(&tutor, "?audience=parent").await.0, 422);
    assert_eq!(live(&tutor, "?programme=nothing").await.0, 422);

    // The console: the preview of a chosen role, and each entry of a node.
    let (_, d) = w
        .call(
            "GET",
            &format!("{ADMIN}/route.learners?roles=tutor"),
            &admin,
            None,
        )
        .await;
    assert!(
        !names(find(&d["preview"], "detail").unwrap()).contains(&"mode".into()),
        "TARGET PREVIEW: the preview of a role shows its entry"
    );
    let e = find(&d["elements"], "detail").unwrap();
    assert_eq!(e["draft"], nodes[0]);
    assert_eq!(e["targeted"], json!([nodes[1], nodes[2]]));
}

#[tokio::test]
async fn publish_refuses_an_unknown_or_ambiguous_target() {
    let Some(w) = world().await else { return };
    let (_, admin, ..) = w.tenant().await;
    let on = |who: J, hide: J| json!({ "page": "page.learners", "node": "detail", "applies_when": who, "hide_fields": hide });
    let mut version = 0;
    for (nodes, code, path) in [
        (
            json!([on(json!({ "audience": "pilot" }), json!([]))]),
            "ui.overlay.unknown_id",
            json!("nodes.0.applies_when"),
        ),
        (
            json!([on(json!({ "org_unit": "north" }), json!([]))]),
            "ui.overlay.unknown_id",
            json!("nodes.0.applies_when"),
        ),
        (
            json!([
                on(json!({ "audience": "tutor" }), json!([])),
                on(json!({ "audience": "tutor" }), json!([]))
            ]),
            "ui.overlay.format",
            json!("nodes.1"),
        ),
        (
            json!([
                on(json!({ "audience": "tutor" }), json!(["level"])),
                on(json!({ "platform": "mobile" }), json!(["mode"]))
            ]),
            "ui.overlay.ambiguous",
            J::Null,
        ),
    ] {
        let (st, d) = publish(&w, &admin, version, nodes, json!({})).await;
        version += 1;
        assert_eq!(
            (st, codes(&d)),
            (422, vec![code.to_string()]),
            "TARGET CHECK: {code} {path}: {d}"
        );
        assert_eq!(d["params"]["path"], path, "{d}");
    }
    // The same pair with an entry for both conditions is settled.
    let nodes = json!([
        on(json!({ "audience": "tutor" }), json!(["level"])),
        on(json!({ "platform": "mobile" }), json!(["mode"])),
        on(
            json!({ "audience": "tutor", "platform": "mobile" }),
            json!(["level", "mode"])
        ),
    ]);
    let (st, d) = publish(&w, &admin, version, nodes, json!({})).await;
    assert_eq!(st, 200, "{d}");
    // A target that is no dimension is no document at all.
    let bad = json!({ "format": "screen-overlays/1", "nodes": [on(json!({ "colour": "red" }), json!([]))] });
    let body = json!({ "version": version + 2, "draft": bad });
    let (st, d) = w
        .call("PUT", &format!("{ADMIN}/draft"), &admin, Some(body))
        .await;
    assert_eq!(
        (st, codes(&d)),
        (422, vec!["ui.overlay.format".to_string()])
    );
}
