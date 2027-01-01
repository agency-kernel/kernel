//! `/v1/settings` over HTTP (docs/ui-directory-settings-api.md §2): the documented JSON shape with labels resolved,
//! the refusal statuses (422 per key, 409 stale, 403), the dry-run marker, and probes generated from the `kernel`
//! section of `routes.yaml`: every route there is refused to a role without its action and to another tenant's
//! token, and none of them writes anything.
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

const PATH: &str = "/v1/settings";

#[tokio::test]
async fn the_document_has_the_documented_shape_and_changes_answer_typed_refusals() {
    let Some(w) = world().await else { return };
    let (_, admin, tutor, parent) = w.tenant().await;
    let (st, d) = w.call("GET", PATH, &admin, None).await;
    assert_eq!(st, 200, "{d}");
    assert_eq!(d["version"], json!(0));
    let zone = d["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["key"] == "tenant.time_zone")
        .unwrap()
        .clone();
    assert_eq!(
        zone,
        json!({ "key": "tenant.time_zone", "type": "time_zone", "label": "Default time zone",
                "value": "UTC", "source": "platform", "default": "UTC", "min": null, "max": null,
                "options": [], "can_edit": true, "unit": null, "ambiguous": [], "units_gone": [] })
    );
    // The labels in the reader's language (`?locale=`, as /v1/meta takes it): the closest translation, else English.
    let label = |d: &J| {
        d["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["key"] == "tenant.time_zone")
            .unwrap()["label"]
            .clone()
    };
    for (q, want) in [
        ("fr", "Fuseau horaire par défaut"),
        ("fr-CA", "Fuseau horaire par défaut"),
        ("xx", "Default time zone"),
    ] {
        let (st, d) = w
            .call("GET", &format!("{PATH}?locale={q}"), &admin, None)
            .await;
        assert_eq!(st, 200, "{d}");
        assert_eq!(
            label(&d),
            json!(want),
            "SETTINGS LABEL IN THE READER'S LOCALE ({q})"
        );
    }
    // A change answers the same document, in the same language: the page redraws from it after a save.
    let (st, d) = w
        .call(
            "PATCH",
            &format!("{PATH}?dry_run=true&locale=fr"),
            &admin,
            Some(json!({ "version": 0, "values": { "tenant.week_starts_on": "sunday" } })),
        )
        .await;
    assert_eq!(st, 200, "{d}");
    assert_eq!(
        label(&d),
        json!("Fuseau horaire par défaut"),
        "SETTINGS CHANGE ANSWERS IN THE READER'S LOCALE"
    );
    // Tutors get no settings view: the same answer, status and body, as a family's GET and as a tutor's change of
    // a key that does not exist (nothing tells them settings exist).
    let tutor_get = w.call("GET", PATH, &tutor, None).await;
    assert_eq!(
        tutor_get.0, 403,
        "a tutor sees no settings: {}",
        tutor_get.1
    );
    assert_eq!(
        tutor_get,
        w.call("GET", PATH, &parent, None).await,
        "a tutor's GET answers like a family's"
    );
    let unknown = w
        .call(
            "PATCH",
            PATH,
            &tutor,
            Some(json!({ "version": 0, "values": { "no.such_key": 1 } })),
        )
        .await;
    assert_eq!(
        tutor_get, unknown,
        "a tutor's GET answers like an unknown key"
    );

    // Dry run: the would-be document, marked, nothing written.
    let body = json!({ "version": 0, "values": { "tenant.time_zone": "Europe/Paris" } });
    let (st, d) = w
        .call(
            "PATCH",
            &format!("{PATH}?dry_run=true"),
            &admin,
            Some(body.clone()),
        )
        .await;
    assert_eq!(
        (st, &d["dry_run"], &d["version"]),
        (200, &json!(true), &json!(1)),
        "{d}"
    );
    let (_, d) = w.call("GET", PATH, &admin, None).await;
    assert_eq!(d["version"], json!(0));

    let (st, d) = w.call("PATCH", PATH, &admin, Some(body.clone())).await;
    assert_eq!((st, &d["version"]), (200, &json!(1)), "{d}");
    assert!(d.get("dry_run").is_none());
    let (st, d) = w.call("PATCH", PATH, &admin, Some(body)).await;
    assert_eq!((st, d["code"].as_str()), (409, Some("record.stale")), "{d}");
    assert_eq!(
        d["params"],
        json!({ "entity": "settings", "expected": 0, "current": 1 })
    );

    let (st, d) = w
        .call(
            "PATCH",
            PATH,
            &admin,
            Some(json!({ "version": 1, "values": { "series.max_occurrences": 0, "admin.roles": ["tutor"] } })),
        )
        .await;
    assert_eq!(st, 422, "{d}");
    let codes: Vec<(&str, u64)> = d["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["code"].as_str().unwrap(), e["status"].as_u64().unwrap()))
        .collect();
    assert_eq!(
        codes,
        vec![
            ("config.not_tenant_scoped", 422),
            ("config.out_of_range", 422)
        ]
    );
    // Malformed bodies: no version, an unknown body key.
    let (st, d) = w
        .call("PATCH", PATH, &admin, Some(json!({ "values": {} })))
        .await;
    assert_eq!(
        (st, d["code"].as_str()),
        (422, Some("record.version_required")),
        "{d}"
    );
    let (st, d) = w
        .call(
            "PATCH",
            PATH,
            &admin,
            Some(json!({ "version": 1, "values": {}, "x": 1 })),
        )
        .await;
    assert_eq!(
        (st, d["code"].as_str()),
        (422, Some("field.unknown")),
        "{d}"
    );
}

/// Every route of the `kernel` section, with its probe body: refused (403) to a parent of the same tenant and to
/// the admin of another tenant aimed at this one's data, and writing nothing in either tenant.
#[tokio::test]
async fn kernel_routes_are_refused_without_the_action_and_across_tenants() {
    let Some(w) = world().await else { return };
    let (a, a_admin, _, a_parent) = w.tenant().await;
    let (b, b_admin, _, _) = w.tenant().await;
    // Tenant A has a value and a version; B has none.
    let (st, d) = w
        .call(
            "PATCH",
            PATH,
            &a_admin,
            Some(json!({ "version": 0, "values": { "tenant.time_zone": "Europe/Paris" } })),
        )
        .await;
    assert_eq!(st, 200, "{d}");
    let reg: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(include_str!("../routes.yaml")).unwrap();
    // The settings routes; the inbox routes (resource Inbox, everyone's own) are probed in tests/inbox.rs.
    let routes: Vec<_> = reg["kernel"]
        .as_sequence()
        .unwrap()
        .iter()
        .filter(|r| {
            r["resource"] == "Settings" && r["path"].as_str().unwrap().starts_with("/v1/settings")
        })
        .collect();
    assert!(!routes.is_empty());
    for r in routes {
        let method = r["method"].as_str().unwrap();
        // A connection's routes name a kind: one that sends to people has them all.
        let path = r["path"].as_str().unwrap().replace("{kind}", "sms");
        let path = path.as_str();
        let body =
            (!r["probe_body"].is_null()).then(|| serde_json::to_value(&r["probe_body"]).unwrap());
        let (st, d) = w.call(method, path, &a_parent, body.clone()).await;
        assert_eq!(st, 403, "{method} {path} as a parent: {d}");
        if method != "GET" {
            let (st, d) = w
                .call(
                    method,
                    &format!("{path}?dry_run=true"),
                    &a_parent,
                    body.clone(),
                )
                .await;
            assert_eq!(st, 403, "{method} {path} preview as a parent: {d}");
        }
        // B's admin only ever reaches B: B's own document, never A's value or version.
        let (st, d) = w.call(method, path, &b_admin, body.clone()).await;
        if method == "GET" && path == "/v1/settings/secrets" {
            // The secrets list has no version; no secret reads as set (its walls: tests/settings_secrets.rs).
            assert_eq!(st, 200, "{d}");
            assert!(
                d["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|i| i["set"] == false),
                "{d}"
            );
        } else if method == "GET" && path == "/v1/settings/connections" {
            // The connections list has no version; B has no connection (its walls: tests/settings_connections.rs).
            assert_eq!(st, 200, "{d}");
            assert!(
                d["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|i| i["provider"].is_null()),
                "{d}"
            );
        } else if method == "GET" && path == "/v1/settings/connections/sms/deliveries" {
            // B's own messages: none (its walls: tests/failed_messages.rs).
            assert_eq!((st, d), (200, json!({ "items": [], "more": false })));
        } else if method == "GET" && path.starts_with("/v1/settings/access") {
            // Roles and access (tests/settings_access.rs) carries no value: B's own answer, or the check's 422
            // for a query that names nothing.
            assert!(
                st == 200 || (st == 422 && d["code"] == "field.missing"),
                "{path} as B's admin: {d}"
            );
        } else if method == "GET" {
            assert_eq!((st, &d["version"]), (200, &json!(0)), "{d}");
            // Routes without items (the draft) answer only B's own version.
            assert!(
                d["items"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .all(|i| i["source"] != "tenant"),
                "A's value read from B: {d}"
            );
        }
    }
    // A is exactly as its admin left it; B's probe write (its own tenant, version 0) is its own and only its own.
    let (_, d) = w.call("GET", PATH, &a_admin, None).await;
    let zone = |d: &J| {
        d["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["key"] == "tenant.time_zone")
            .unwrap()["value"]
            .clone()
    };
    assert_eq!(
        (&d["version"], zone(&d)),
        (&json!(1), json!("Europe/Paris"))
    );
    assert_eq!(w.db.count(a, "config_values").await, 1);
    assert!(w.db.count(b, "config_values").await <= 1);
    let (_, d) = w.call("GET", PATH, &b_admin, None).await;
    assert_eq!(zone(&d), json!("UTC"), "A's value never reaches B");
}

/// Both times (k-timezone-badge): every reader of an entity's records gets the agency's zone and the switch in its
/// meta, though the settings themselves stay closed to them; a coordinator's change shows there at once.
#[tokio::test]
async fn every_reader_gets_the_agency_zone_and_the_both_times_switch_in_the_meta() {
    let Some(w) = world().await else { return };
    let (_, admin, tutor, parent) = w.tenant().await;
    const META: &str = "/v1/meta/occurrence";
    let times = |d: &J| d["times"].clone();
    for tok in [&tutor, &parent] {
        let (st, _) = w.call("GET", PATH, tok, None).await;
        assert_eq!(st, 403, "the settings stay closed to a tutor and a parent");
        let (st, d) = w.call("GET", META, tok, None).await;
        assert_eq!(st, 200, "{d}");
        assert_eq!(
            times(&d),
            json!({ "zone": "UTC", "both": true }),
            "the declared defaults"
        );
    }
    let body = json!({ "version": 0, "values": { "tenant.time_zone": "Europe/Paris", "tenant.show_both_times": false } });
    let (st, d) = w.call("PATCH", PATH, &admin, Some(body)).await;
    assert_eq!(st, 200, "{d}");
    for tok in [&tutor, &parent] {
        let (_, d) = w.call("GET", META, tok, None).await;
        assert_eq!(
            d["times"]["zone"],
            json!("Europe/Paris"),
            "the tenant's zone reaches every reader"
        );
        assert_eq!(
            d["times"]["both"],
            json!(false),
            "the tenant's switch reaches every reader"
        );
    }
    // another tenant's readers keep their own values
    let (_, _, other_tutor, _) = w.tenant().await;
    let (_, d) = w.call("GET", META, &other_tutor, None).await;
    assert_eq!(
        times(&d),
        json!({ "zone": "UTC", "both": true }),
        "another tenant's values are its own"
    );
}

/// Page sizes (ds-paging-web): every reader of an entity's records gets the agency's page size and the sizes offered in
/// its meta, never above the agency's largest page, though the settings stay closed to them.
#[tokio::test]
async fn every_reader_gets_the_page_sizes_in_the_meta_never_above_the_largest_page() {
    let Some(w) = world().await else { return };
    let (_, admin, tutor, _) = w.tenant().await;
    const META: &str = "/v1/meta/occurrence";
    let (st, d) = w.call("GET", META, &tutor, None).await;
    assert_eq!(st, 200, "{d}");
    assert_eq!(
        d["paging"],
        json!({ "size": 25, "sizes": [10, 25, 50, 100], "max": 200 }),
        "the declared defaults"
    );
    let set = json!({ "version": 0, "values": { "api.page_size": 50, "api.page_size_choices": ["100", "20", "50"] } });
    let (st, d) = w.call("PATCH", PATH, &admin, Some(set)).await;
    assert_eq!(st, 200, "{d}");
    let (_, d) = w.call("GET", META, &tutor, None).await;
    assert_eq!(
        d["paging"],
        json!({ "size": 50, "sizes": [20, 50, 100], "max": 200 }),
        "the agency's own sizes, in order"
    );
    let more = json!({ "version": 1, "values": { "api.page_size_max": 1000 } });
    let (st, d) = w.call("PATCH", PATH, &admin, Some(more)).await;
    assert_eq!(st, 200, "{d}");
    let (_, d) = w.call("GET", META, &tutor, None).await;
    assert_eq!(
        d["paging"]["max"],
        json!(500),
        "THE LARGEST PAGE IS THE PLATFORM'S WHEN THAT IS SMALLER"
    );
    let cap = json!({ "version": 2, "values": { "api.page_size_max": 30 } });
    let (st, d) = w.call("PATCH", PATH, &admin, Some(cap)).await;
    assert_eq!(st, 200, "{d}");
    let (_, d) = w.call("GET", META, &tutor, None).await;
    assert_eq!(
        d["paging"],
        json!({ "size": 30, "sizes": [20], "max": 30 }),
        "NO PAGE SIZE ABOVE THE LARGEST PAGE"
    );
    let bad = json!({ "version": 3, "values": { "api.page_size_choices": ["7"] } });
    let (st, d) = w.call("PATCH", PATH, &admin, Some(bad)).await;
    assert_eq!(st, 422, "a size that is not offered to choose from: {d}");
}
