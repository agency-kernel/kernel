//! Edge limits over HTTP on a real database (ADR 026): per-actor and per-tenant rate limits by request class
//! (reads, writes, previews), refusals with `edge.rate_limited` and Retry-After that write nothing, tenant values
//! that lower the platform's and cannot raise it, and the request body limit (declared and streamed lengths, with
//! and without a token).
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

struct W {
    s: Shared,
    site_a: Uuid,
    manager: String,
    /// Another manager of the same tenant (another actor).
    manager2: String,
    coord_a: String,
    manager2_id: Uuid,
    /// A coordinator of the whole network: tenant values are set by tenant-wide admins only.
    admin_ctx: RequestCtx,
    other_manager: String,
    other_site: Uuid,
    _db: TestDb,
}

/// A world whose kernel has these platform values; limits are read on every request (refresh 0).
async fn world(platform: &[(&str, J)]) -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site_a) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org_named(
        tenant,
        &[(net, None, "Network"), (site_a, Some(net), "North site")],
    )
    .await;
    let (m, m2, c) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.bootstrap_member(tenant, ActorId(m), net, "manager", &[])
        .await;
    db.bootstrap_member(tenant, ActorId(m2), net, "manager", &[])
        .await;
    db.bootstrap_member(tenant, ActorId(c), site_a, "coordinator", &[site_a])
        .await;
    let admin = Uuid::new_v4();
    db.bootstrap_member(tenant, ActorId(admin), net, "coordinator", &[net])
        .await;
    let other = TenantId(Uuid::new_v4());
    db.add_tenant(other, true).await;
    let (other_site, om) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org(other, &[(other_site, None)]).await;
    db.bootstrap_member(other, ActorId(om), other_site, "manager", &[])
        .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let man = manifest::tutoring();
    let mut kernel = db
        .kernel(clock.clone())
        .with_manifest(man)
        .with_platform_setting("edge.limits_refresh_seconds", json!(0))
        .unwrap();
    for (k, v) in platform {
        kernel = kernel.with_platform_setting(k, v.clone()).unwrap();
    }
    let s = Arc::new(AppState {
        kernel: Arc::new(kernel),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    let manager = s.auth.issue(tenant, ActorId(m), 3600).unwrap();
    let manager2 = s.auth.issue(tenant, ActorId(m2), 3600).unwrap();
    let coord_a = s.auth.issue(tenant, ActorId(c), 3600).unwrap();
    let other_manager = s.auth.issue(other, ActorId(om), 3600).unwrap();
    Some(W {
        s,
        site_a,
        manager,
        manager2,
        coord_a,
        manager2_id: m2,
        admin_ctx: RequestCtx::user(tenant, ActorId(admin)),
        other_manager,
        other_site,
        _db: db,
    })
}

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: J,
}

impl W {
    async fn send(&self, req: Request<Body>) -> Answer {
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let (status, headers) = (resp.status(), resp.headers().clone());
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let body = serde_json::from_slice(&bytes).unwrap_or(J::Null);
        Answer {
            status,
            headers,
            body,
        }
    }

    async fn call(&self, method: &str, path: &str, tok: &str, body: Option<J>) -> Answer {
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
        self.send(req).await
    }

    fn learner_body(site: Uuid, last: &str) -> J {
        json!({ "site_id": site, "first_name": "Ann", "last_name": last, "level": "high" })
    }

    async fn create(&self, tok: &str, site: Uuid, last: &str) -> Answer {
        self.call(
            "POST",
            "/v1/records/learner",
            tok,
            Some(Self::learner_body(site, last)),
        )
        .await
    }

    async fn preview(&self, tok: &str, site: Uuid, query: &str) -> Answer {
        self.call(
            "POST",
            &format!("/v1/records/learner?{query}"),
            tok,
            Some(Self::learner_body(site, "Draft")),
        )
        .await
    }

    async fn total(&self, tok: &str) -> i64 {
        let a = self.call("GET", "/v1/records/learner", tok, None).await;
        assert_eq!(a.status, StatusCode::OK, "{}", a.body);
        a.body["total"].as_i64().unwrap()
    }
}

