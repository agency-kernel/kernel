//! `GET /v1/help` over HTTP (bo-help-content, ADR 030 decision 12): the published link and phone and the caller's own
//! audience texts, the tenant's published wording applied. A draft never shows, another audience's text never
//! reaches a caller, a bad link or phone is refused, a system cause has no help, and one tenant's help stays its own.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Cause, Clock, PortError, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, app};
use tower::ServiceExt;

struct W {
    db: TestDb,
    s: Arc<AppState>,
}

/// A tenant's people: the coordinator (the pack's admin role), a tutor and a parent, with their tokens.
struct T {
    id: TenantId,
    admin: String,
    tutor: String,
    parent: String,
    tutor_actor: ActorId,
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

    async fn tenant(&self) -> T {
        let id = TenantId(Uuid::new_v4());
        self.db.add_tenant(id, true).await;
        let net = Uuid::new_v4();
        self.db.add_org_named(id, &[(net, None, "Network")]).await;
        let mut toks = vec![];
        let mut actors = vec![];
        for (role, scope) in [
            ("coordinator", vec![net]),
            ("tutor", vec![]),
            ("parent", vec![]),
        ] {
            let a = ActorId(Uuid::new_v4());
            if role == "coordinator" {
                // The admin role (`admin.roles`) is the manager: the admin holds it beside the coordinator role.
                self.db.bootstrap_admin(id, a, net, &scope).await;
            } else {
                self.db.bootstrap_member(id, a, net, role, &scope).await;
            }
            actors.push(a);
            toks.push(self.s.auth.issue(id, a, 3600).unwrap());
        }
        T {
            id,
            admin: toks[0].clone(),
            tutor: toks[1].clone(),
            parent: toks[2].clone(),
            tutor_actor: actors[1],
        }
    }

    async fn help(&self, tok: &str, locale: &str) -> J {
        let (st, d) = self
            .call("GET", &format!("/v1/help?locale={locale}"), tok, None)
            .await;
        assert_eq!(st, 200, "{d}");
        d
    }
}

