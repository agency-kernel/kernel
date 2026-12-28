//! k-user-prefs over HTTP on a real database: `/v1/me/prefs`, the signed-in person's own preferences. Owner-only:
//! another person of the same tenant and a person of another tenant read nothing of mine and change nothing of mine;
//! nobody reads or changes them while acting for someone. Only kept keys (`prefs.kept`) with text values, within
//! `prefs.max_bytes`; a stored key no longer kept is not served.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, Record, Records, RequestCtx, TenantId, Uuid, Value};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

const PATH: &str = "/v1/me/prefs";

struct W {
    db: TestDb,
    s: Shared,
    tenant: TenantId,
    site: Uuid,
    admin: Uuid,
    /// Two coordinators of the site: me, and another person of my tenant.
    me: Uuid,
    colleague: Uuid,
    /// The manager of another agency.
    other: Uuid,
    other_tenant: TenantId,
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org(tenant, &[(net, None), (site, Some(net))]).await;
    let (admin, me, colleague) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.bootstrap_member(tenant, ActorId(admin), net, "coordinator", &[net])
        .await;
    for c in [me, colleague] {
        db.bootstrap_member(tenant, ActorId(c), site, "coordinator", &[site])
            .await;
    }
    let other_tenant = TenantId(Uuid::new_v4());
    db.add_tenant(other_tenant, true).await;
    let (other_site, other) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org(other_tenant, &[(other_site, None)]).await;
    db.bootstrap_member(other_tenant, ActorId(other), other_site, "manager", &[])
        .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let m = manifest::tutoring();
    let s = Arc::new(AppState {
        kernel: Arc::new(db.kernel(clock.clone()).with_manifest(m)),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: m,
        occurrence_blueprint: Arc::new(m.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    Some(W {
        db,
        s,
        tenant,
        site,
        admin,
        me,
        colleague,
        other,
        other_tenant,
    })
}

impl W {
    fn tok(&self, who: Uuid) -> String {
        let t = if who == self.other {
            self.other_tenant
        } else {
            self.tenant
        };
        self.s.auth.issue(t, ActorId(who), 3600).unwrap()
    }

    async fn call(
        &self,
        method: &str,
        who: Uuid,
        acting_for: Option<Uuid>,
        body: Option<J>,
    ) -> (StatusCode, J) {
        self.call_at(method, PATH, who, acting_for, body).await
    }

    async fn call_at(
        &self,
        method: &str,
        path: &str,
        who: Uuid,
        acting_for: Option<Uuid>,
        body: Option<J>,
    ) -> (StatusCode, J) {
        let mut b = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {}", self.tok(who)));
        if let Some(s) = acting_for {
            b = b.header("x-acting-for", s.to_string());
        }
        let req = match body {
            None => b.body(Body::empty()).unwrap(),
            Some(j) => b
                .header("content-type", "application/json")
                .body(Body::from(j.to_string()))
                .unwrap(),
        };
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    async fn get(&self, who: Uuid) -> J {
        let (st, j) = self.call("GET", who, None, None).await;
        assert_eq!(st, StatusCode::OK, "GET: {j}");
        j
    }

    async fn put(&self, who: Uuid, change: J) -> (StatusCode, J) {
        self.call("PUT", who, None, Some(change)).await
    }

    async fn done(self) {
        let W { db, s, .. } = self;
        drop(s);
        db.drop_db().await;
    }
}

/// My preferences are mine: another person of my tenant and a person of another tenant read `{}`, and their writes
/// make their own rows, never change mine.
#[tokio::test]
async fn prefs_are_the_owners_only() {
    let Some(w) = world().await else { return };
    assert_eq!(w.get(w.me).await, json!({}), "none kept yet");
    let (st, j) = w
        .put(
            w.me,
            json!({ "scheme": "dark", "list_layout.page.learners": "cards" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        j,
        json!({ "scheme": "dark", "list_layout.page.learners": "cards" })
    );
    // A change keeps the other keys and removes a key set to null.
    let (_, j) = w
        .put(
            w.me,
            json!({ "list_layout.page.learners": null, "density": "compact" }),
        )
        .await;
    assert_eq!(j, json!({ "scheme": "dark", "density": "compact" }));
    let mine = json!({ "scheme": "dark", "density": "compact" });
    assert_eq!(w.get(w.me).await, mine, "read back");

    assert_eq!(
        w.get(w.colleague).await,
        json!({}),
        "another person of the tenant reads my preferences"
    );
    assert_eq!(
        w.get(w.other).await,
        json!({}),
        "a person of another tenant reads my preferences"
    );
    let (st, j) = w.put(w.colleague, json!({ "scheme": "light" })).await;
    assert_eq!(
        (st, j),
        (StatusCode::OK, json!({ "scheme": "light" })),
        "the colleague's own"
    );
    let (st, j) = w.put(w.other, json!({ "density": "comfortable" })).await;
    assert_eq!(
        (st, j),
        (StatusCode::OK, json!({ "density": "comfortable" })),
        "the other tenant's own"
    );
    assert_eq!(
        w.get(w.me).await,
        mine,
        "another person's write changed my preferences"
    );
    assert_eq!(w.get(w.colleague).await, json!({ "scheme": "light" }));
    assert_eq!(w.get(w.other).await, json!({ "density": "comfortable" }));
    // One row per person, each in its own tenant.
    assert_eq!(w.db.count(w.tenant, "user_prefs").await, 2);
    assert_eq!(w.db.count(w.other_tenant, "user_prefs").await, 1);
    w.done().await;
}

/// The same person in another tenant (one account, two agencies) is a different owner there: from that tenant they
/// read none of their first tenant's preferences and change none of them. Only the tenant keeps the two apart here,
/// so this is the case another tenant's isolation alone answers for. The request never names the owner: a body
/// that tries is refused as a key that is not kept.
#[tokio::test]
async fn the_same_person_in_another_tenant_reads_and_changes_nothing_here() {
    let Some(w) = world().await else { return };
    w.put(w.me, json!({ "scheme": "dark" })).await;
    let third = TenantId(Uuid::new_v4());
    w.db.add_tenant(third, true).await;
    let site = Uuid::new_v4();
    w.db.add_org(third, &[(site, None)]).await;
    w.db.bootstrap_member(third, ActorId(w.me), site, "manager", &[])
        .await;
    let tok = w.s.auth.issue(third, ActorId(w.me), 3600).unwrap();
    let send = |method: &str, body: Option<J>| {
        let mut b = Request::builder()
            .method(method)
            .uri(PATH)
            .header("authorization", format!("Bearer {tok}"));
        let req = match body {
            None => b.body(Body::empty()).unwrap(),
            Some(j) => {
                b = b.header("content-type", "application/json");
                b.body(Body::from(j.to_string())).unwrap()
            }
        };
        let s = w.s.clone();
        async move {
            let resp = app(s).oneshot(req).await.unwrap();
            let st = resp.status();
            let bytes = resp.into_body().collect().await.unwrap().to_bytes();
            (st, serde_json::from_slice::<J>(&bytes).unwrap_or(J::Null))
        }
    };
    let (st, j) = send("GET", None).await;
    assert_eq!(
        (st, j),
        (StatusCode::OK, json!({})),
        "the same person reads another tenant's preferences"
    );
    let (st, j) = send("PUT", Some(json!({ "scheme": "light" }))).await;
    assert_eq!((st, j), (StatusCode::OK, json!({ "scheme": "light" })));
    assert_eq!(
        w.get(w.me).await,
        json!({ "scheme": "dark" }),
        "a write from another tenant changed this tenant's preferences"
    );
    assert_eq!(w.db.count(w.tenant, "user_prefs").await, 1);
    assert_eq!(w.db.count(third, "user_prefs").await, 1);
    // The owner is the session's actor: a request naming one is refused, and nothing changes.
    for key in ["owner_id", "tenant_id", "id"] {
        let (st, j) = w.put(w.me, json!({ key: w.colleague.to_string() })).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some("prefs.not_kept")),
            "the request named the {key}: {j}"
        );
    }
    assert_eq!(w.get(w.me).await, json!({ "scheme": "dark" }));
    w.done().await;
}

/// Nobody reads or changes preferences while acting for someone: neither the subject's nor their own under the
/// subject's name. Without the header the same person reads their own.
#[tokio::test]
async fn nobody_reads_prefs_while_acting_for_someone() {
    let Some(w) = world().await else { return };
    w.put(w.me, json!({ "scheme": "dark" })).await;
    w.s.kernel
        .create(
            &RequestCtx::user(w.tenant, ActorId(w.admin)),
            "delegations",
            Record::from([
                ("actor_id".to_string(), Value::Uuid(w.colleague)),
                ("subject_id".to_string(), Value::Uuid(w.me)),
                ("org_unit_id".to_string(), Value::Uuid(w.site)),
                ("until".to_string(), Value::Null),
            ]),
        )
        .await
        .expect("delegation");
    for (method, body) in [("GET", None), ("PUT", Some(json!({ "scheme": "light" })))] {
        let (st, j) = w.call(method, w.colleague, Some(w.me), body).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (StatusCode::FORBIDDEN, Some("access.forbidden")),
            "{method} acting for me: {j}"
        );
    }
    assert_eq!(w.get(w.me).await, json!({ "scheme": "dark" }), "unchanged");
    assert_eq!(
        w.get(w.colleague).await,
        json!({}),
        "their own, without the header"
    );
    w.done().await;
}

/// Only kept keys with text values, within `prefs.max_bytes`; a refused change changes nothing; a stored key
/// that is no longer kept is not served and is dropped by the next write.
#[tokio::test]
async fn only_kept_keys_within_the_size_are_kept() {
    let Some(w) = world().await else { return };
    w.put(w.me, json!({ "scheme": "dark" })).await;
    for (change, code) in [
        (json!({ "filter": "level=high" }), "prefs.not_kept"),
        (json!({ "scheme.": "x" }), "prefs.not_kept"),
        (json!({ "list_layout.Page": "x" }), "prefs.not_kept"),
        (json!({ "scheme": 1 }), "prefs.bad_value"),
        (json!({ "scheme": { "a": "b" } }), "prefs.bad_value"),
        (json!(["scheme"]), "field.wrong_type"),
    ] {
        let (st, j) = w.put(w.me, change.clone()).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some(code)),
            "an unkept or bad key is refused as {code}: {change}: {j}"
        );
    }
    // 4096 bytes at most (the default): twenty one-list choices of 200 characters do not fit.
    let big: serde_json::Map<String, J> = (0..20)
        .map(|i| (format!("list_layout.l{i}"), J::String("c".repeat(200))))
        .collect();
    let (st, j) = w.put(w.me, J::Object(big)).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("prefs.too_large")),
        "a set over prefs.max_bytes is kept: {j}"
    );
    assert_eq!(
        w.get(w.me).await,
        json!({ "scheme": "dark" }),
        "a refused change changed nothing"
    );
    // A key stored when it was kept, no longer kept now.
    w.db.exec(&format!(
        "UPDATE user_prefs SET prefs = prefs || '{{\"old_choice\": \"x\"}}' WHERE owner_id = '{}'",
        w.me
    ))
    .await;
    assert_eq!(
        w.get(w.me).await,
        json!({ "scheme": "dark" }),
        "a key no longer kept is served"
    );
    w.put(w.me, json!({ "density": "compact" })).await;
    let stored: String = {
        let n =
            w.db.scalar(&format!(
                "SELECT count(*) FROM user_prefs WHERE owner_id = '{}' AND prefs ? 'old_choice'",
                w.me
            ))
            .await;
        n.to_string()
    };
    assert_eq!(stored, "0", "the next write drops a key no longer kept");
    w.done().await;
}

