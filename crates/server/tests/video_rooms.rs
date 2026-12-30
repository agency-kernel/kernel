//! Row k-video-rooms-open: every session held by video has its call. A remote session gets its room when it is
//! planned; a session planned without one (a series) gets it at its first join; and each join opens the room again, so
//! a room the video server closed while empty is there when someone joins. An on-site session has no call. The video
//! server here is a stand-in that records what it is asked (`livekit`), set once for this file's process.
#![cfg(feature = "testkit")]

use std::sync::{Arc, Mutex};

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, Records, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

const KEY: &str = "test-key";
const SECRET: &str = "test-secret-at-least-32-bytes-long-0123";

/// The rooms the stand-in video server was asked to open, by name, in order.
static OPENED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The rooms the stand-in video server was asked to tell something (SendData), by name, in order.
static TOLD: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The agency (its id in simple form) whose rooms the stand-in server will not open while it is set: a server down.
static DOWN_FOR: Mutex<Option<String>> = Mutex::new(None);

/// A video server that answers every room call and keeps the names of the rooms it was asked to create.
fn livekit() -> String {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async move {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            tx.send(l.local_addr().unwrap()).unwrap();
            let api = axum::Router::new().route(
                "/twirp/livekit.RoomService/{method}",
                axum::routing::post(
                    |axum::extract::Path(method): axum::extract::Path<String>, body: String| async move {
                        if method == "CreateRoom" {
                            let j: J = serde_json::from_str(&body).unwrap();
                            let name = j["name"].as_str().unwrap().to_string();
                            let down = DOWN_FOR.lock().unwrap().clone();
                            if down.is_some_and(|t| name.starts_with(&t)) {
                                return (axum::http::StatusCode::SERVICE_UNAVAILABLE, "{}");
                            }
                            OPENED.lock().unwrap().push(name);
                        }
                        if method == "SendData" {
                            let j: J = serde_json::from_str(&body).unwrap();
                            TOLD.lock().unwrap().push(j["room"].as_str().unwrap_or_default().to_string());
                        }
                        (axum::http::StatusCode::OK, "{}")
                    },
                ),
            );
            axum::serve(l, api).await.unwrap();
        });
    });
    format!("http://{}", rx.recv().unwrap())
}

fn provider() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        server::api::video::configure(adapter_video::livekit::LiveKitConfig {
            url: livekit(),
            api_key: KEY.into(),
            api_secret: SECRET.into(),
        })
        .expect("the provider set before any request");
    });
}

/// How often the room of `occurrence` in `tenant` was opened.
fn opened(tenant: TenantId, occurrence: Uuid) -> usize {
    let name = format!("{}_{}", tenant.0.simple(), occurrence.simple());
    OPENED
        .lock()
        .unwrap()
        .iter()
        .filter(|n| **n == name)
        .count()
}

fn claims(token: &str) -> J {
    let mut v = jsonwebtoken::Validation::new(jsonwebtoken::Algorithm::HS256);
    v.validate_exp = false;
    v.required_spec_claims.clear();
    jsonwebtoken::decode::<J>(
        token,
        &jsonwebtoken::DecodingKey::from_secret(SECRET.as_bytes()),
        &v,
    )
    .unwrap()
    .claims
}

