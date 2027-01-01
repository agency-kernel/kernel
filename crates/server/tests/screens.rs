//! `/v1/screen-overlays` over HTTP (ADR 030): tenant label overrides per language, saved as a draft, checked and
//! published with a reason, then read by `/v1/meta`; the refusals (422 gathered, 409 stale, 403), and probes generated
//! from the `bo-screens` block of `routes.yaml`: every route there is refused to a role without its action, and
//! another tenant's admin only ever reaches its own documents.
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
        let (t, c, tu, p, _) = self.tenant_with_admin().await;
        (t, c, tu, p)
    }

    /// As `tenant`, with the coordinator's actor as well (to change the tenant's settings).
    async fn tenant_with_admin(&self) -> (TenantId, String, String, String, ActorId) {
        let tenant = TenantId(Uuid::new_v4());
        self.db.add_tenant(tenant, true).await;
        let net = Uuid::new_v4();
        self.db
            .add_org_named(tenant, &[(net, None, "Network")])
            .await;
        let mut toks = vec![];
        let mut actors = vec![];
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
            actors.push(a);
            toks.push(self.s.auth.issue(tenant, a, 3600).unwrap());
        }
        let p = toks.pop().unwrap();
        let t = toks.pop().unwrap();
        let c = toks.pop().unwrap();
        (tenant, c, t, p, actors[0])
    }
}

async fn world() -> Option<W> {
    world_on(manifest::tutoring()).await
}

/// The tutoring pack whose sessions page also shows `parent_id` ("Joint session") in its detail: a field label that
/// holds a declared term on a page the screens payload serves.
fn with_joint_session() -> &'static manifest::Manifest {
    let page = "packs/tutoring/ui/pages/sessions.yaml";
    let (from, to) = (
        "fields: [title, starts_at, ends_at,",
        "fields: [title, parent_id, starts_at, ends_at,",
    );
    let files: Vec<(&str, &str)> = manifest::tutoring_sources()
        .files
        .iter()
        .map(|(p, t)| {
            if *p != page {
                return (*p, *t);
            }
            assert!(t.contains(from), "{page} has no {from:?}");
            let patched: &'static str = Box::leak(t.replacen(from, to, 1).into_boxed_str());
            (*p, patched)
        })
        .collect();
    let m = manifest::Manifest::from_sources(&manifest::Sources { files }).expect("patched pack");
    Box::leak(Box::new(m))
}

async fn world_on(man: &'static manifest::Manifest) -> Option<W> {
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
    Some(W { db, s })
}

const PATH: &str = "/v1/screen-overlays";

fn draft(labels: J) -> J {
    json!({ "format": "screen-overlays/1", "labels": labels })
}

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

/// The label `/v1/meta/learner` answers for a field in `locale`.
async fn meta_label(w: &W, tok: &str, field: &str, locale: &str) -> J {
    meta_in(w, tok, "learner", field, locale).await
}

/// The English label `/v1/meta/{entity}` answers for a field.
async fn meta_of(w: &W, tok: &str, entity: &str, field: &str) -> J {
    meta_in(w, tok, entity, field, "en").await
}