/// k-deploy-refresh: `GET /v1/me/client` answers the oldest app version the platform serves, per platform (every
/// version until it is set); nobody reads it acting for me.
#[tokio::test]
async fn the_oldest_app_versions_are_the_platforms_and_never_read_for_someone() {
    let Some(w) = world().await else { return };
    const CLIENT: &str = "/v1/me/client";
    let (st, mine) = w.call_at("GET", CLIENT, w.me, None, None).await;
    assert_eq!(
        (st, mine),
        (
            StatusCode::OK,
            json!({ "min_version": { "web": "0.0.0", "ios": "0.0.0", "android": "0.0.0" } })
        ),
        "VERSION: THE PLATFORM'S OLDEST VERSIONS"
    );
    w.db.exec(
        "INSERT INTO platform_operators (id, issuer, subject, email, role) VALUES \
         (gen_random_uuid(), 'https://id.example.test', 'op', 'op@example.test', 'platform_admin')",
    )
    .await;
    let by =
        w.s.kernel
            .operator_sign_in("https://id.example.test", "op")
            .await
            .expect("operator");
    let change = kernel::platform::values::PlatformValuesChange {
        version: 0,
        values: [(
            "client.min_version".to_string(),
            Some(json!(["web=2.1.0", "android=1.4.0"])),
        )]
        .into(),
        reason: "the old apps go".into(),
    };
    w.s.kernel
        .set_platform_values(&by, &change)
        .await
        .expect("set");
    let (_, now) = w.call_at("GET", CLIENT, w.me, None, None).await;
    assert_eq!(
        now,
        json!({ "min_version": { "web": "2.1.0", "ios": "0.0.0", "android": "1.4.0" } }),
        "VERSION: A PLATFORM'S OLDEST VERSION IS NOT THE ONE SET"
    );
    w.s.kernel
        .create(
            &RequestCtx::user(w.tenant, ActorId(w.admin)),
            "delegations",
            Record::from([
                ("actor_id".to_string(), Value::Uuid(w.colleague)),
                ("subject_id".to_string(), Value::Uuid(w.me)),
                ("org_unit_id".to_string(), Value::Uuid(w.site)),
                ("until".to_string(), Value::Null),
            ]),
        )
        .await
        .expect("delegation");
    let (st, j) = w
        .call_at("GET", CLIENT, w.colleague, Some(w.me), None)
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("access.forbidden")),
        "VERSION: READ WHILE ACTING FOR SOMEONE: {j}"
    );
    w.done().await;
}