async fn world() -> Option<W> {
    let man = manifest::tutoring();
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

fn code(d: &J) -> Vec<String> {
    let all = d["errors"]
        .as_array()
        .cloned()
        .unwrap_or_else(|| vec![d.clone()]);
    all.iter()
        .map(|r| r["code"].as_str().unwrap_or("").to_string())
        .collect()
}

/// Saves `labels` as the screen overlay draft and publishes it.
async fn publish_labels(w: &W, admin: &str, labels: J) {
    let draft =
        json!({ "version": 0, "draft": { "format": "screen-overlays/1", "labels": labels } });
    let (st, d) = w
        .call("PUT", "/v1/screen-overlays/draft", admin, Some(draft))
        .await;
    assert_eq!(st, 200, "{d}");
    let pubbed = json!({ "version": d["version"], "reason": "help wording" });
    let (st, d) = w
        .call("POST", "/v1/screen-overlays/publish", admin, Some(pubbed))
        .await;
    assert_eq!(st, 200, "{d}");
}

#[tokio::test]
async fn each_person_reads_the_published_help_of_their_own_audience_only() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let m = manifest::tutoring();
    // Nothing set: no link, no phone; each person their own audience's pack text.
    let d = w.help(&t.tutor, "en").await;
    assert_eq!((&d["link"], &d["phone"]), (&json!(""), &json!("")), "{d}");
    let tutor_en = m.label_in("help.text.tutor", Some("en")).unwrap();
    assert_eq!(
        d["texts"],
        json!({ "tutor": tutor_en }),
        "a tutor reads the tutor text only: {d}"
    );
    let d = w.help(&t.parent, "fr").await;
    let parent_fr = m.label_in("help.text.parent", Some("fr")).unwrap();
    assert_eq!(
        d["texts"],
        json!({ "parent": parent_fr }),
        "a parent reads the parent text only, in French: {d}"
    );
    assert_ne!(
        parent_fr,
        m.label_in("help.text.parent", Some("en")).unwrap()
    );

    // The settings: published at once, read by everyone.
    let values = json!({ "help.link": "https://help.example.test/agency", "help.phone": "+33 1 23 45 67 89" });
    let (st, d) = w
        .call(
            "PATCH",
            "/v1/settings",
            &t.admin,
            Some(json!({ "version": 0, "values": values })),
        )
        .await;
    assert_eq!(st, 200, "{d}");
    let d = w.help(&t.parent, "en").await;
    assert_eq!(d["link"], json!("https://help.example.test/agency"), "{d}");
    assert_eq!(d["phone"], json!("+33 1 23 45 67 89"), "{d}");

    // A drafted change does not show before it is published.
    let draft = json!({ "base_version": 1, "changes": { "help.phone": "+33 9 99 99 99 99" } });
    let (st, d) = w
        .call("PUT", "/v1/settings/draft", &t.admin, Some(draft))
        .await;
    assert_eq!(st, 200, "{d}");
    let d = w.help(&t.tutor, "en").await;
    assert_eq!(
        d["phone"],
        json!("+33 1 23 45 67 89"),
        "a draft never shows: {d}"
    );
    let pubbed = json!({ "reason": "new help line" });
    let (st, d) = w
        .call("POST", "/v1/settings/draft/publish", &t.admin, Some(pubbed))
        .await;
    assert_eq!(st, 200, "{d}");
    assert_eq!(
        w.help(&t.tutor, "en").await["phone"],
        json!("+33 9 99 99 99 99")
    );

    // PERM-0349: a group on the remote mode with a number of its own; every other mode, and the page, stay common.
    let draft = json!({ "base_version": 2, "changes": {
        "group:distance": { "label": "Remote", "when": { "mode": ["remote"] } },
        "group:distance:help.phone": "+33 5 55 55 55 55",
    } });
    let (st, d) = w
        .call("PUT", "/v1/settings/draft", &t.admin, Some(draft))
        .await;
    assert_eq!(st, 200, "{d}");
    let pubbed = json!({ "reason": "a line for remote work" });
    let (st, d) = w
        .call("POST", "/v1/settings/draft/publish", &t.admin, Some(pubbed))
        .await;
    assert_eq!(st, 200, "{d}");
    let d = w.help(&t.tutor, "en&mode=remote").await;
    assert_eq!(
        d["phone"],
        json!("+33 5 55 55 55 55"),
        "HELP MODE: the group's number is not read: {d}"
    );
    assert_eq!(d["link"], json!("https://help.example.test/agency"), "{d}");
    for mode in ["", "&mode=in_person", "&mode=no_such_mode"] {
        let path = format!("/v1/help?locale=en{mode}");
        let (st, d) = w.call("GET", &path, &t.tutor, None).await;
        assert_eq!(
            (st, &d["phone"]),
            (200, &json!("+33 9 99 99 99 99")),
            "HELP MODE: any other mode reads the common number: {d}"
        );
    }

    // The console lists each audience's help text with its name and the pack's text per language.
    let (st, d) = w.call("GET", "/v1/screen-overlays", &t.admin, None).await;
    assert_eq!(st, 200, "{d}");
    let tutor = d["help"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["audience"] == "tutor")
        .cloned();
    assert_eq!(
        tutor,
        Some(
            json!({ "audience": "tutor", "key": "help.text.tutor", "names": { "en": "Tutors", "fr": "Tuteurs" },
            "pack": { "en": tutor_en, "fr": m.label_in("help.text.tutor", Some("fr")).unwrap() } })
        ),
        "{d}"
    );

    // The tenant's wording of the tutor text, once published, is what tutors read, and parents never see it.
    let labels =
        json!({ "en": { "help.text.tutor": "Call Nadia R. at the Harbor Learning office." } });
    publish_labels(&w, &t.admin, labels).await;
    let d = w.help(&t.tutor, "en").await;
    assert_eq!(
        d["texts"],
        json!({ "tutor": "Call Nadia R. at the Harbor Learning office." }),
        "{d}"
    );
    let d = w.help(&t.parent, "en").await;
    assert!(
        !d.to_string().contains("Nadia"),
        "a parent never reads the tutor text: {d}"
    );
}

