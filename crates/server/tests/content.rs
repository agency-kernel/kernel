//! Learning content (ADR 043, c-learning-content), over HTTP on the real kernel with the simulated platform. A person
//! whose role the agency chose gets a link that opens the page of the pupil's class and closes on time; a role without
//! the right never gets one; two agencies do not mix.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use adapter_content::simulator::{self, KEY};
use axum::body::Body;
use axum::http::Request;
use base64::Engine;
use http_body_util::BodyExt;
use kernel::connections::ConnectionPut;
use kernel::secrets::{Keyring, SecretValue};
use kernel::testkit::TestDb;
use kernel::{Kernel, SystemClock};
use kernel_api::{ActorId, Clock, RequestCtx, TenantId, TimeDelta, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, app};
use tower::ServiceExt;

struct W {
    db: TestDb,
    s: Arc<AppState>,
}

struct Agency {
    tenant: TenantId,
    /// Sets the agency's settings.
    admin: RequestCtx,
    manager: String,
    coordinator: String,
    /// The coordinator's own site, and one they do not see.
    sites: [Uuid; 2],
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let man = manifest::tutoring();
    let key = base64::engine::general_purpose::STANDARD.encode([7u8; 32]);
    let kernel: Kernel = db
        .kernel(clock.clone())
        .with_manifest(man)
        .with_providers(vec![simulator::DECLARATION])
        .unwrap()
        .with_secrets(Keyring::parse(&format!("k1:{key}")).unwrap());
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
    Some(W { db, s })
}

impl W {
    /// The status, the body (its text when it is no JSON) and the cache rule.
    async fn call(&self, token: &str, method: &str, path: &str, body: J) -> (u16, J, String) {
        let mut req = Request::builder().method(method).uri(path);
        if !token.is_empty() {
            req = req.header("authorization", format!("Bearer {token}"));
        }
        let req = req
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status().as_u16();
        let cache = resp.headers().get("cache-control");
        let cache = cache.map_or("", |v| v.to_str().unwrap()).to_string();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let body = serde_json::from_slice(&bytes).unwrap_or(J::String(text));
        (st, body, cache)
    }

    async fn agency(&self) -> Agency {
        let tenant = TenantId(Uuid::new_v4());
        self.db.add_tenant(tenant, true).await;
        let (net, north, south) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let org = [
            (net, None, "Network"),
            (north, Some(net), "North"),
            (south, Some(net), "South"),
        ];
        self.db.add_org_named(tenant, &org).await;
        let [admin, m, c] = [(); 3].map(|()| ActorId(Uuid::new_v4()));
        self.db
            .bootstrap_member(tenant, admin, net, "coordinator", &[net])
            .await;
        self.db
            .bootstrap_member(tenant, m, net, "manager", &[net])
            .await;
        self.db
            .bootstrap_member(tenant, c, north, "coordinator", &[north])
            .await;
        let token = |a| self.s.auth.issue(tenant, a, 3600).unwrap();
        Agency {
            tenant,
            admin: RequestCtx::user(tenant, admin),
            manager: token(m),
            coordinator: token(c),
            sites: [north, south],
        }
    }

    async fn set(&self, a: &Agency, values: J) {
        let k = &self.s.kernel;
        for (key, v) in values.as_object().unwrap() {
            let r = k.set_tenant_setting(&a.admin, key, v.clone()).await;
            r.unwrap_or_else(|e| panic!("{key}: {e:?}"));
        }
    }

    async fn state(&self, a: &Agency, state: &str) {
        let t = a.tenant.0;
        self.db
            .exec(&format!(
                "UPDATE tenant_connections SET state = '{state}' WHERE tenant_id = '{t}'"
            ))
            .await;
    }

    /// An agency whose managers open the content of its class `c6`, over a proven connection.
    async fn ready(&self, key: &str) -> Agency {
        let a = self.agency().await;
        self.set(
            &a,
            json!({ "content.roles": ["manager"], "content.pages": ["c6=/six", "c6b=/six", "c5=/five"] }),
        )
        .await;
        let put = ConnectionPut {
            provider: simulator::ID.into(),
            settings: Default::default(),
            off: None,
        };
        let k = &self.s.kernel;
        k.put_connection(&a.admin, "content", put).await.unwrap();
        k.set_secret(&a.admin, KEY.0, SecretValue::new(key))
            .await
            .unwrap();
        self.state(&a, "on").await;
        a
    }