/// The refusal: `edge.rate_limited` with its class and scope, and the same wait in the body and Retry-After.
fn assert_limited(a: &Answer, class: &str, scope: &str) {
    assert_eq!(
        (
            a.status,
            &a.body["code"],
            &a.body["params"]["class"],
            &a.body["params"]["scope"]
        ),
        (
            StatusCode::TOO_MANY_REQUESTS,
            &json!("edge.rate_limited"),
            &json!(class),
            &json!(scope)
        ),
        "rate limited: {}",
        a.body
    );
    let after: u64 = a
        .headers
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .expect("Retry-After");
    assert!(after >= 1, "{after}");
    assert_eq!(a.body["params"]["retry_after"], json!(after));
}

#[tokio::test]
async fn writes_are_limited_per_actor_and_refusals_write_nothing() {
    let Some(w) = world(&[
        ("edge.write_burst", json!(2)),
        ("edge.write_per_minute", json!(1)),
        ("edge.preview_burst", json!(3)),
        ("edge.preview_per_minute", json!(1)),
    ])
    .await
    else {
        return;
    };
    let m = w.manager.clone();
    for last in ["Abel", "Baker"] {
        let a = w.create(&m, w.site_a, last).await;
        assert_eq!(a.status, StatusCode::CREATED, "{}", a.body);
    }
    let a = w.create(&m, w.site_a, "Cole").await;
    assert_limited(&a, "write", "actor");
    assert_eq!(w.total(&m).await, 2, "the refused write wrote nothing");
    // The same limit for a command or an edit: every write is one class, whatever its route.
    let a = w
        .call(
            "PATCH",
            &format!("/v1/records/learner/{}", Uuid::new_v4()),
            &m,
            Some(json!({ "last_name": "X" })),
        )
        .await;
    assert_limited(&a, "write", "actor");
    // An acting-for header does not move the request to another actor's bucket.
    let req = Request::builder()
        .method("POST")
        .uri("/v1/records/learner")
        .header("authorization", format!("Bearer {m}"))
        .header("x-acting-for", w.manager2_id.to_string())
        .header("content-type", "application/json")
        .body(Body::from(W::learner_body(w.site_a, "Dunn").to_string()))
        .unwrap();
    assert_limited(&w.send(req).await, "write", "actor");
    // Another actor has their own bucket; reads and previews have their own limits.
    let a = w.create(&w.manager2, w.site_a, "Dunn").await;
    assert_eq!(a.status, StatusCode::CREATED, "{}", a.body);
    assert_eq!(w.total(&m).await, 3);
    for _ in 0..3 {
        let a = w.preview(&m, w.site_a, "dry_run=true").await;
        assert_eq!(
            (a.status, &a.body["dry_run"]),
            (StatusCode::OK, &json!(true)),
            "{}",
            a.body
        );
    }
    assert_limited(
        &w.preview(&m, w.site_a, "dry_run=true").await,
        "preview",
        "actor",
    );
    // Previews of another actor are still free.
    let a = w.preview(&w.manager2, w.site_a, "dry_run=true").await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    // A query the handler reads as a write is counted as a write, whatever it also says.
    let a = w
        .preview(&w.manager2, w.site_a, "dry_run=true&dry_run=false")
        .await;
    assert_eq!(
        a.status,
        StatusCode::CREATED,
        "the handler wrote: {}",
        a.body
    );
    let a = w
        .preview(&w.manager2, w.site_a, "dry_run=true&dry_run=false")
        .await;
    assert_limited(&a, "write", "actor");
    assert_eq!(w.total(&m).await, 4);
}

#[tokio::test]
async fn reads_have_their_own_limit() {
    let Some(w) = world(&[
        ("edge.read_burst", json!(2)),
        ("edge.read_per_minute", json!(1)),
    ])
    .await
    else {
        return;
    };
    let m = w.manager.clone();
    assert_eq!(w.total(&m).await, 0);
    assert_eq!(w.total(&m).await, 0);
    let a = w.call("GET", "/v1/records/learner", &m, None).await;
    assert_limited(&a, "read", "actor");
    let a = w.create(&m, w.site_a, "Abel").await;
    assert_eq!(
        a.status,
        StatusCode::CREATED,
        "writes are another class: {}",
        a.body
    );
    assert_eq!(w.total(&w.coord_a).await, 1, "another actor reads");
}

