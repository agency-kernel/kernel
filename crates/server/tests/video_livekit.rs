//! Row f-video-livekit: the join route of a session whose room is a LiveKit room answers the LiveKit server and a
//! token of the caller's own, for that room only, until the join window closes; never a page link, never cached.
//! Everything else about the join route (who, when, which sessions) is `planning_server.rs`
//! (`join_link_only_for_a_participant_inside_the_window`); this file holds one test because the video provider is
//! set once per process.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, RequestCtx, TenantId, Uuid, Value};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

const KEY: &str = "test-key";
const SECRET: &str = "test-secret-at-least-32-bytes-long-0123";

struct W {
    s: Shared,
    tenant: TenantId,
    site: Uuid,
    admin: String,
    admin_id: Uuid,
}

impl W {
    async fn req(&self, path: &str, tok: &str, body: Option<J>) -> (StatusCode, Option<String>, J) {
        let b = Request::builder()
            .method(if body.is_some() { "POST" } else { "GET" })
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
        let st = resp.status();
        let cache = resp
            .headers()
            .get("cache-control")
            .map(|v| v.to_str().unwrap().to_string());
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, cache, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    /// A GET as `tok`, acting for `subject` when given (the `x-acting-for` header).
    async fn req_as(
        &self,
        path: &str,
        tok: &str,
        subject: Option<Uuid>,
    ) -> (StatusCode, Option<String>, J) {
        let mut b = Request::builder()
            .method("GET")
            .uri(path)
            .header("authorization", format!("Bearer {tok}"));
        if let Some(a) = subject {
            b = b.header("x-acting-for", a.to_string());
        }
        let resp = app(self.s.clone())
            .oneshot(b.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let st = resp.status();
        let cache = resp
            .headers()
            .get("cache-control")
            .map(|v| v.to_str().unwrap().to_string());
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, cache, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    async fn ok(&self, path: &str, body: J) -> J {
        let (st, _, j) = self.req(path, &self.admin.clone(), Some(body)).await;
        assert!(st.is_success(), "POST {path}: {st} {j}");
        j
    }

    /// Stores a room record for `occurrence` the way the module does (as the flow principal).
    async fn room(&self, occurrence: Uuid, link: &str) {
        let r: kernel_api::Record = [
            ("id".to_string(), Value::Uuid(Uuid::now_v7())),
            ("occurrence_id".to_string(), Value::Uuid(occurrence)),
            (
                "room_id".to_string(),
                Value::Text(link.trim_start_matches("livekit:").into()),
            ),
            ("join_url".to_string(), Value::Text(link.into())),
        ]
        .into_iter()
        .collect();
        let flow = kernel_api::RequestCtx::system(self.tenant, kernel_api::Cause::Flow);
        kernel_api::Records::create(self.s.kernel.as_ref(), &flow, "occurrence_rooms", r)
            .await
            .expect("a room record");
    }
}

fn uuid(j: &J) -> Uuid {
    Uuid::parse_str(j.as_str().unwrap_or_else(|| panic!("not a uuid: {j}"))).unwrap()
}

async fn world() -> Option<(TestDb, W)> {
    let db = TestDb::new().await?;
    let m = manifest::tutoring();
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org(tenant, &[(net, None), (site, Some(net))]).await;
    let admin = Uuid::new_v4();
    db.bootstrap_member(tenant, ActorId(admin), net, "coordinator", &[net])
        .await;
    db.bootstrap_member(tenant, ActorId(admin), net, "test_admin", &[])
        .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let base = db.kernel_on(clock.clone(), m);
    let s = Arc::new(AppState {
        kernel: Arc::new(
            server::edge::widest_rates(m)
                .into_iter()
                .fold(base, |k, (key, v)| k.with_platform_setting(key, v).unwrap()),
        ),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: m,
        occurrence_blueprint: Arc::new(m.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    let admin_id = admin;
    let admin = s.auth.issue(tenant, ActorId(admin), 3600).unwrap();
    Some((
        db,
        W {
            s,
            tenant,
            site,
            admin,
            admin_id,
        },
    ))
}

fn claims(token: &str) -> J {
    let mut v = jsonwebtoken::Validation::new(jsonwebtoken::Algorithm::HS256);
    // the test clock is not the system's: the expiry is compared below
    v.validate_exp = false;
    v.required_spec_claims.clear();
    jsonwebtoken::decode::<J>(
        token,
        &jsonwebtoken::DecodingKey::from_secret(SECRET.as_bytes()),
        &v,
    )
    .unwrap_or_else(|e| panic!("a token signed with the LiveKit secret: {e}"))
    .claims
}

#[tokio::test]
async fn a_livekit_room_is_joined_with_a_token_of_ones_own() {
    // Before the server's first use of it (it reads the environment otherwise).
    server::api::video::configure(adapter_video::livekit::LiveKitConfig {
        url: "http://127.0.0.1:9".into(),
        api_key: KEY.into(),
        api_secret: SECRET.into(),
    })
    .expect("the provider set before any request");
    let closed = "default-src 'self'; frame-ancestors 'none'; base-uri 'none'; object-src 'none'";
    // the connections first; the wasm part (row k-call-controls) is checked on its own below
    let wasm = "; script-src 'self' 'wasm-unsafe-eval'";
    let csp = |id: Option<&str>| server::ui::page_csp(id).replacen(wasm, "", 1);
    assert_eq!(
        csp(None),
        format!("{closed}; connect-src 'self' ws://127.0.0.1:9 http://127.0.0.1:9"),
        "CALL PAGE CANNOT REACH THE VIDEO SERVICE: the app's pages allow the configured LiveKit server alone"
    );
    assert_eq!(
        csp(Some("https://id.example.test")),
        format!(
            "{closed}; connect-src 'self' https://id.example.test ws://127.0.0.1:9 http://127.0.0.1:9"
        ),
        "CALL PAGE CANNOT REACH THE VIDEO SERVICE WITH A SIGN-IN: the sign-in's policy keeps the LiveKit server"
    );
    // with a video service, the call's background may compile its wasm, right after the closed policy (no script
    // from text, no other script source)
    for id in [None, Some("https://id.example.test")] {
        assert!(
            server::ui::page_csp(id).starts_with(&format!("{closed}{wasm}; connect-src ")),
            "THE CALL'S BACKGROUND CANNOT COMPILE ITS WASM: {}",
            server::ui::page_csp(id)
        );
    }
    let Some((_db, w)) = world().await else {
        return;
    };
    let tok = |a: Uuid| w.s.auth.issue(w.tenant, ActorId(a), 3600).unwrap();
    let at = |t: &str| w.ok("/test/clock", json!({ "set": t }));
    at("2026-12-01T10:00:00Z").await;
    let tutor = uuid(
        &w.ok("/test/scenarios/provider_ready", json!({ "site": w.site }))
            .await["tutor"],
    );
    let family = w
        .ok(
            "/test/scenarios/family_with_child",
            json!({ "site": w.site }),
        )
        .await;
    let (parent, child) = (uuid(&family["parent"]), uuid(&family["child"]));
    let other = uuid(
        &w.ok("/test/scenarios/provider_ready", json!({ "site": w.site }))
            .await["tutor"],
    );
    let occ = |start: &str, end: &str| {
        let body = json!({ "site_id": w.site, "provider_id": tutor, "beneficiary_id": child,
                           "title": "Maths", "starts_at": start, "ends_at": end });
        let w = &w;
        async move { uuid(&w.ok("/v1/occurrences", body).await["id"]) }
    };
    let o = occ("2027-02-01T16:00:00Z", "2027-02-01T17:00:00Z").await;
    let name = format!("{}_{}", w.tenant.0.simple(), o.simple());
    w.room(o, &format!("livekit:{name}")).await;
    // A stored link naming another tenant's room (it cannot be made through the module; the token refuses it anyway).
    let stray = occ("2027-02-02T16:00:00Z", "2027-02-02T17:00:00Z").await;
    w.room(
        stray,
        &format!("livekit:{}_{}", Uuid::new_v4().simple(), stray.simple()),
    )
    .await;
    let join = |id: Uuid, who: Uuid| {
        let path = format!("/v1/occurrences/{id}/join");
        let t = tok(who);
        let w = &w;
        async move { w.req(&path, &t, None).await }
    };
    let unknown = join(Uuid::now_v7(), tutor).await;
    assert_eq!(unknown.0, StatusCode::NOT_FOUND, "{unknown:?}");

    at("2027-02-01T15:50:00Z").await;
    for who in [tutor, child] {
        let (st, cache, j) = join(o, who).await;
        assert_eq!(
            st,
            StatusCode::OK,
            "a participant inside the window joins: {j}"
        );
        assert_eq!(
            cache.as_deref(),
            Some("no-store"),
            "JOIN TOKEN CACHEABLE: {cache:?}"
        );
        assert!(
            j.get("join_url").is_none(),
            "a LiveKit room answered as a page link: {j}"
        );
        assert_eq!(j["room"]["service"], json!("livekit"), "{j}");
        assert_eq!(j["room"]["url"], json!("ws://127.0.0.1:9"), "{j}");
        assert_eq!(j["closes_at"], json!("2027-02-01T17:15:00Z"), "{j}");
        let c = claims(j["room"]["token"].as_str().expect("a token"));
        assert_eq!(
            c["sub"],
            json!(who.to_string()),
            "JOIN TOKEN NOT FOR THE CALLER: {c}"
        );
        assert_eq!(c["iss"], json!(KEY), "{c}");
        assert_eq!(
            c["video"]["room"],
            json!(name),
            "JOIN TOKEN FOR ANOTHER ROOM: {c}"
        );
        assert_eq!(c["video"]["roomJoin"], json!(true), "{c}");
        // Only the session's animator (its provider) may share a screen; the pupil publishes camera and microphone.
        let animator = who == tutor;
        let sources = if animator {
            json!(["camera", "microphone", "screen_share", "screen_share_audio"])
        } else {
            json!(["camera", "microphone"])
        };
        assert_eq!(
            c["video"]["canPublishSources"], sources,
            "SCREEN SHARE NOT THE ANIMATOR'S ALONE: {c}"
        );
        assert_eq!(j["room"]["screen_share"], json!(animator), "{j}");
        assert!(
            c["video"].get("roomCreate").is_none() && c["video"].get("roomAdmin").is_none(),
            "{c}"
        );
        let closes = chrono::DateTime::parse_from_rfc3339("2027-02-01T17:15:00Z").unwrap();
        assert_eq!(
            c["exp"],
            json!(closes.timestamp()),
            "JOIN TOKEN OUTLIVES THE WINDOW: {c}"
        );
        // Row k-call-reconnect: the page renews the token before it ends, and joins again a lost line, at most the
        // declared number of times.
        assert_eq!(
            j["room"]["expires_at"],
            json!("2027-02-01T17:15:00Z"),
            "TOKEN END NOT TOLD: {j}"
        );
        assert_eq!(j["room"]["reconnect"]["attempts"], json!(5), "{j}");
    }
    // A tenant that lowers the number of attempts: the join answer follows.
    w.s.kernel
        .set_tenant_setting(
            &RequestCtx::user(w.tenant, ActorId(w.admin_id)),
            "video.reconnect_attempts",
            json!(1),
        )
        .await
        .unwrap();
    let (_, _, j) = join(o, child).await;
    assert_eq!(
        j["room"]["reconnect"]["attempts"],
        json!(1),
        "RECONNECT ATTEMPTS NOT THE TENANT'S: {j}"
    );
    // Row k-video-join-who: a guardian of the pupil joins under their own name, also when acting for the child; never
    // as the child, and never with a screen to share.
    for acting_for in [None, Some(child)] {
        let (st, _, j) = w
            .req_as(
                &format!("/v1/occurrences/{o}/join"),
                &tok(parent),
                acting_for,
            )
            .await;
        assert_eq!(st, StatusCode::OK, "a guardian of the pupil joins: {j}");
        let c = claims(j["room"]["token"].as_str().expect("a token"));
        assert_eq!(
            c["sub"],
            json!(parent.to_string()),
            "JOIN TOKEN NOT THE SIGNED-IN PERSON'S (acting for {acting_for:?}): {c}"
        );
        assert_eq!(j["room"]["screen_share"], json!(false), "{j}");
        assert_eq!(
            j["room"]["expires_at"],
            json!("2027-02-01T17:15:00Z"),
            "A GUARDIAN GETS A STAFF PASS: {j}"
        );
    }
    // Staff in scope on a meeting they take no part in: a short pass (`video.staff_pass_minutes`), renewed by the
    // page before it ends; the participants keep theirs until the window closes.
    let meeting = {
        let pupil = uuid(
            &w.ok(
                "/test/scenarios/family_with_child",
                json!({ "site": w.site }),
            )
            .await["child"],
        );
        let body = json!({ "site_id": w.site, "provider_id": other, "beneficiary_id": pupil, "kind": "meeting",
                           "title": "Welcome", "starts_at": "2027-02-01T16:00:00Z", "ends_at": "2027-02-01T17:00:00Z" });
        uuid(&w.ok("/v1/occurrences", body).await["id"])
    };
    let mname = format!("{}_{}", w.tenant.0.simple(), meeting.simple());
    w.room(meeting, &format!("livekit:{mname}")).await;
    let (st, _, j) = join(meeting, w.admin_id).await;
    assert_eq!(st, StatusCode::OK, "staff in scope join a meeting: {j}");
    let c = claims(j["room"]["token"].as_str().expect("a token"));
    assert_eq!(c["sub"], json!(w.admin_id.to_string()), "{c}");
    let pass = chrono::DateTime::parse_from_rfc3339("2027-02-01T16:00:00Z").unwrap();
    assert_eq!(
        c["exp"],
        json!(pass.timestamp()),
        "STAFF PASS NOT SHORT: {c}"
    );
    assert_eq!(
        j["room"]["expires_at"],
        json!("2027-02-01T16:00:00Z"),
        "{j}"
    );
    assert_eq!(j["closes_at"], json!("2027-02-01T17:15:00Z"), "{j}");
    let (_, _, j) = join(meeting, other).await;
    assert_eq!(
        j["room"]["expires_at"],
        json!("2027-02-01T17:15:00Z"),
        "A PARTICIPANT GETS A STAFF PASS: {j}"
    );
    // Not a participant, and a link of another tenant's room: as unknown.
    assert_eq!(join(o, other).await, unknown, "not a participant");
    at("2027-02-02T16:30:00Z").await;
    assert_eq!(
        join(stray, tutor).await,
        unknown,
        "JOIN OF ANOTHER TENANT'S ROOM"
    );
    // A staff pass never outlives the window: within 10 minutes of its close, it ends with it.
    at("2027-02-01T17:10:00Z").await;
    let (st, _, j) = join(meeting, w.admin_id).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        j["room"]["expires_at"],
        json!("2027-02-01T17:15:00Z"),
        "STAFF PASS OUTLIVES THE WINDOW: {j}"
    );
    // After the window closes: as unknown.
    at("2027-02-01T17:16:00Z").await;
    assert_eq!(join(o, child).await, unknown, "after the window");
}