    async fn add(&self, a: &Agency, entity: &str, body: J) -> String {
        let path = format!("/v1/records/{entity}");
        let (st, j, _) = self.call(&a.manager, "POST", &path, body).await;
        assert_eq!(st, 201, "{entity}: {j}");
        j["id"].as_str().unwrap().to_string()
    }

    /// A pupil of `site`, in the class `code` of the agency's list.
    async fn pupil(&self, a: &Agency, site: Uuid, code: Option<&str>) -> String {
        let mut body = json!({ "site_id": site, "first_name": "Ana", "last_name": "Martin", "kind": "learner" });
        if let Some(code) = code {
            let level = json!({ "kind": "level", "code": code, "label": format!("Class {code}") });
            body["level_id"] = self.add(a, "ref_item", level).await.into();
        }
        self.add(a, "individual", body).await
    }

    async fn link(&self, token: &str, person: &str) -> (u16, J, String) {
        let path = format!("/v1/individuals/{person}/learning-content");
        self.call(token, "GET", &path, J::Null).await
    }

    async fn offered(&self, token: &str, person: &str) -> (u16, J) {
        let path = format!("/v1/individuals/{person}/learning-content/offered");
        let (st, j, _) = self.call(token, "GET", &path, J::Null).await;
        (st, j)
    }

    /// The refusal of a link; the button's answer is the same.
    async fn code(&self, token: &str, person: &str) -> String {
        let (st, j, _) = self.link(token, person).await;
        let (offered, why) = self.offered(token, person).await;
        assert!(
            offered == st && (st == 200 || why == j),
            "THE BUTTON SAYS ANOTHER THING THAN THE LINK: {offered} {why}, {st} {j}"
        );
        j["code"].as_str().map_or(j.to_string(), String::from)
    }

    async fn url(&self, a: &Agency, person: &str) -> String {
        let (st, j, _) = self.link(&a.manager, person).await;
        assert_eq!(st, 200, "{j}");
        j["url"].as_str().unwrap().to_string()
    }

    /// Opens a link as a browser does: without a token.
    async fn open(&self, url: &str) -> (u16, J) {
        let (st, j, _) = self.call("", "GET", url, J::Null).await;
        (st, j)
    }
}

#[tokio::test]
async fn a_link_opens_the_page_of_the_class_and_closes_on_time() {
    let Some(w) = world().await else { return };
    let a = w.ready("key-a").await;
    let now = w.s.clock.now(a.tenant);
    w.s.test_clock.set(a.tenant, now);
    let ana = w.pupil(&a, a.sites[0], Some("c6")).await;
    let bo = w.pupil(&a, a.sites[1], Some("c5")).await;
    let (st, j, cache) = w.link(&a.manager, &ana).await;
    assert_eq!((st, cache.as_str()), (200, "no-store"), "{j}");
    let url = j["url"].as_str().unwrap();
    let page = |p: &str| (200, J::from(format!("Simulated learning content: {p}")));
    assert_eq!(w.open(url).await, page("/six"), "THE WRONG PAGE OPENED");
    let of_bo = w.open(&w.url(&a, &bo).await).await;
    assert_eq!(
        of_bo,
        page("/five"),
        "THE WRONG PAGE OPENED FOR THE OTHER CLASS"
    );
    w.s.test_clock.set(a.tenant, now + TimeDelta::seconds(58));
    assert_eq!(w.open(url).await.0, 200);
    w.s.test_clock.set(a.tenant, now + TimeDelta::seconds(60));
    let (st, j) = w.open(url).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (410, Some("content.link_expired")),
        "A LINK OPENED AFTER ITS TIME"
    );
    // The agency's own time, and no way to give a link more.
    w.set(&a, json!({ "content.link_seconds": 10 })).await;
    let short = w.url(&a, &ana).await;
    let until = (now.timestamp() + 70).to_string();
    let later = short.replace(&format!("until={until}"), "until=9999999999");
    assert_ne!(
        later, short,
        "A LINK DOES NOT LIVE AS LONG AS THE AGENCY SAID"
    );
    assert_eq!(w.open(&later).await.0, 404);
    assert_eq!(w.open(&short.replace("/six", "/five")).await.0, 404);
    // More than the platform's number is taken as the platform's: an agency only makes it shorter (ADR 043, point 6).
    w.set(&a, json!({ "content.link_seconds": 600 })).await;
    let long = w.url(&a, &ana).await;
    let until = (now.timestamp() + 60 + 60).to_string();
    assert!(
        long.contains(&format!("until={until}")),
        "AN AGENCY MADE ITS LINKS LIVE LONGER THAN THE PLATFORM SAYS: {long}"
    );
}