#[tokio::test]
async fn the_tenant_limit_holds_across_its_actors_only() {
    let Some(w) = world(&[("edge.tenant_write_per_minute", json!(2))]).await else {
        return;
    };
    let a = w.create(&w.manager, w.site_a, "Abel").await;
    assert_eq!(a.status, StatusCode::CREATED, "{}", a.body);
    let a = w.create(&w.manager2, w.site_a, "Baker").await;
    assert_eq!(a.status, StatusCode::CREATED, "{}", a.body);
    assert_limited(
        &w.create(&w.manager, w.site_a, "Cole").await,
        "write",
        "tenant",
    );
    assert_limited(
        &w.create(&w.manager2, w.site_a, "Cole").await,
        "write",
        "tenant",
    );
    let a = w.create(&w.other_manager, w.other_site, "Dunn").await;
    assert_eq!(a.status, StatusCode::CREATED, "another tenant: {}", a.body);
}

#[tokio::test]
async fn a_tenant_lowers_its_limits_and_cannot_raise_them() {
    let Some(w) = world(&[
        ("edge.write_burst", json!(2)),
        ("edge.write_per_minute", json!(1)),
    ])
    .await
    else {
        return;
    };
    let k = &w.s.kernel;
    k.set_tenant_setting(&w.admin_ctx, "edge.write_burst", json!(1))
        .await
        .unwrap();
    let a = w.create(&w.manager, w.site_a, "Abel").await;
    assert_eq!(a.status, StatusCode::CREATED, "{}", a.body);
    assert_limited(
        &w.create(&w.manager, w.site_a, "Baker").await,
        "write",
        "actor",
    );
    // Within the declared max but above the platform value: held to the platform value.
    k.set_tenant_setting(&w.admin_ctx, "edge.write_burst", json!(50))
        .await
        .unwrap();
    for last in ["Cole", "Dunn"] {
        let a = w.create(&w.manager2, w.site_a, last).await;
        assert_eq!(a.status, StatusCode::CREATED, "{}", a.body);
    }
    assert_limited(
        &w.create(&w.manager2, w.site_a, "Ezra").await,
        "write",
        "actor",
    );
}

