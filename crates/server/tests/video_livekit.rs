//! Row f-video-livekit: the join route of a session whose room is a LiveKit room answers the LiveKit server and a
//! token of the caller's own, for that room only, until the join window closes; never a page link, never cached.
//! Everything else about the join route (who, when, which sessions) is `planning_server.rs`
//! (`join_link_only_for_a_participant_inside_the_window`). The video provider is set once per process (`provider`,
//! shared by this file's tests). Watching a call (row k-call-guests) needs the provider too, so it is here.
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

const KEY: &str = "test-key";
const SECRET: &str = "test-secret-at-least-32-bytes-long-0123";

struct W {
    s: Shared,
    tenant: TenantId,
    net: Uuid,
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
    provider();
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
            net,
            site,
            admin,
            admin_id,
        },
    ))
}

/// Sets the LiveKit provider once for this process, before the server's first use of it (it reads the environment
/// otherwise).
fn provider() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        server::api::video::configure(adapter_video::livekit::LiveKitConfig {
            url: "http://127.0.0.1:9".into(),
            api_key: KEY.into(),
            api_secret: SECRET.into(),
        })
        .expect("the provider set before any request");
    });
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
    provider();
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

/// Row k-call-guests (G-TRI-LK-5): staff in scope watch a session's call with a token that publishes nothing, each
/// watch recorded before the token is given; who may watch is the agency's (`video.watch.roles`, nobody by default),
/// and whether the call is shown the watcher (`video.watch.shown`, on by default).
#[tokio::test]
async fn staff_in_scope_watch_a_call_and_each_watch_is_recorded() {
    let Some((db, w)) = world().await else {
        return;
    };
    let tok = |a: Uuid| w.s.auth.issue(w.tenant, ActorId(a), 3600).unwrap();
    let at = |t: &str| w.ok("/test/clock", json!({ "set": t }));
    let admin_ctx = RequestCtx::user(w.tenant, ActorId(w.admin_id));
    at("2026-12-01T10:00:00Z").await;
    let tutor = uuid(
        &w.ok("/test/scenarios/provider_ready", json!({ "site": w.site }))
            .await["tutor"],
    );
    let child = uuid(
        &w.ok(
            "/test/scenarios/family_with_child",
            json!({ "site": w.site }),
        )
        .await["child"],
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
    let cancelled = occ("2027-02-01T18:00:00Z", "2027-02-01T19:00:00Z").await;
    w.room(
        cancelled,
        &format!("livekit:{}_{}", w.tenant.0.simple(), cancelled.simple()),
    )
    .await;
    // a room that is a page, not a LiveKit room: a watcher's token cannot be made for it
    let paged = occ("2027-02-01T15:00:00Z", "2027-02-01T15:40:00Z").await;
    w.room(paged, "https://video.example.test/room").await;
    w.ok(
        &format!("/v1/commands/occurrences/{cancelled}/cancel"),
        json!({ "inputs": { "reason": "site_closed" } }),
    )
    .await;
    let watch = |id: Uuid, who: Uuid| {
        let path = format!("/v1/occurrences/{id}/watch");
        let t = tok(who);
        let w = &w;
        async move { w.req(&path, &t, None).await }
    };
    let traces = |id: Uuid, who: Uuid| {
        let path = format!("/v1/occurrences/{id}/watches");
        let t = tok(who);
        let w = &w;
        async move { w.req(&path, &t, None).await }
    };
    let unknown = watch(Uuid::now_v7(), w.admin_id).await;
    assert_eq!(unknown.0, StatusCode::NOT_FOUND, "{unknown:?}");

    at("2027-02-01T15:50:00Z").await;
    // nobody watches until the agency says who
    assert_eq!(
        watch(o, w.admin_id).await,
        unknown,
        "A CALL IS WATCHED WITHOUT A WATCH ROLE SET"
    );
    assert_eq!(
        traces(o, w.admin_id).await.0,
        StatusCode::NOT_FOUND,
        "WATCHES READ WITHOUT A WATCH ROLE SET: traces"
    );
    w.s.kernel
        .set_tenant_setting(&admin_ctx, "video.watch.roles", json!(["coordinator"]))
        .await
        .unwrap();
    // before the window: when it opens, and no trace
    at("2027-02-01T10:00:00Z").await;
    let (st, cache, j) = watch(o, w.admin_id).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(cache.as_deref(), Some("no-store"));
    assert_eq!(
        j,
        json!({ "opens_at": "2027-02-01T15:50:00Z" }),
        "WATCHED BEFORE THE WINDOW: {j}"
    );
    let (st, _, j) = traces(o, w.admin_id).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        j["items"],
        json!([]),
        "A WATCH RECORDED BEFORE THE WINDOW: {j}"
    );

    at("2027-02-01T15:50:00Z").await;
    let (st, cache, j) = watch(o, w.admin_id).await;
    assert_eq!(st, StatusCode::OK, "staff in scope watch the call: {j}");
    assert_eq!(
        cache.as_deref(),
        Some("no-store"),
        "WATCH TOKEN CACHEABLE: {cache:?}"
    );
    assert_eq!(j["room"]["watcher"], json!(true), "{j}");
    assert_eq!(j["room"]["shown"], json!(true), "{j}");
    assert_eq!(j["closes_at"], json!("2027-02-01T17:15:00Z"), "{j}");
    let c = claims(j["room"]["token"].as_str().expect("a token"));
    assert_eq!(c["sub"], json!(w.admin_id.to_string()), "{c}");
    assert_eq!(
        c["video"],
        json!({ "room": name, "roomJoin": true, "canPublish": false, "canSubscribe": true, "canPublishData": false, "canPublishSources": [] }),
        "A WATCHER CAN SPEAK OR SHOW IN THE CALL: {c}"
    );
    assert_eq!(
        c["attributes"],
        json!({ "role": "watcher" }),
        "THE CALL IS NOT TOLD SOMEONE WATCHES: {c}"
    );
    // a staff pass: short, never renewed by itself (the watcher asks again)
    let pass = chrono::DateTime::parse_from_rfc3339("2027-02-01T16:00:00Z").unwrap();
    assert_eq!(
        c["exp"],
        json!(pass.timestamp()),
        "WATCH PASS NOT SHORT: {c}"
    );
    assert_eq!(
        j["room"]["expires_at"],
        json!("2027-02-01T16:00:00Z"),
        "{j}"
    );
    let (_, _, j) = traces(o, w.admin_id).await;
    assert_eq!(
        j["items"],
        json!([{ "watcher_id": w.admin_id, "watched_at": "2027-02-01T15:50:00Z", "shown": true }]),
        "A WATCH LEFT NO TRACE: {j}"
    );
    // no token for a page link, and so no trace
    assert_eq!(
        watch(paged, w.admin_id).await,
        unknown,
        "a page link is not watched"
    );
    let (_, _, j) = traces(paged, w.admin_id).await;
    assert_eq!(
        j["items"],
        json!([]),
        "A WATCH WITHOUT A TOKEN LEFT A TRACE: {j}"
    );
    // an agency that does not show watchers: hidden in the call, and the trace says so
    w.s.kernel
        .set_tenant_setting(&admin_ctx, "video.watch.shown", json!(false))
        .await
        .unwrap();
    at("2027-02-01T16:30:00Z").await;
    let (st, _, j) = watch(o, w.admin_id).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(j["room"]["shown"], json!(false), "{j}");
    let c = claims(j["room"]["token"].as_str().expect("a token"));
    assert_eq!(
        c["video"]["hidden"],
        json!(true),
        "A WATCHER THE AGENCY HIDES IS SHOWN: {c}"
    );
    assert_eq!(c["video"]["canPublish"], json!(false), "{c}");
    let (_, _, j) = traces(o, w.admin_id).await;
    assert_eq!(
        j["items"],
        json!([
            { "watcher_id": w.admin_id, "watched_at": "2027-02-01T16:30:00Z", "shown": false },
            { "watcher_id": w.admin_id, "watched_at": "2027-02-01T15:50:00Z", "shown": true },
        ]),
        "A HIDDEN WATCH IS NOT RECORDED AS HIDDEN: {j}"
    );
    // always as themself (review rev6 #163): a coordinator acting for the pupil by delegation watches under their own
    // name; the token and the trace never name the child
    w.s.kernel
        .create(
            &admin_ctx,
            "delegations",
            Record::from([
                ("actor_id".into(), Value::Uuid(w.admin_id)),
                ("subject_id".into(), Value::Uuid(child)),
                ("org_unit_id".into(), Value::Uuid(w.site)),
            ]),
        )
        .await
        .unwrap();
    at("2027-02-01T16:40:00Z").await;
    let (st, _, j) = w
        .req_as(
            &format!("/v1/occurrences/{o}/watch"),
            &tok(w.admin_id),
            Some(child),
        )
        .await;
    assert_eq!(
        st,
        StatusCode::OK,
        "a coordinator acting for the pupil watches: {j}"
    );
    let c = claims(j["room"]["token"].as_str().expect("a token"));
    assert_eq!(
        c["sub"],
        json!(w.admin_id.to_string()),
        "WATCH TOKEN NOT THE SIGNED-IN PERSON'S, acting for the pupil: {c}"
    );
    let (_, _, j) = traces(o, w.admin_id).await;
    assert_eq!(
        j["items"][0],
        json!({ "watcher_id": w.admin_id, "watched_at": "2027-02-01T16:40:00Z", "shown": false }),
        "WATCH TRACE NOT THE SIGNED-IN PERSON'S, acting for the pupil: {j}"
    );
    // a coordinator of another site of the network: the session is not in their scope
    let elsewhere = Uuid::new_v4();
    db.add_org(w.tenant, &[(elsewhere, Some(w.net))]).await;
    let outsider = Uuid::new_v4();
    db.bootstrap_member(
        w.tenant,
        ActorId(outsider),
        elsewhere,
        "coordinator",
        &[elsewhere],
    )
    .await;
    // the participants do not watch (no watch role), nor do staff out of scope
    for (who, why) in [
        (tutor, "A PARTICIPANT WATCHES WITHOUT A WATCH ROLE"),
        (outsider, "A CALL IS WATCHED BY STAFF OUT OF SCOPE"),
    ] {
        assert_eq!(watch(o, who).await, unknown, "{why}");
        assert_eq!(
            traces(o, who).await.0,
            StatusCode::NOT_FOUND,
            "{why}: traces"
        );
    }
    // after the window, from closes_at exactly: no watching, so no trace, and the traces stay
    at("2027-02-01T17:15:00Z").await;
    assert_eq!(
        watch(o, w.admin_id).await,
        unknown,
        "WATCHED AT THE END OF THE WINDOW"
    );
    let (_, _, j) = traces(o, w.admin_id).await;
    assert_eq!(
        j["items"].as_array().map(Vec::len),
        Some(3),
        "A WATCH AT THE END OF THE WINDOW LEFT A TRACE: {j}"
    );
    at("2027-02-01T17:16:00Z").await;
    assert_eq!(
        watch(o, w.admin_id).await,
        unknown,
        "WATCHED AFTER THE WINDOW"
    );
    let (st, _, j) = traces(o, w.admin_id).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        j["items"].as_array().map(Vec::len),
        Some(3),
        "WATCHED AFTER THE WINDOW (a watch recorded): {j}"
    );
    // a cancelled session is not watched, inside its window too
    at("2027-02-01T17:50:00Z").await;
    assert_eq!(
        watch(cancelled, w.admin_id).await,
        unknown,
        "A CANCELLED SESSION IS WATCHED"
    );
}