#[tokio::test]
async fn a_bad_link_or_phone_is_refused() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    for (key, bad) in [
        ("help.link", "http://help.example.test"),
        ("help.link", "javascript:alert(1)"),
        ("help.link", "asset:help/page"),
        ("help.phone", "call us"),
        ("help.phone", "+33 1 <b>"),
    ] {
        let body = json!({ "version": 0, "values": { key: bad } });
        let (st, d) = w.call("PATCH", "/v1/settings", &t.admin, Some(body)).await;
        assert_eq!(st, 422, "{key} = {bad:?} is refused: {d}");
        assert!(!code(&d).is_empty(), "{d}");
        let draft = json!({ "base_version": 0, "changes": { key: bad } });
        let (st, d) = w
            .call("PUT", "/v1/settings/draft", &t.admin, Some(draft))
            .await;
        assert_eq!(st, 422, "{key} = {bad:?} is refused in a draft: {d}");
    }
    // Empty clears it.
    let body = json!({ "version": 0, "values": { "help.link": "", "help.phone": "" } });
    let (st, d) = w.call("PATCH", "/v1/settings", &t.admin, Some(body)).await;
    assert_eq!(st, 200, "{d}");
}

#[tokio::test]
async fn help_stays_in_its_tenant_and_no_system_cause_reads_it() {
    let Some(w) = world().await else { return };
    let a = w.tenant().await;
    let b = w.tenant().await;
    let values = json!({ "help.link": "https://a.example.test/help" });
    let (st, d) = w
        .call(
            "PATCH",
            "/v1/settings",
            &a.admin,
            Some(json!({ "version": 0, "values": values })),
        )
        .await;
    assert_eq!(st, 200, "{d}");
    publish_labels(
        &w,
        &a.admin,
        json!({ "en": { "help.text.tutor": "Tenant A wording" } }),
    )
    .await;
    let d = w.help(&b.tutor, "en").await;
    assert_eq!(d["link"], json!(""), "B never reads A's link: {d}");
    assert!(
        !d.to_string().contains("Tenant A"),
        "B never reads A's wording: {d}"
    );
    assert_eq!(
        w.help(&a.tutor, "en").await["texts"]["tutor"],
        json!("Tenant A wording")
    );
    for cause in [Cause::Timer, Cause::Webhook, Cause::Flow] {
        let as_tutor = RequestCtx {
            cause,
            ..RequestCtx::user(a.id, a.tutor_actor)
        };
        for ctx in [RequestCtx::system(a.id, cause), as_tutor] {
            let r = w.s.kernel.help(&ctx, w.s.manifest, Some("en"), None).await;
            assert!(
                matches!(r, Err(PortError::Forbidden)),
                "a {cause:?} cause has no help: {r:?}"
            );
        }
    }
}

/// The public pages' texts (ADR 030 decision 13): the console lists each page with its parts and the pack's words,
/// and a tenant's wording of one is published like any text.
#[tokio::test]
async fn the_public_pages_are_listed_and_reworded_like_any_text() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let m = manifest::tutoring();
    let (st, d) = w.call("GET", "/v1/screen-overlays", &t.admin, None).await;
    assert_eq!(st, 200, "{d}");
    let pages: Vec<&str> = d["public"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["page"].as_str().unwrap())
        .collect();
    assert_eq!(
        pages,
        [
            "join",
            "accepted",
            "link_expired",
            "password_reset",
            "maintenance",
            "space_closed"
        ],
        "{d}"
    );
    let join = &d["public"][0]["parts"];
    let key = "public.join.title";
    assert_eq!(
        join[0],
        json!({ "part": "title", "key": key,
            "pack": { "en": m.label_in(key, Some("en")).unwrap(), "fr": m.label_in(key, Some("fr")).unwrap() } }),
        "{d}"
    );
    assert_eq!(
        join.as_array().unwrap().len(),
        3,
        "the join page has a button: {d}"
    );
    assert_eq!(
        d["public"][2]["parts"].as_array().unwrap().len(),
        2,
        "no button where the page has none: {d}"
    );

    publish_labels(
        &w,
        &t.admin,
        json!({ "fr": { key: "Bienvenue chez Harbor Learning" } }),
    )
    .await;
    let (st, d) = w.call("GET", "/v1/screen-overlays", &t.admin, None).await;
    assert_eq!(st, 200, "{d}");
    assert_eq!(
        d["live"]["labels"]["fr"][key],
        json!("Bienvenue chez Harbor Learning"),
        "public pages: a tenant's wording is published like any text: {d}"
    );
}
