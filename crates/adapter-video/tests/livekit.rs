//! The LiveKit adapter against a fake LiveKit server API (in process: records every call, answers as told). What
//! must hold: a room is named after its tenant and only that tenant closes it (another tenant's room is refused
//! before any call); a participant token joins one room of the caller's tenant only, as an opaque identity, with no
//! admin right, and never outlives the join window or MAX_TOKEN_TTL; admin tokens carry only `roomCreate`; the
//! secret signs every token and is never printed.
use std::sync::{Arc, Mutex};

use adapter_video::livekit::{LINK_PREFIX, LiveKitConfig, LiveKitRooms, MAX_TOKEN_TTL};
use axum::{
    Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::post,
};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode};
use kernel_api::{
    ActorId, PortError, RecordId, RequestCtx, RoomRequest, TenantId, TimeDelta, Utc, Uuid,
    VideoRooms,
};
use serde_json::Value;

const SECRET: &str = "test-secret-at-least-32-bytes-long-0123";

#[derive(Clone, Default)]
struct Fake {
    calls: Arc<Mutex<Vec<(String, String, Value)>>>,
    status: Arc<Mutex<u16>>,
}

async fn twirp(
    State(f): State<Fake>,
    Path(method): Path<String>,
    h: HeaderMap,
    body: String,
) -> StatusCode {
    let auth = h
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    f.calls.lock().unwrap().push((
        method,
        auth,
        serde_json::from_str(&body).unwrap_or(Value::Null),
    ));
    StatusCode::from_u16(*f.status.lock().unwrap()).unwrap()
}

async fn fake() -> (Fake, String) {
    let f = Fake {
        status: Arc::new(Mutex::new(200)),
        ..Default::default()
    };
    let app = Router::new()
        .route("/twirp/livekit.RoomService/{method}", post(twirp))
        .with_state(f.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (f, url)
}

fn rooms(url: &str) -> LiveKitRooms {
    LiveKitRooms::new(LiveKitConfig {
        url: url.into(),
        api_key: "APIkey".into(),
        api_secret: SECRET.into(),
    })
    .unwrap()
}

fn ctx() -> RequestCtx {
    RequestCtx::user(TenantId(Uuid::new_v4()), ActorId(Uuid::new_v4()))
}

fn request() -> RoomRequest {
    let now = Utc::now();
    RoomRequest {
        occurrence: RecordId(Uuid::new_v4()),
        starts_at: now,
        ends_at: now + TimeDelta::hours(1),
    }
}

fn claims(token: &str) -> Value {
    let mut v = Validation::new(Algorithm::HS256);
    v.validate_exp = false;
    v.required_spec_claims.clear();
    decode::<Value>(token, &DecodingKey::from_secret(SECRET.as_bytes()), &v)
        .expect("signed with the API secret")
        .claims
}

#[tokio::test]
async fn a_room_is_named_after_its_tenant_and_created_with_an_admin_token_that_only_creates() {
    let (f, url) = fake().await;
    let v = rooms(&url);
    let (c, req) = (ctx(), request());
    let room = v.open_room(&c, req.clone()).await.unwrap();
    let name = format!("{}_{}", c.tenant.0.simple(), req.occurrence.0.simple());
    assert_eq!(room.room_id, name);
    assert_eq!(
        room.join_url,
        format!("{LINK_PREFIX}{name}"),
        "the stored link is a reference, not a URL anyone opens"
    );
    let calls = f.calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 1);
    let (method, auth, body) = &calls[0];
    assert_eq!(method, "CreateRoom");
    assert_eq!(body["name"], name);
    let admin = claims(auth.strip_prefix("Bearer ").expect("a bearer token"));
    assert_eq!(admin["iss"], "APIkey");
    assert_eq!(
        admin["video"],
        serde_json::json!({ "roomCreate": true }),
        "ADMIN TOKEN GRANTS MORE THAN ROOM CREATION"
    );
    assert!(admin["exp"].as_i64().unwrap() - admin["nbf"].as_i64().unwrap() <= 60);
}

#[tokio::test]
async fn only_the_rooms_tenant_closes_it_and_another_tenant_is_refused_before_any_call() {
    let (f, url) = fake().await;
    let v = rooms(&url);
    let (a, b) = (ctx(), ctx());
    let room = v.open_room(&a, request()).await.unwrap();
    f.calls.lock().unwrap().clear();
    assert_eq!(
        v.close_room(&b, &room.room_id).await,
        Err(PortError::NotFound),
        "ROOM OF ANOTHER TENANT CLOSED"
    );
    // a room id that only starts like the tenant's, and an empty rest, are not the tenant's either
    assert_eq!(
        v.close_room(&a, &format!("{}_", a.tenant.0.simple())).await,
        Err(PortError::NotFound)
    );
    assert!(
        f.calls.lock().unwrap().is_empty(),
        "the server was asked to close another tenant's room"
    );
    assert_eq!(v.close_room(&a, &room.room_id).await, Ok(()));
    let calls = f.calls.lock().unwrap().clone();
    assert_eq!(
        (calls[0].0.as_str(), &calls[0].2["room"]),
        ("DeleteRoom", &Value::String(room.room_id))
    );
}