#[allow(dead_code)] // the same world as video_livekit.rs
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

    async fn ok(&self, path: &str, body: J) -> J {
        let (st, _, j) = self.req(path, &self.admin.clone(), Some(body)).await;
        assert!(st.is_success(), "POST {path}: {st} {j}");
        j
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

impl W {
    /// What `who` is answered when they join `occurrence`: the status and the room their token is for.
    async fn join(&self, occurrence: Uuid, who: Uuid) -> (StatusCode, Option<String>) {
        let tok = self.s.auth.issue(self.tenant, ActorId(who), 3600).unwrap();
        let (st, _, j) = self
            .req(&format!("/v1/occurrences/{occurrence}/join"), &tok, None)
            .await;
        let room = j["room"]["token"]
            .as_str()
            .and_then(|t| claims(t)["video"]["room"].as_str().map(str::to_string));
        (st, room)
    }

    /// A guest's join with `link`: no token, the tenant and the link in the body.
    async fn guest(&self, link: &str) -> (StatusCode, J) {
        let body = json!({ "tenant": self.tenant.0, "link": link }).to_string();
        let req = Request::builder()
            .method("POST")
            .uri("/v1/guest-join")
            .header("content-type", "application/json")
            .body(Body::from(body))
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    /// How many room records `occurrence` has.
    async fn rooms(&self, occurrence: Uuid) -> usize {
        let q = kernel_api::ListQuery::default().filter(
            "occurrence_id",
            kernel_api::Op::Eq,
            kernel_api::Value::Uuid(occurrence),
        );
        let flow = RequestCtx::system(self.tenant, kernel_api::Cause::Flow);
        self.s
            .kernel
            .list(&flow, "occurrence_rooms", q)
            .await
            .unwrap()
            .len()
    }
}

#[tokio::test]
async fn a_remote_session_has_its_call_when_planned_and_each_join_opens_it_again() {
    let Some((_db, w)) = world().await else {
        return;
    };
    w.ok("/test/clock", json!({ "set": "2026-12-01T10:00:00Z" }))
        .await;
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
    let plan = |mode: &str, day: &str| {
        let body = json!({ "site_id": w.site, "provider_id": tutor, "beneficiary_id": child, "title": "Maths",
            "starts_at": format!("{day}T16:00:00Z"), "ends_at": format!("{day}T17:00:00Z"), "delivery_mode": mode });
        let w = &w;
        async move { uuid(&w.ok("/v1/occurrences", body).await["id"]) }
    };
    let remote = plan("remote", "2027-02-01").await;
    let name = format!("{}_{}", w.tenant.0.simple(), remote.simple());
    assert_eq!(
        opened(w.tenant, remote),
        1,
        "A REMOTE SESSION IS PLANNED WITHOUT ITS ROOM"
    );
    assert_eq!(
        w.rooms(remote).await,
        1,
        "THE ROOM OF A REMOTE SESSION IS NOT KEPT"
    );
    let on_site = plan("in_person", "2027-02-03").await;
    assert_eq!(
        opened(w.tenant, on_site),
        0,
        "AN ON-SITE SESSION GETS A ROOM"
    );

    w.ok("/test/clock", json!({ "set": "2027-02-01T15:55:00Z" }))
        .await;
    for n in 1..=2 {
        let (st, room) = w.join(remote, tutor).await;
        assert_eq!(
            (st, room.as_deref()),
            (StatusCode::OK, Some(name.as_str())),
            "THE REMOTE SESSION HAS NO CALL"
        );
        assert_eq!(
            opened(w.tenant, remote),
            1 + n,
            "A JOIN DOES NOT OPEN THE ROOM AGAIN"
        );
    }
    w.ok("/test/clock", json!({ "set": "2027-02-03T15:55:00Z" }))
        .await;
    let (st, _) = w.join(on_site, tutor).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "AN ON-SITE SESSION HAS A CALL");
    assert_eq!(
        opened(w.tenant, on_site),
        0,
        "AN ON-SITE SESSION'S JOIN OPENS A ROOM"
    );
}

#[tokio::test]
async fn a_remote_series_has_its_call_at_each_sessions_first_join() {
    let Some((_db, w)) = world().await else {
        return;
    };
    w.ok("/test/clock", json!({ "set": "2026-12-01T10:00:00Z" }))
        .await;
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
    let period = uuid(&w.ok("/v1/periods", json!({ "org_unit_id": w.site, "kind": "school_year", "name": "2026-2027",
        "starts_on": "2026-09-01", "ends_on": "2027-06-30", "time_zone": "Europe/Paris", "closed_days": [] })).await["id"]);
    let j = w.ok("/v1/series", json!({ "site_id": w.site, "provider_id": tutor, "beneficiary_id": child,
        "period_id": period, "title": "Maths", "starts_at": "2027-02-02T16:00:00Z", "time_zone": "Europe/Paris",
        "rrule": "FREQ=WEEKLY;BYDAY=TU", "duration_minutes": 60, "until_on": "2027-02-16", "delivery_mode": "remote",
        "roster": [{ "party_id": tutor, "role": "provider" }, { "party_id": child, "role": "beneficiary" },
            { "party_id": w.admin_id, "role": "organiser" }] })).await;
    let sessions: Vec<Uuid> = j["occurrences"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| uuid(&o["id"]))
        .collect();
    assert_eq!(sessions.len(), 3, "{j}");
    let first = sessions[0];
    w.ok("/test/clock", json!({ "set": "2027-02-02T15:55:00Z" }))
        .await;
    let (st, room) = w.join(first, child).await;
    let name = format!("{}_{}", w.tenant.0.simple(), first.simple());
    assert_eq!(
        (st, room.as_deref()),
        (StatusCode::OK, Some(name.as_str())),
        "A SESSION OF A REMOTE SERIES HAS NO CALL"
    );
    assert!(
        opened(w.tenant, first) >= 1,
        "THE ROOM OF A SERIES SESSION IS NOT OPENED AT ITS JOIN"
    );
    assert_eq!(
        opened(w.tenant, sessions[1]),
        0,
        "A ROOM IS OPENED FOR A SESSION NOBODY JOINS"
    );

    // All of the call is there, not only the join: its chat, a watch, the rating, a guest's join (review rev6 #486).
    w.ok("/test/clock", json!({ "set": "2027-02-02T16:30:00Z" }))
        .await;
    let tok = |a: Uuid| w.s.auth.issue(w.tenant, ActorId(a), 3600).unwrap();
    let admin = RequestCtx::user(w.tenant, ActorId(w.admin_id));
    for (key, v) in [
        ("video.chat.enabled", json!(true)),
        ("video.watch.roles", json!(["coordinator"])),
        ("video.guests.enabled", json!(true)),
    ] {
        w.s.kernel.set_tenant_setting(&admin, key, v).await.unwrap();
    }
    let chat = format!("/v1/occurrences/{first}/chat");
    let (st, _, j) = w.req(&chat, &tok(tutor), None).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "THE CHAT OF A SERIES SESSION IS NOT READ: {j}"
    );
    let (st, _, j) = w
        .req(&chat, &tok(tutor), Some(json!({ "body": "hello" })))
        .await;
    assert!(
        st.is_success() && TOLD.lock().unwrap().contains(&name),
        "THE CHAT OF A SERIES SESSION IS NOT WRITTEN TO ITS CALL: {st} {j}"
    );
    let watch = format!("/v1/occurrences/{first}/watch");
    let (st, _, j) = w.req(&watch, &w.admin, None).await;
    assert_eq!(st, StatusCode::OK, "A SERIES SESSION IS NOT WATCHED: {j}");
    let rating = format!("/v1/occurrences/{first}/rating");
    let (st, _, j) = w
        .req(&rating, &tok(child), Some(json!({ "stars": 4 })))
        .await;
    assert!(st.is_success(), "A SERIES SESSION IS NOT RATED: {st} {j}");
    let links = format!("/v1/occurrences/{first}/guest-links");
    let made = w.ok(&links, json!({})).await;
    let (st, j) = w.guest(made["link"].as_str().unwrap()).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "A GUEST DOES NOT JOIN A SERIES SESSION: {j}"
    );
}