async fn meta_in(w: &W, tok: &str, entity: &str, field: &str, locale: &str) -> J {
    let (st, d) = w
        .call(
            "GET",
            &format!("/v1/meta/{entity}?locale={locale}"),
            tok,
            None,
        )
        .await;
    assert_eq!(st, 200, "{d}");
    d["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == field)
        .unwrap()["label"]
        .clone()
}

#[tokio::test]
async fn a_published_override_is_what_meta_answers_and_a_draft_is_not() {
    let Some(w) = world().await else { return };
    let (_, admin, tutor, _) = w.tenant().await;
    let (st, d) = w.call("GET", PATH, &admin, None).await;
    assert_eq!((st, &d["version"]), (200, &json!(0)), "{d}");
    assert!(
        d["screens"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["route"] == "route.learners" && s["entity"] == "learner"),
        "{d}"
    );
    // The console names a screen in each language by its entity's label, never by its id.
    let learners = d["screens"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["route"] == "route.learners")
        .unwrap();
    assert_eq!(
        learners["names"],
        json!({ "en": "Learner", "fr": "Élève" }),
        "a screen's name is its entity's label, per language"
    );
    let body = json!({ "version": 0, "draft": draft(json!({ "fr": { "field.learner.first_name": "Prénom de l'élève" } })) });
    let (st, d) = w
        .call("PUT", &format!("{PATH}/draft"), &admin, Some(body))
        .await;
    assert_eq!((st, &d["version"]), (200, &json!(1)), "{d}");
    assert!(
        d["screens"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["route"] == "route.learners" && s["draft_changed"] == true),
        "{d}"
    );
    // A draft is the admin's only: the screens still read the pack's text.
    assert_eq!(
        meta_label(&w, &tutor, "first_name", "fr").await,
        json!("Prénom")
    );
    // The screen's texts: the pack's per language and the draft's override.
    let (st, d) = w
        .call("GET", &format!("{PATH}/route.learners"), &admin, None)
        .await;
    assert_eq!(st, 200, "{d}");
    let t = d["texts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["key"] == "field.learner.first_name")
        .unwrap();
    assert_eq!(
        t["pack"],
        json!({ "en": "First name", "fr": "Prénom" }),
        "{t}"
    );
    assert_eq!(
        (&t["draft"], &t["live"]),
        (&json!({ "fr": "Prénom de l'élève" }), &json!({})),
        "{t}"
    );
    // Publish needs a reason, then the override is what every reader gets in French, and only in French.
    let (st, d) = w
        .call(
            "POST",
            &format!("{PATH}/publish"),
            &admin,
            Some(json!({ "version": 1, "reason": " " })),
        )
        .await;
    assert_eq!(
        (st, codes(&d)),
        (422, vec!["field.missing".to_string()]),
        "{d}"
    );
    let (st, d) = w
        .call(
            "POST",
            &format!("{PATH}/publish"),
            &admin,
            Some(json!({ "version": 1, "reason": "school wording" })),
        )
        .await;
    assert_eq!((st, &d["version"]), (200, &json!(2)), "{d}");
    assert_eq!(
        meta_label(&w, &tutor, "first_name", "fr").await,
        json!("Prénom de l'élève")
    );
    assert_eq!(
        meta_label(&w, &tutor, "first_name", "fr-CA").await,
        json!("Prénom de l'élève")
    );
    assert_eq!(
        meta_label(&w, &tutor, "first_name", "en").await,
        json!("First name")
    );
    assert_eq!(
        meta_label(&w, &tutor, "last_name", "fr").await,
        json!("Nom")
    );
    // Reset to pack: the entry removed from the draft, published again.
    let (st, _) = w
        .call(
            "PUT",
            &format!("{PATH}/draft"),
            &admin,
            Some(json!({ "version": 2, "draft": draft(json!({})) })),
        )
        .await;
    assert_eq!(st, 200);
    let (st, d) = w
        .call(
            "POST",
            &format!("{PATH}/publish"),
            &admin,
            Some(json!({ "version": 3, "reason": "back to the pack" })),
        )
        .await;
    assert_eq!(st, 200, "{d}");
    assert_eq!(
        meta_label(&w, &tutor, "first_name", "fr").await,
        json!("Prénom")
    );
}

#[tokio::test]
async fn publish_refuses_every_bad_label_at_once_and_a_stale_version() {
    let Some(w) = world().await else { return };
    let (_, admin, _, _) = w.tenant().await;
    let long = "x".repeat(kernel::ui_overlays::OverlayLimits::declared().label_chars + 1);
    let bad = draft(json!({
        "fr": { "no.such.key": "x", "reason.record.stale": "x", "field.learner.first_name": long, "field.learner.last_name": "" },
        "en": { "entity.learner": "a\nb" },
        "xx": { "entity.learner": "Pupil" },
    }));
    let (st, d) = w
        .call(
            "PUT",
            &format!("{PATH}/draft"),
            &admin,
            Some(json!({ "version": 0, "draft": bad })),
        )
        .await;
    assert_eq!(st, 200, "a draft may hold what publish refuses: {d}");
    let (st, d) = w
        .call(
            "POST",
            &format!("{PATH}/publish"),
            &admin,
            Some(json!({ "version": 1, "reason": "try" })),
        )
        .await;
    assert_eq!(st, 422, "{d}");
    let mut want = vec!["ui.overlay.label_length"; 3];
    want.extend(["ui.overlay.unknown_label"; 3]);
    assert_eq!(codes(&d), want, "{d}");
    // Nothing was published.
    let (_, d) = w.call("GET", PATH, &admin, None).await;
    assert_eq!(
        (&d["version"], &d["live"]["labels"]),
        (&json!(1), &json!({})),
        "{d}"
    );
    // A stale version, an unknown member, a wrong format, and a draft over the size limit are refused at save.
    let (st, d) = w
        .call(
            "PUT",
            &format!("{PATH}/draft"),
            &admin,
            Some(json!({ "version": 0, "draft": draft(json!({})) })),
        )
        .await;
    assert_eq!(
        (st, codes(&d)),
        (409, vec!["record.stale".to_string()]),
        "{d}"
    );
    for (bad, code) in [
        (
            json!({ "format": "screen-overlays/1", "pages": [] }),
            "ui.overlay.format",
        ),
        (
            json!({ "format": "screen-overlays/9" }),
            "ui.overlay.format",
        ),
        (
            draft(
                json!({ "fr": { "field.learner.first_name": "x".repeat(kernel::ui_overlays::OverlayLimits::declared().bytes) } }),
            ),
            "ui.overlay.too_large",
        ),
    ] {
        let (st, d) = w
            .call(
                "PUT",
                &format!("{PATH}/draft"),
                &admin,
                Some(json!({ "version": 1, "draft": bad })),
            )
            .await;
        assert_eq!((st, codes(&d)), (422, vec![code.to_string()]), "{d}");
    }
    let (st, d) = w
        .call(
            "PUT",
            &format!("{PATH}/draft"),
            &admin,
            Some(json!({ "version": 1, "draft": draft(json!({})), "live": {} })),
        )
        .await;
    assert_eq!(
        (st, codes(&d)),
        (422, vec!["field.unknown".to_string()]),
        "{d}"
    );
}

#[tokio::test]
async fn every_screens_route_is_refused_without_its_action_and_stays_in_its_tenant() {
    let Some(w) = world().await else { return };
    let (a, a_admin, a_tutor, a_parent) = w.tenant().await;
    let (_, b_admin, _, _) = w.tenant().await;
    let body =
        json!({ "version": 0, "draft": draft(json!({ "fr": { "entity.learner": "Apprenant" } })) });
    let (st, _) = w
        .call("PUT", &format!("{PATH}/draft"), &a_admin, Some(body))
        .await;
    assert_eq!(st, 200);
    let (st, _) = w
        .call(
            "POST",
            &format!("{PATH}/publish"),
            &a_admin,
            Some(json!({ "version": 1, "reason": "r" })),
        )
        .await;
    assert_eq!(st, 200);
    let reg: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(include_str!("../routes.yaml")).unwrap();
    let routes: Vec<_> = reg["kernel"]
        .as_sequence()
        .unwrap()
        .iter()
        .filter(|r| r["path"].as_str().unwrap().starts_with(PATH))
        .collect();
    assert_eq!(routes.len(), 4);
    for r in routes {
        let method = r["method"].as_str().unwrap();
        let path = r["path"]
            .as_str()
            .unwrap()
            .replace("{route}", "route.learners");
        let body =
            (!r["probe_body"].is_null()).then(|| serde_json::to_value(&r["probe_body"]).unwrap());
        for tok in [&a_parent, &a_tutor] {
            let (st, d) = w.call(method, &path, tok, body.clone()).await;
            assert_eq!(
                st, 403,
                "a role without the route's action is refused: {method} {path}: {d}"
            );
        }
        // B's admin reaches B's own documents only.
        let (st, d) = w.call(method, &path, &b_admin, body.clone()).await;
        assert!(
            [200, 409, 422].contains(&st),
            "{method} {path} as B: {st} {d}"
        );
        if method == "GET" {
            assert!(
                !d.to_string().contains("Apprenant"),
                "A's override read from B: {d}"
            );
        }
    }
    // A is as its admin left it; B's texts are the pack's.
    let (_, d) = w.call("GET", PATH, &a_admin, None).await;
    assert_eq!(
        (&d["version"], &d["live"]["labels"]["fr"]["entity.learner"]),
        (&json!(2), &json!("Apprenant")),
        "{d}"
    );
    assert_eq!(w.db.count(a, "ui_overlays").await, 1);
    let (_, d) = w
        .call("GET", "/v1/meta/learner?locale=fr", &b_admin, None)
        .await;
    assert_eq!(d["label"], json!("Élève"), "{d}");
}

/// ADR 030 review: an override is plain text and per tenant. Markup and placeholder syntax come back exactly as
/// written (no renderer evaluates them), and another tenant still reads the pack's text.
#[tokio::test]
async fn an_override_is_literal_text_and_stays_in_its_tenant() {
    let Some(w) = world().await else { return };
    let (_, admin_a, tutor_a, _) = w.tenant().await;
    let (_, _, tutor_b, _) = w.tenant().await;
    let text = "<b>Prénom</b> {name}";
    let body = json!({ "version": 0, "draft": draft(json!({ "fr": { "field.learner.first_name": text } })) });
    let (st, d) = w
        .call("PUT", &format!("{PATH}/draft"), &admin_a, Some(body))
        .await;
    assert_eq!(st, 200, "{d}");
    let (st, d) = w
        .call(
            "POST",
            &format!("{PATH}/publish"),
            &admin_a,
            Some(json!({ "version": 1, "reason": "wording" })),
        )
        .await;
    assert_eq!(st, 200, "{d}");
    assert_eq!(
        meta_label(&w, &tutor_a, "first_name", "fr").await,
        json!(text),
        "the override is shown literally, markup and braces included"
    );
    let (st, d) = w
        .call("GET", &format!("{PATH}/route.learners"), &admin_a, None)
        .await;
    assert_eq!(st, 200, "{d}");
    let t = d["texts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["key"] == "field.learner.first_name")
        .unwrap();
    assert_eq!(t["live"], json!({ "fr": text }), "{t}");
    assert_eq!(
        meta_label(&w, &tutor_b, "first_name", "fr").await,
        json!("Prénom"),
        "another tenant reads the pack's text"
    );
}

/// rev4 MUST 1: the overlay holds for every org unit, so only a tenant-wide admin changes it. A coordinator of one
/// site holds the admin role but not tenant-wide: refused on save and publish, nothing written.
#[tokio::test]
async fn a_site_coordinator_cannot_save_or_publish_the_tenant_overlay() {
    let Some(w) = world().await else { return };
    let tenant = TenantId(Uuid::new_v4());
    w.db.add_tenant(tenant, true).await;
    let (net, site) = (Uuid::new_v4(), Uuid::new_v4());
    w.db.add_org_named(tenant, &[(net, None, "Network"), (site, Some(net), "Site")])
        .await;
    let (n, c) = (ActorId(Uuid::new_v4()), ActorId(Uuid::new_v4()));
    // Both hold the admin role (`admin.roles`: manager) beside the coordinator role.
    w.db.bootstrap_admin(tenant, n, net, &[net]).await;
    w.db.bootstrap_admin(tenant, c, site, &[site]).await;
    let net_admin = w.s.auth.issue(tenant, n, 3600).unwrap();
    let site_admin = w.s.auth.issue(tenant, c, 3600).unwrap();
    let body =
        json!({ "version": 0, "draft": draft(json!({ "fr": { "entity.learner": "Apprenant" } })) });
    let (st, d) = w
        .call("PUT", &format!("{PATH}/draft"), &site_admin, Some(body))
        .await;
    assert_eq!(
        (st, codes(&d)),
        (403, vec!["access.not_admin".to_string()]),
        "a site coordinator may not change the tenant's overlay: {d}"
    );
    let (st, d) = w
        .call(
            "POST",
            &format!("{PATH}/publish"),
            &site_admin,
            Some(json!({ "version": 0, "reason": "r" })),
        )
        .await;
    assert_eq!(
        (st, codes(&d)),
        (403, vec!["access.not_admin".to_string()]),
        "a site coordinator may not change the tenant's overlay: {d}"
    );
    let (st, d) = w.call("GET", PATH, &net_admin, None).await;
    assert_eq!(
        (st, &d["version"]),
        (200, &json!(0)),
        "nothing written: {d}"
    );
}

/// Saves `doc` as the draft at `version` and publishes it; the version after.
async fn publish_doc(w: &W, admin: &str, version: i64, doc: J) -> i64 {
    let body = json!({ "version": version, "draft": doc });
    let (st, d) = w
        .call("PUT", &format!("{PATH}/draft"), admin, Some(body))
        .await;
    assert_eq!(st, 200, "{d}");
    let v = d["version"].as_i64().unwrap();
    let pubbed = json!({ "version": v, "reason": "glossary" });
    let (st, d) = w
        .call("POST", &format!("{PATH}/publish"), admin, Some(pubbed))
        .await;
    assert_eq!(st, 200, "{d}");
    d["version"].as_i64().unwrap()
}

/// The screens payload of the sessions route, as text.
async fn sessions_screen(w: &W, tok: &str) -> String {
    let (st, d) = w
        .call(
            "GET",
            "/v1/screens/occurrence?route=route.sessions",
            tok,
            None,
        )
        .await;
    assert_eq!(st, 200, "{d}");
    d.to_string()
}

#[tokio::test]
async fn a_glossary_word_replaces_whole_words_on_its_surfaces_and_an_override_wins() {
    let Some(w) = world_on(with_joint_session()).await else {
        return;
    };
    let (_, admin, tutor, _) = w.tenant().await;
    let (_, other_admin, _, _) = w.tenant().await;
    // The pack's declared terms are listed with their words and a few texts that hold them.
    let (st, d) = w.call("GET", PATH, &admin, None).await;
    assert_eq!(st, 200, "{d}");
    let session = d["terms"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == "session")
        .unwrap()
        .clone();
    assert_eq!(
        session["words"]["fr"],
        json!({ "one": "séance", "other": "séances" }),
        "{session}"
    );
    assert!(
        !session["samples"].as_array().unwrap().is_empty(),
        "{session}"
    );
    let glossary = |uses: J| {
        json!({ "format": "screen-overlays/1", "terms": { "session": { "uses": uses,
            "words": { "en": { "one": "lesson", "other": "lessons" } } } } })
    };
    let v = publish_doc(&w, &admin, 0, glossary(json!(["back_office"]))).await;
    assert_eq!(
        meta_of(&w, &tutor, "occurrence", "parent_id").await,
        json!("Joint lesson")
    );
    assert_eq!(
        meta_of(&w, &other_admin, "occurrence", "parent_id").await,
        json!("Joint session"),
        "another tenant reads the pack's word"
    );
    assert!(
        !sessions_screen(&w, &tutor).await.contains("lesson"),
        "the app surface is not in uses"
    );
    let v = publish_doc(&w, &admin, v, glossary(json!(["back_office", "app"]))).await;
    let app = sessions_screen(&w, &tutor).await;
    assert!(
        app.contains("\"Joint lesson\""),
        "the app surface now reads the glossary: {app}"
    );
    let mut doc = glossary(json!(["back_office", "app"]));
    doc["labels"] = json!({ "en": { "field.occurrence.parent": "Linked session" } });
    publish_doc(&w, &admin, v, doc).await;
    assert!(
        sessions_screen(&w, &tutor)
            .await
            .contains("\"Linked session\""),
        "a per-screen override wins as written"
    );
    assert_eq!(
        meta_of(&w, &tutor, "occurrence", "parent_id").await,
        json!("Linked session"),
        "a per-screen override wins as written"
    );
    // A term the pack does not declare is refused at publish.
    let (_, d) = w.call("GET", PATH, &admin, None).await;
    let v = d["version"].as_i64().unwrap();
    let bad = json!({ "format": "screen-overlays/1", "terms": { "wizard": { "uses": ["app"], "words": { "en": { "one": "w", "other": "ws" } } } } });
    let (st, _) = w
        .call(
            "PUT",
            &format!("{PATH}/draft"),
            &admin,
            Some(json!({ "version": v, "draft": bad })),
        )
        .await;
    assert_eq!(st, 200);
    let (st, d) = w
        .call(
            "POST",
            &format!("{PATH}/publish"),
            &admin,
            Some(json!({ "version": v + 1, "reason": "x" })),
        )
        .await;
    assert_eq!(
        (st, codes(&d)),
        (422, vec!["ui.overlay.unknown_term".to_string()]),
        "a term the pack does not declare is refused: {d}"
    );
}

/// k-overlay-in-apps (ADR 030 decision 11): `GET /v1/screens/{entity}/live` answers the live changes an app applies:
/// the node entries of the entity's pages, the changed texts in the reader's language and the menu by page. A field
/// the caller can never read is in no entry and none of its texts; the menu is the same for every entity and names
/// only the caller's own routes; a caller without `view` gets the answer of an unknown entity; a draft is not
/// answered; another tenant gets nothing of A's.
#[tokio::test]
async fn the_live_changes_an_app_applies_are_the_published_ones_without_internal_fields() {
    let Some(w) = world().await else { return };
    let (a, a_admin, a_tutor, a_parent, a_coord) = w.tenant_with_admin().await;
    let (_, b_admin, _, _) = w.tenant().await;
    let doc = json!({
        "format": "screen-overlays/1",
        "labels": { "fr": { "entity.learner": "Apprenant", "field.learner.notes": "Notes secretes" } },
        "nodes": [
            { "page": "page.learners", "node": "detail", "hide_fields": ["email"], "field_order": ["notes", "first_name"] },
            { "page": "page.learners", "node": "list", "hide_fields": ["mode"] },
        ],
        "menu": { "hidden": ["route.reports", "route.learners"], "order": ["route.learners", "route.sessions"] },
    });
    let v = publish_doc(&w, &a_admin, 0, doc).await;
    // a later draft is not what the apps get
    let later =
        json!({ "version": v, "draft": draft(json!({ "fr": { "entity.learner": "Brouillon" } })) });
    let (st, _) = w
        .call("PUT", &format!("{PATH}/draft"), &a_admin, Some(later))
        .await;
    assert_eq!(st, 200);
    let get = |entity: &'static str, tok: String| {
        let w = &w;
        async move {
            w.call(
                "GET",
                &format!("/v1/screens/{entity}/live?locale=fr"),
                &tok,
                None,
            )
            .await
        }
    };
    let live = |tok: String| async move {
        let (st, d) = get("learner", tok).await;
        assert_eq!(st, 200, "{d}");
        d
    };
    let staff = live(a_admin.clone()).await;
    assert_eq!(
        staff["labels"]["entity.learner"],
        json!("Apprenant"),
        "LIVE TEXT, NOT THE DRAFT: {staff}"
    );
    assert_eq!(
        staff["labels"]["field.learner.notes"],
        json!("Notes secretes")
    );
    assert_eq!(
        staff["menu"]["order"],
        json!(["page.learners", "page.sessions"]),
        "{staff}"
    );
    assert_eq!(
        staff["menu"]["hidden"],
        json!(["page.reports", "page.learners"]),
        "the menu by page: {staff}"
    );
    let detail = |d: &J| {
        d["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["node"] == "detail")
            .cloned()
            .unwrap()
    };
    assert_eq!(
        detail(&staff)["field_order"],
        json!(["notes", "first_name"]),
        "{staff}"
    );
    assert_eq!(detail(&staff)["hide_fields"], json!(["email"]));
    // a tutor never reads the learner's internal fields: no entry names them, no text of theirs is answered
    let tutor = live(a_tutor.clone()).await;
    assert_eq!(
        detail(&tutor)["field_order"],
        json!(["first_name"]),
        "LIVE NAMES NO INTERNAL FIELD: {tutor}"
    );
    assert_eq!(detail(&tutor).get("hide_fields"), None, "{tutor}");
    assert_eq!(tutor["nodes"].as_array().unwrap().len(), 2);
    assert!(
        !tutor.to_string().contains("Notes secretes"),
        "LIVE NAMES NO INTERNAL TEXT: {tutor}"
    );
    // the menu is the same whichever entity is asked, and names only the caller's own routes
    let (st, sess) = get("occurrence", a_admin.clone()).await;
    assert_eq!((st, &sess["menu"]), (200, &staff["menu"]), "{sess}");
    // without view on the entity: the answer of an unknown entity
    let (st, d) = get("learner", a_parent.clone()).await;
    let (ust, u) = get("no_such_entity", a_parent).await;
    assert_eq!(
        (st, &d["code"]),
        (ust, &u["code"]),
        "LIVE NO VIEW IS UNKNOWN: {d} / {u}"
    );
    assert_eq!(ust, 422);
    // a route the caller cannot open is not named: with the roster module off, the learners route is nobody's
    let ctx = kernel_api::RequestCtx::user(a, a_coord);
    let on = json!(["scheduling", "matching", "reporting"]);
    w.s.kernel
        .set_tenant_setting(&ctx, "modules.enabled", on)
        .await
        .expect("roster off");
    let (st, p) = get("occurrence", a_tutor.clone()).await;
    assert_eq!(st, 200, "{p}");
    assert_eq!(
        p["menu"]["hidden"],
        json!(["page.reports"]),
        "LIVE MENU ONLY THE CALLER'S ROUTES: {p}"
    );
    assert_eq!(
        p["menu"]["order"],
        json!(["page.sessions"]),
        "LIVE MENU ORDER ONLY THE CALLER'S ROUTES: {p}"
    );
    // another tenant gets its own (empty) changes
    let b = live(b_admin).await;
    assert!(
        !b.to_string().contains("Apprenant") && b["nodes"].as_array().unwrap().is_empty(),
        "A's changes read from B: {b}"
    );
}