#[tokio::test]
async fn a_role_without_the_right_never_gets_a_link() {
    let Some(w) = world().await else { return };
    let a = w.ready("key-a").await;
    let ana = w.pupil(&a, a.sites[0], Some("c6")).await;
    let (st, j, _) = w.link(&a.coordinator, &ana).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (403, Some("content.not_allowed")),
        "A ROLE WITHOUT THE RIGHT GOT A LINK: {j}"
    );
    assert_eq!(
        w.offered(&a.coordinator, &ana).await.0,
        403,
        "THE BUTTON IS OFFERED TO A ROLE WITHOUT THE RIGHT"
    );
    // Whoever has the right still opens only the people they see.
    w.set(&a, json!({ "content.roles": ["coordinator"] })).await;
    assert_eq!(w.link(&a.coordinator, &ana).await.0, 200);
    let yes = (200, json!({ "offered": true }));
    assert_eq!(w.offered(&a.coordinator, &ana).await, yes);
    let path = format!("/v1/individuals/{ana}/learning-content/offered");
    let (_, _, cache) = w.call(&a.coordinator, "GET", &path, J::Null).await;
    assert_eq!(
        cache, "no-store",
        "A CACHE KEEPS WHETHER THE LINK IS OFFERED"
    );
    let bo = w.pupil(&a, a.sites[1], Some("c5")).await;
    assert_eq!(
        w.link(&a.coordinator, &bo).await.0,
        404,
        "A LINK FOR A PERSON THE READER DOES NOT SEE"
    );
    let hidden = w.offered(&a.coordinator, &bo).await.0;
    assert_eq!(hidden, 404, "THE BUTTON SAYS A HIDDEN PERSON EXISTS");
    assert_eq!(w.code(&a.manager, &ana).await, "content.not_allowed");
    // None by default.
    w.set(&a, json!({ "content.roles": [] })).await;
    assert_eq!(w.code(&a.coordinator, &ana).await, "content.not_allowed");
    assert_eq!(w.link("", &ana).await.0, 401);
}

#[tokio::test]
async fn no_link_without_a_class_a_page_or_a_proven_connection() {
    let Some(w) = world().await else { return };
    let a = w.ready("key-a").await;
    let none = w.pupil(&a, a.sites[0], None).await;
    assert_eq!(w.code(&a.manager, &none).await, "content.no_class");
    let old = w.pupil(&a, a.sites[0], Some("c4")).await;
    let (st, j, _) = w.link(&a.manager, &old).await;
    assert_eq!((st, j["code"].as_str()), (409, Some("content.no_page")));
    assert_eq!(j["params"]["class"], "c4");
    let ana = w.pupil(&a, a.sites[0], Some("c6")).await;
    for state in ["testing", "off"] {
        w.state(&a, state).await;
        assert_eq!(
            w.code(&a.manager, &ana).await,
            "content.not_connected",
            "A LINK OVER A CONNECTION THAT IS NOT PROVEN"
        );
    }
}

#[tokio::test]
async fn two_agencies_open_their_own_content_only() {
    let Some(w) = world().await else { return };
    let a = w.ready("key-a").await;
    let b = w.ready("key-b").await;
    let ana = w.pupil(&a, a.sites[0], Some("c6")).await;
    assert_eq!(w.link(&b.manager, &ana).await.0, 404);
    let url = w.url(&a, &ana).await;
    let moved = url.replace(&a.tenant.0.to_string(), &b.tenant.0.to_string());
    assert_eq!(
        w.open(&moved).await.0,
        404,
        "ONE AGENCY'S LINK OPENED ANOTHER'S CONTENT"
    );
    // The simulated platform is for test agencies alone.
    let t = a.tenant.0;
    w.db.exec(&format!(
        "UPDATE tenants SET environment = 'production' WHERE id = '{t}'"
    ))
    .await;
    assert_eq!(w.open(&url).await.0, 404);
}