#[tokio::test]
async fn bodies_over_the_limit_are_refused_before_the_handler() {
    let Some(w) = world(&[("edge.body_max_bytes", json!(2048))]).await else {
        return;
    };
    let big = |n: usize| W::learner_body(w.site_a, &"x".repeat(n));
    let too_large = |a: &Answer, max: usize| {
        assert_eq!(
            (a.status, &a.body["code"], &a.body["params"]["max"]),
            (
                StatusCode::PAYLOAD_TOO_LARGE,
                &json!("edge.body_too_large"),
                &json!(max)
            ),
            "{}",
            a.body
        );
    };
    let m = w.manager.clone();
    // A declared length over the limit is refused on the header, before the body is read: here the body itself is
    // small (a valid write), so only the header check can refuse it.
    let req = Request::builder()
        .method("POST")
        .uri("/v1/records/learner")
        .header("authorization", format!("Bearer {m}"))
        .header("content-type", "application/json")
        .header("content-length", 4096)
        .body(Body::from(W::learner_body(w.site_a, "Abel").to_string()))
        .unwrap();
    too_large(&w.send(req).await, 2048);
    // No declared length (a test request carries none): read up to the limit and no further.
    too_large(
        &w.call("POST", "/v1/records/learner", &m, Some(big(4096)))
            .await,
        2048,
    );
    // Without a token: the platform value (the handler would answer 401 for a small body).
    let unauth = |body: J| {
        Request::builder()
            .method("POST")
            .uri("/v1/records/learner")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    too_large(&w.send(unauth(big(4096))).await, 2048);
    assert_eq!(
        w.send(unauth(big(10))).await.status,
        StatusCode::UNAUTHORIZED
    );
    // A tenant lowers it.
    w.s.kernel
        .set_tenant_setting(&w.admin_ctx, "edge.body_max_bytes", json!(1024))
        .await
        .unwrap();
    too_large(
        &w.call("POST", "/v1/records/learner", &m, Some(big(1500)))
            .await,
        1024,
    );
    assert_eq!(w.total(&m).await, 0, "nothing was written");
    let a = w.create(&m, w.site_a, "Abel").await;
    assert_eq!(
        a.status,
        StatusCode::CREATED,
        "a small body passes: {}",
        a.body
    );
}

/// Every non-GET route of the registry, sent with `?dry_run=true` once the write budget is spent (review F1): a
/// route declared `preview: true` runs its preview and writes nothing; every other route is counted as a write, so
/// a real write cannot ride on the preview budget by adding `?dry_run=true`.
#[tokio::test]
async fn dry_run_is_a_preview_only_where_the_handler_honours_it() {
    let Some(w) = world(&[
        ("edge.write_burst", json!(1)),
        ("edge.write_per_minute", json!(1)),
        ("edge.preview_burst", json!(100)),
        ("edge.lookup_burst", json!(1)),
        ("edge.lookup_per_minute", json!(1)),
    ])
    .await
    else {
        return;
    };
    let m = w.manager.clone();
    let a = w.create(&m, w.site_a, "Abel").await;
    assert_eq!(a.status, StatusCode::CREATED, "{}", a.body);
    let id = a.body["id"].as_str().expect("record id").to_string();
    let detail = format!("/v1/records/learner/{id}");
    let before = w.call("GET", &detail, &m, None).await.body;
    let reg: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(include_str!("../routes.yaml")).unwrap();
    let (mut previews, mut writes) = (0, 0);
    for section in ["routes", "generic_api", "kernel", "test_api"] {
        for r in reg[section].as_sequence().unwrap() {
            let method = r["method"].as_str().unwrap();
            if method == "GET" {
                continue;
            }
            let path = r["path"]
                .as_str()
                .unwrap()
                .replace("{entity}", "learner")
                .replace("{id}", &id)
                .replace("{command}", "archive")
                .replace("{name}", "probe");
            let body = match (method, path.as_str()) {
                // A kernel resource's write: its declared probe body.
                _ if section == "kernel" => serde_json::to_value(&r["probe_body"]).unwrap(),
                ("POST", "/v1/records/learner") => W::learner_body(w.site_a, "Draft"),
                ("PATCH", _) => json!({ "last_name": "Draft" }),
                _ => json!({}),
            };
            // A lookup has a limit of its own: its second question is refused, as a preview or not.
            let class = if section == "kernel" && path.starts_with("/v1/lookups/") {
                let first = format!("{path}?dry_run=true");
                w.call(method, &first, &m, Some(body.clone())).await;
                "lookup"
            } else {
                "write"
            };
            let a = w
                .call(method, &format!("{path}?dry_run=true"), &m, Some(body))
                .await;
            if r["preview"].as_bool() == Some(true) {
                previews += 1;
                assert_ne!(
                    a.status,
                    StatusCode::TOO_MANY_REQUESTS,
                    "{method} {path}: a declared preview route was counted as a write: {}",
                    a.body
                );
                if a.status.is_success() {
                    assert_eq!(
                        a.body["dry_run"],
                        json!(true),
                        "{method} {path}: {}",
                        a.body
                    );
                }
            } else {
                writes += 1;
                assert_eq!(
                    (a.status, &a.body["params"]["class"]),
                    (StatusCode::TOO_MANY_REQUESTS, &json!(class)),
                    "{method} {path} with ?dry_run=true escaped the write limit: {}",
                    a.body
                );
            }
        }
    }
    assert!(
        previews >= 4 && writes >= 5,
        "registry walk: {previews} previews, {writes} writes"
    );
    assert_eq!(w.total(&m).await, 1, "nothing was written");
    assert_eq!(
        w.call("GET", &detail, &m, None).await.body,
        before,
        "the record is unchanged"
    );
}