#[tokio::test]
async fn a_participant_token_joins_one_room_of_the_callers_tenant_with_no_admin_right() {
    let (_, url) = fake().await;
    let v = rooms(&url);
    let (a, b) = (ctx(), ctx());
    let room = v.open_room(&a, request()).await.unwrap();
    let now = Utc::now();
    let who = a.subject.0.to_string();
    let g = v
        .participant_token(
            &a,
            &room.join_url,
            &who,
            false,
            now,
            now + TimeDelta::minutes(75),
        )
        .unwrap();
    assert_eq!(g.url, url.replace("http://", "ws://"));
    let t = claims(&g.token);
    assert_eq!(t["sub"], who, "the identity is the person's opaque id");
    assert_eq!(t["iss"], "APIkey");
    assert_eq!(
        t["video"]["canPublishSources"],
        serde_json::json!(["camera", "microphone"]),
        "SCREEN SHARED WITHOUT THE ANIMATOR'S RIGHT"
    );
    assert_eq!(
        t["video"],
        serde_json::json!({ "room": room.room_id, "roomJoin": true, "canPublish": true, "canSubscribe": true, "canPublishData": false, "canPublishSources": ["camera", "microphone"] }),
        "TOKEN GRANTS MORE THAN JOINING ITS ROOM"
    );
    // only the session's animator shares a screen
    let g = v
        .participant_token(
            &a,
            &room.join_url,
            &who,
            true,
            now,
            now + TimeDelta::minutes(75),
        )
        .unwrap();
    assert_eq!(
        claims(&g.token)["video"]["canPublishSources"],
        serde_json::json!(["camera", "microphone", "screen_share", "screen_share_audio"]),
        "the animator's token adds the screen"
    );
    assert_eq!(
        t["exp"].as_i64().unwrap(),
        (now + TimeDelta::minutes(75)).timestamp(),
        "the token ends with the window"
    );
    // another tenant's caller, another provider's link, a closed window, no identity: no token
    assert_eq!(
        v.participant_token(
            &b,
            &room.join_url,
            &who,
            false,
            now,
            now + TimeDelta::hours(1)
        ),
        Err(PortError::NotFound),
        "TOKEN FOR ANOTHER TENANT'S ROOM"
    );
    for link in [
        room.room_id.clone(),
        format!("https://video.example.test/{}", room.room_id),
        format!("{LINK_PREFIX}{}_", a.tenant.0.simple()),
    ] {
        assert_eq!(
            v.participant_token(&a, &link, &who, false, now, now + TimeDelta::hours(1)),
            Err(PortError::NotFound),
            "{link}"
        );
    }
    assert_eq!(
        v.participant_token(&a, &room.join_url, &who, false, now, now),
        Err(PortError::NotFound),
        "TOKEN FOR A CLOSED WINDOW"
    );
    assert_eq!(
        v.participant_token(
            &a,
            &room.join_url,
            "",
            false,
            now,
            now + TimeDelta::hours(1)
        ),
        Err(PortError::NotFound)
    );
}

#[tokio::test]
async fn a_watcher_token_sees_the_call_and_publishes_nothing() {
    let (_, url) = fake().await;
    let v = rooms(&url);
    let (a, b) = (ctx(), ctx());
    let room = v.open_room(&a, request()).await.unwrap();
    let now = Utc::now();
    let who = a.subject.0.to_string();
    let until = now + TimeDelta::minutes(40);
    let t = claims(
        &v.watcher_token(&a, &room.join_url, &who, true, now, until)
            .unwrap()
            .token,
    );
    assert_eq!(t["sub"], who);
    assert_eq!(
        t["video"],
        serde_json::json!({ "room": room.room_id, "roomJoin": true, "canPublish": false, "canSubscribe": true, "canPublishData": false, "canPublishSources": [] }),
        "A WATCHER CAN PUBLISH IN THE CALL"
    );
    assert_eq!(
        t["attributes"],
        serde_json::json!({ "role": "watcher" }),
        "A WATCHER IS NOT MARKED AS ONE IN THE CALL"
    );
    assert_eq!(t["exp"].as_i64().unwrap(), until.timestamp());
    // an agency that does not show watchers: hidden from the room's list, the rest the same
    let h = claims(
        &v.watcher_token(&a, &room.join_url, &who, false, now, until)
            .unwrap()
            .token,
    );
    assert_eq!(h["video"]["hidden"], true, "A HIDDEN WATCHER IS LISTED");
    assert_eq!(h["video"]["canPublish"], false);
    // a participant's token is not marked
    let p = claims(
        &v.participant_token(&a, &room.join_url, &who, false, now, until)
            .unwrap()
            .token,
    );
    assert!(
        p.get("attributes").is_none() && p["video"].get("hidden").is_none(),
        "A PARTICIPANT IS MARKED AS A WATCHER"
    );
    // the same refusals as a participant's
    assert_eq!(
        v.watcher_token(&b, &room.join_url, &who, true, now, until),
        Err(PortError::NotFound),
        "WATCHER TOKEN FOR ANOTHER TENANT'S ROOM"
    );
    assert_eq!(
        v.watcher_token(&a, &room.join_url, &who, true, now, now),
        Err(PortError::NotFound)
    );
    assert_eq!(
        v.watcher_token(&a, &room.join_url, "", true, now, until),
        Err(PortError::NotFound)
    );
    assert_eq!(
        claims(
            &v.watcher_token(
                &a,
                &room.join_url,
                &who,
                true,
                now,
                now + TimeDelta::days(30)
            )
            .unwrap()
            .token
        )["exp"]
            .as_i64()
            .unwrap(),
        (now + MAX_TOKEN_TTL).timestamp(),
        "WATCHER TOKEN OUTLIVES MAX_TOKEN_TTL"
    );
}

