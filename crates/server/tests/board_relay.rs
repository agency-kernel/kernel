//! Row k-call-whiteboard: an accepted board change goes to the call through the LiveKit server API (one reliable
//! `SendData` message on the `board` topic, to that session's room only); a refused one tells the call nothing. Who
//! reads and draws is `planning_server.rs` (`board_drawn_by_the_animator_and_the_one_they_let`); this file holds one
//! test because the video provider is set once per process. It also holds the hands (row k-call-controls) and the
//! chat notice (row k-call-chat-trace, part 2), told the same way.
#![cfg(feature = "testkit")]

use std::sync::{Arc, Mutex};

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use base64::Engine as _;
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, TenantId, Uuid, Value};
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
    let admin = s.auth.issue(tenant, ActorId(admin), 3600).unwrap();
    Some((
        db,
        W {
            s,
            tenant,
            site,
            admin,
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

/// A fake LiveKit server API: records every call (method, token, body) and answers 200.
async fn fake() -> (Arc<Mutex<Vec<(String, String, J)>>>, String) {
    let calls: Arc<Mutex<Vec<(String, String, J)>>> = Arc::default();
    let rec = calls.clone();
    let app = axum::Router::new().route(
        "/twirp/livekit.RoomService/{method}",
        axum::routing::post(
            move |axum::extract::Path(method): axum::extract::Path<String>,
                  h: axum::http::HeaderMap,
                  body: String| {
                let rec = rec.clone();
                async move {
                    let auth = h
                        .get("authorization")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("")
                        .to_string();
                    rec.lock().unwrap().push((
                        method,
                        auth,
                        serde_json::from_str(&body).unwrap_or(J::Null),
                    ));
                    StatusCode::OK
                }
            },
        ),
    );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (calls, url)
}

#[tokio::test]
async fn a_board_change_goes_to_its_call_and_a_refused_one_does_not() {
    let (calls, url) = fake().await;
    server::api::video::configure(adapter_video::livekit::LiveKitConfig {
        url,
        api_key: KEY.into(),
        api_secret: SECRET.into(),
    })
    .expect("the provider set before any request");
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
    let child = uuid(
        &w.ok(
            "/test/scenarios/family_with_child",
            json!({ "site": w.site }),
        )
        .await["child"],
    );
    let occ = w
        .ok(
            "/v1/occurrences",
            json!({ "site_id": w.site, "provider_id": tutor, "beneficiary_id": child, "title": "Maths",
                    "starts_at": "2026-12-01T16:00:00Z", "ends_at": "2026-12-01T17:00:00Z" }),
        )
        .await;
    let occ = uuid(&occ["id"]);
    let room = format!("{}_{}", w.tenant.0.simple(), occ.simple());
    w.room(occ, &format!("livekit:{room}")).await;
    at("2026-12-01T16:00:00Z").await;
    calls.lock().unwrap().clear();
    let stroke = json!({ "color": 2, "width": 1, "points": [10, 20, 30, 40] });
    let (st, _, j) = w
        .req(
            &format!("/v1/occurrences/{occ}/board/strokes"),
            &tok(child),
            Some(stroke.clone()),
        )
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{j}");
    assert!(
        calls.lock().unwrap().is_empty(),
        "A REFUSED STROKE IS TOLD TO THE CALL"
    );
    let (st, _, j) = w
        .req(
            &format!("/v1/occurrences/{occ}/board/strokes"),
            &tok(tutor),
            Some(stroke),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let sent = calls.lock().unwrap().clone();
    assert_eq!(sent.len(), 1, "THE CALL IS NOT TOLD: {sent:?}");
    let (method, auth, body) = &sent[0];
    assert_eq!(method, "SendData");
    assert_eq!(
        (&body["room"], &body["topic"], &body["kind"]),
        (&json!(room), &json!("board"), &json!("RELIABLE")),
        "{body}"
    );
    let data = base64::engine::general_purpose::STANDARD
        .decode(body["data"].as_str().unwrap())
        .unwrap();
    assert_eq!(
        serde_json::from_slice::<J>(&data).unwrap(),
        json!({ "t": "stroke", "n": 1,
                "stroke": { "by": tutor, "color": 2, "width": 1, "points": [10, 20, 30, 40] } }),
        "THE CALL IS TOLD SOMETHING ELSE THAN THE STROKE"
    );
    let t = claims(auth.strip_prefix("Bearer ").unwrap());
    assert_eq!(
        t["video"],
        json!({ "room": room, "roomAdmin": true }),
        "{t}"
    );
    calls.lock().unwrap().clear();
    let (st, _, _) = w
        .req(
            &format!("/v1/occurrences/{occ}/board/clear"),
            &tok(tutor),
            Some(json!({})),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let sent = calls.lock().unwrap().clone();
    let data = base64::engine::general_purpose::STANDARD
        .decode(sent[0].2["data"].as_str().unwrap())
        .unwrap();
    assert_eq!(
        serde_json::from_slice::<J>(&data).unwrap(),
        json!({ "t": "clear", "n": 0 })
    );
    // the participants' tokens cannot send to the room: only the server tells the call
    let (st, _, j) = w
        .req(&format!("/v1/occurrences/{occ}/join"), &tok(child), None)
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        claims(j["room"]["token"].as_str().unwrap())["video"]["canPublishData"],
        json!(false),
        "A PAGE SENDS TO THE CALL PAST THE BOARD'S CHECKS"
    );

    // Row k-call-controls: the join answer says which controls this person gets (the pack turns all six on for the
    // people of a session) and the hands raised now; a raised hand goes to the call the same way as the board.
    assert_eq!(
        (
            &j["room"]["controls"],
            &j["room"]["backgrounds"],
            &j["room"]["hands"]
        ),
        (
            &json!([
                "raise_hand",
                "people",
                "noise_reduction",
                "devices",
                "background",
                "mic_boost"
            ]),
            &json!([]),
            &json!([])
        ),
        "THE JOIN ANSWER DOES NOT SAY WHICH CONTROLS: {j}"
    );
    calls.lock().unwrap().clear();
    let (st, _, j) = w
        .req(
            &format!("/v1/occurrences/{occ}/hand"),
            &tok(child),
            Some(json!({ "up": true })),
        )
        .await;
    assert_eq!((st, &j["hands"]), (StatusCode::OK, &json!([child])), "{j}");
    let version = j["version"].clone();
    assert!(version.as_i64().is_some(), "{j}");
    let sent = calls.lock().unwrap().clone();
    assert_eq!(sent.len(), 1, "THE CALL IS NOT TOLD OF THE HAND: {sent:?}");
    assert_eq!(
        (&sent[0].2["room"], &sent[0].2["topic"]),
        (&json!(room), &json!("hands")),
        "THE HAND GOES TO THE CALL ON ANOTHER TOPIC: {:?}",
        sent[0]
    );
    let data = base64::engine::general_purpose::STANDARD
        .decode(sent[0].2["data"].as_str().unwrap())
        .unwrap();
    assert_eq!(
        serde_json::from_slice::<J>(&data).unwrap(),
        json!({ "t": "hands", "hands": [child], "version": version }),
        "THE CALL IS TOLD SOMETHING ELSE THAN THE HANDS"
    );
    let (st, _, j) = w
        .req(&format!("/v1/occurrences/{occ}/join"), &tok(tutor), None)
        .await;
    assert_eq!(
        (st, &j["room"]["hands"], &j["room"]["hands_version"]),
        (StatusCode::OK, &json!([child]), &version),
        "A PERSON JOINING LATE DOES NOT SEE THE RAISED HAND: {j}"
    );

    // Row k-call-chat-trace, part 2: a chat message sent is told to the call on the `chat` topic, its id and time
    // only (never its text); a refused one tells nothing.
    calls.lock().unwrap().clear();
    let chat = format!("/v1/occurrences/{occ}/chat");
    let (st, _, j) = w
        .req(&chat, &tok(child), Some(json!({ "body": "   " })))
        .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{j}");
    assert!(
        calls.lock().unwrap().is_empty(),
        "A REFUSED CHAT MESSAGE IS TOLD TO THE CALL"
    );
    let (st, _, j) = w
        .req(&chat, &tok(child), Some(json!({ "body": "a secret" })))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let sent = calls.lock().unwrap().clone();
    assert_eq!(
        sent.len(),
        1,
        "THE CALL IS NOT TOLD OF THE MESSAGE: {sent:?}"
    );
    assert_eq!(
        (
            &sent[0].0,
            &sent[0].2["room"],
            &sent[0].2["topic"],
            &sent[0].2["kind"]
        ),
        (
            &"SendData".to_string(),
            &json!(room),
            &json!("chat"),
            &json!("RELIABLE")
        ),
        "THE MESSAGE GOES TO THE CALL ON ANOTHER TOPIC OR ROOM: {:?}",
        sent[0]
    );
    let data = base64::engine::general_purpose::STANDARD
        .decode(sent[0].2["data"].as_str().unwrap())
        .unwrap();
    assert_eq!(
        serde_json::from_slice::<J>(&data).unwrap(),
        json!({ "t": "message", "id": j["id"], "sent_at": j["sent_at"] }),
        "THE CALL IS TOLD SOMETHING ELSE THAN THE MESSAGE'S ID AND TIME"
    );
}