/// k-offline-queue: `GET /v1/me/offline` answers what my phone may do without network, my agency's settings (the
/// pack's forms, the platform's days and queue); another agency's own value is theirs; nobody reads it acting for me.
#[tokio::test]
async fn offline_settings_are_my_agencys_and_never_read_for_someone() {
    let Some(w) = world().await else { return };
    const OFF: &str = "/v1/me/offline";
    let (st, mine) = w.call_at("GET", OFF, w.me, None, None).await;
    assert_eq!(st, StatusCode::OK, "{mine}");
    assert_eq!(
        mine,
        json!({ "forms": ["participation", "report_section", "report_score", "session_feedback"], "keep_days": 3, "queue_max": 50, "replay_window_minutes": 1440 }),
        "OFFLINE: MY AGENCY'S SETTINGS"
    );
    w.db.exec(&format!(
        "INSERT INTO config_values (tenant_id, id, key, value) VALUES ('{}', '{}', 'offline.forms', '[]'::jsonb);",
        w.other_tenant.0,
        Uuid::new_v4(),
    ))
    .await;
    let (st, theirs) = w.call_at("GET", OFF, w.other, None, None).await;
    assert_eq!(
        (st, &theirs["forms"]),
        (StatusCode::OK, &json!([])),
        "{theirs}"
    );
    assert_eq!(
        w.call_at("GET", OFF, w.me, None, None).await.1,
        mine,
        "another agency's value is theirs"
    );
    w.s.kernel
        .create(
            &RequestCtx::user(w.tenant, ActorId(w.admin)),
            "delegations",
            Record::from([
                ("actor_id".to_string(), Value::Uuid(w.colleague)),
                ("subject_id".to_string(), Value::Uuid(w.me)),
                ("org_unit_id".to_string(), Value::Uuid(w.site)),
                ("until".to_string(), Value::Null),
            ]),
        )
        .await
        .expect("delegation");
    let (st, j) = w.call_at("GET", OFF, w.colleague, Some(w.me), None).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("access.forbidden")),
        "OFFLINE: READ WHILE ACTING FOR SOMEONE: {j}"
    );
    w.done().await;
}