#[tokio::test]
async fn a_participant_token_never_outlives_the_maximum() {
    let (_, url) = fake().await;
    let v = rooms(&url);
    let a = ctx();
    let room = v.open_room(&a, request()).await.unwrap();
    let now = Utc::now();
    let g = v
        .participant_token(
            &a,
            &room.join_url,
            "p",
            false,
            now,
            now + TimeDelta::days(30),
        )
        .unwrap();
    assert_eq!(
        claims(&g.token)["exp"].as_i64().unwrap(),
        (now + MAX_TOKEN_TTL).timestamp(),
        "TOKEN OUTLIVES MAX_TOKEN_TTL"
    );
}

#[tokio::test]
async fn the_provider_refusing_or_unreachable_is_unavailable_and_a_bad_window_is_invalid() {
    let (f, url) = fake().await;
    let v = rooms(&url);
    *f.status.lock().unwrap() = 500;
    assert!(matches!(
        v.open_room(&ctx(), request()).await,
        Err(PortError::Unavailable(_))
    ));
    let gone = rooms("http://127.0.0.1:9");
    assert!(matches!(
        gone.open_room(&ctx(), request()).await,
        Err(PortError::Unavailable(_))
    ));
    let mut r = request();
    r.ends_at = r.starts_at;
    assert!(matches!(
        v.open_room(&ctx(), r).await,
        Err(PortError::Invalid(_))
    ));
}

#[test]
fn the_config_is_checked_and_the_secret_never_printed() {
    let cfg = |url: &str, secret: &str| LiveKitConfig {
        url: url.into(),
        api_key: "k".into(),
        api_secret: secret.into(),
    };
    assert!(LiveKitRooms::new(cfg("https://video.example.test", "s")).is_ok());
    assert_eq!(
        LiveKitRooms::new(cfg("https://video.example.test/", "s"))
            .unwrap()
            .client_url(),
        "wss://video.example.test"
    );
    for bad in [
        "http://video.example.test",
        "https://user@video.example.test",
        "https://video.example.test/path",
        "https://video.example.test/?q=1",
        "ftp://video.example.test",
        "not a url",
    ] {
        assert!(LiveKitRooms::new(cfg(bad, "s")).is_err(), "{bad}");
    }
    assert!(LiveKitRooms::new(cfg("https://video.example.test", " ")).is_err());
    let shown = format!("{:?}", cfg("https://video.example.test", "do-not-print-me"));
    assert!(
        !shown.contains("do-not-print-me"),
        "SECRET PRINTED: {shown}"
    );
}

/// Row k-call-whiteboard: a board change goes to the room through the server API (`SendData`), reliably, on its
/// topic, with a token that administers that one room only; a link of another tenant is refused before any call.
/// The participants' own tokens cannot send to the room (`canPublishData: false`, above): only the server does.
#[tokio::test]
async fn data_goes_to_one_room_of_the_tenant_with_a_token_for_that_room_only() {
    let (f, url) = fake().await;
    let v = rooms(&url);
    let (a, b) = (ctx(), ctx());
    let room = v.open_room(&a, request()).await.unwrap();
    f.calls.lock().unwrap().clear();
    assert_eq!(
        v.send_data(&b, &room.join_url, "board", b"{}").await,
        Err(PortError::NotFound),
        "DATA SENT TO ANOTHER TENANT'S ROOM"
    );
    assert!(f.calls.lock().unwrap().is_empty(), "the server was asked");
    v.send_data(&a, &room.join_url, "board", b"{\"t\":\"clear\"}")
        .await
        .unwrap();
    let calls = f.calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 1);
    let (method, auth, body) = &calls[0];
    assert_eq!(method, "SendData");
    assert_eq!(
        body,
        &serde_json::json!({ "room": room.room_id, "data": "eyJ0IjoiY2xlYXIifQ==", "kind": "RELIABLE", "topic": "board" }),
    );
    let t = claims(auth.strip_prefix("Bearer ").expect("a bearer token"));
    assert_eq!(
        t["video"],
        serde_json::json!({ "room": room.room_id, "roomAdmin": true }),
        "DATA TOKEN GRANTS MORE THAN ITS ROOM"
    );
    assert!(t["exp"].as_i64().unwrap() - t["nbf"].as_i64().unwrap() <= 60);
}