/// While the video server does not answer, a session held by video is planned all the same: its join opens the room.
#[tokio::test]
async fn a_remote_session_is_planned_while_the_video_server_does_not_answer() {
    let Some((_db, w)) = world().await else {
        return;
    };
    w.ok("/test/clock", json!({ "set": "2026-12-01T10:00:00Z" }))
        .await;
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
    *DOWN_FOR.lock().unwrap() = Some(w.tenant.0.simple().to_string());
    let body = json!({ "site_id": w.site, "provider_id": tutor, "beneficiary_id": child, "title": "Maths",
        "starts_at": "2027-03-01T16:00:00Z", "ends_at": "2027-03-01T17:00:00Z", "delivery_mode": "remote" });
    let (st, _, j) = w.req("/v1/occurrences", &w.admin, Some(body)).await;
    *DOWN_FOR.lock().unwrap() = None;
    assert_eq!(
        st,
        StatusCode::CREATED,
        "A REMOTE SESSION IS NOT PLANNED WHILE THE VIDEO SERVER IS DOWN: {j}"
    );
    let o = uuid(&j["id"]);
    assert_eq!(w.rooms(o).await, 0, "a room is kept that was not opened");
    w.ok("/test/clock", json!({ "set": "2027-03-01T15:55:00Z" }))
        .await;
    let (st, room) = w.join(o, child).await;
    let name = format!("{}_{}", w.tenant.0.simple(), o.simple());
    assert_eq!(
        (st, room.as_deref()),
        (StatusCode::OK, Some(name.as_str())),
        "ITS JOIN HAS NO CALL"
    );
    assert!(opened(w.tenant, o) >= 1, "ITS JOIN DOES NOT OPEN THE ROOM");
}
