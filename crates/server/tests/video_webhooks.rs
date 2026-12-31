//! Row k-video-webhooks, part 1: the events of this deployment's LiveKit server. One address for every tenant; the token
//! in `Authorization` is signed with the platform's secret and names the SHA-256 of the exact body, and nothing else is
//! taken. The room's name says whose session it is. Who joined and who left are kept on their participation; a repeated
//! event changes nothing; any other event is ignored.
#![cfg(feature = "testkit")]

use std::sync::{Arc, Mutex};

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use base64::Engine as _;
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, Records, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use sha2::Digest as _;
use tower::ServiceExt;

const KEY: &str = "test-key";
const SECRET: &str = "test-secret-at-least-32-bytes-long-0123";

/// The rooms the stand-in video server was asked to open, by name, in order.
static OPENED: Mutex<Vec<String>> = Mutex::new(Vec::new());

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
                            OPENED.lock().unwrap().push(j["name"].as_str().unwrap().to_string());
                        }
                        "{}"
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

/// The token LiveKit sends with `body`, signed with `secret` and naming the SHA-256 of `sha_of`.
fn signed(secret: &str, sha_of: &[u8]) -> String {
    signed_by(secret, KEY, 600, sha_of)
}

/// The same, issued by `key` and expiring `expires_in` seconds from now (in the past when negative).
fn signed_by(secret: &str, key: &str, expires_in: i64, sha_of: &[u8]) -> String {
    let sha = base64::engine::general_purpose::STANDARD.encode(sha2::Sha256::digest(sha_of));
    let exp = chrono::Utc::now().timestamp() + expires_in;
    jsonwebtoken::encode(
        &jsonwebtoken::Header::default(),
        &json!({ "iss": key, "exp": exp, "sha256": sha }),
        &jsonwebtoken::EncodingKey::from_secret(secret.as_bytes()),
    )
    .unwrap()
}

impl W {
    /// Posts `body` to the video events' address with `token`: the status and the answer's `status` (or `code`).
    async fn event(&self, body: &J, token: Option<String>) -> (StatusCode, String) {
        let mut b = Request::builder()
            .method("POST")
            .uri("/v1/inbound/livekit")
            .header("content-type", "application/webhook+json");
        if let Some(t) = token {
            b = b.header("authorization", t);
        }
        let resp = app(self.s.clone())
            .oneshot(b.body(Body::from(body.to_string())).unwrap())
            .await
            .unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let j: J = serde_json::from_slice(&bytes).unwrap_or(J::Null);
        let said = j["status"]
            .as_str()
            .or(j["code"].as_str())
            .unwrap_or_default()
            .to_string();
        (st, said)
    }

    /// Sends `body` the way LiveKit does.
    async fn genuine(&self, body: &J) -> (StatusCode, String) {
        let token = signed(SECRET, body.to_string().as_bytes());
        self.event(body, Some(token)).await
    }

    /// When `party` joined and last left `occurrence`, as their participation keeps it.
    async fn presence(&self, occurrence: Uuid, party: Uuid) -> (Option<String>, Option<String>) {
        let q = kernel_api::ListQuery::default()
            .filter(
                "occurrence_id",
                kernel_api::Op::Eq,
                kernel_api::Value::Uuid(occurrence),
            )
            .filter(
                "party_id",
                kernel_api::Op::Eq,
                kernel_api::Value::Uuid(party),
            );
        let flow = RequestCtx::system(self.tenant, kernel_api::Cause::Flow);
        let rows = self
            .s
            .kernel
            .list(&flow, "participations", q)
            .await
            .unwrap();
        let at = |f: &str| {
            rows.first()
                .and_then(|r| kernel_api::read::opt_time(r, f).ok().flatten())
                .map(|t| t.to_rfc3339())
        };
        (at("joined_at"), at("left_at"))
    }
}

fn event(id: &str, kind: &str, room: &str, who: Uuid, at: i64) -> J {
    json!({ "id": id, "event": kind, "createdAt": at, "room": { "name": room, "sid": "RM_1" },
            "participant": { "identity": who.to_string(), "sid": "PA_1" } })
}

#[tokio::test]
async fn who_joined_and_left_a_call_is_kept_from_the_video_servers_signed_events_only() {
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
    let body = json!({ "site_id": w.site, "provider_id": tutor, "beneficiary_id": child, "title": "Maths",
        "starts_at": "2027-02-01T16:00:00Z", "ends_at": "2027-02-01T17:00:00Z", "delivery_mode": "remote" });
    let o = uuid(&w.ok("/v1/occurrences", body).await["id"]);
    w.ok("/test/clock", json!({ "set": "2027-02-01T16:01:00Z" }))
        .await;
    let room = format!("{}_{}", w.tenant.0.simple(), o.simple());
    let (joined_at, left_at) = (1_801_497_660, 1_801_500_000); // 16:01 and 16:40 on 1 Feb 2027
    let join = event("EV_join", "participant_joined", &room, tutor, joined_at);

    // Anything not signed by this deployment's LiveKit for these bytes is refused, and keeps nothing.
    let forged = signed(
        "another-secret-at-least-32-bytes-long-99",
        join.to_string().as_bytes(),
    );
    let other_bytes = signed(SECRET, b"{}");
    let bytes = join.to_string();
    let other_key = signed_by(SECRET, "another-key", 600, bytes.as_bytes());
    // Past the leeway the video server's clock is given (60 s).
    let old = signed_by(SECRET, KEY, -120, bytes.as_bytes());
    for (token, what) in [
        (None, "NO TOKEN"),
        (Some(forged), "ANOTHER SECRET"),
        (Some(other_bytes), "OTHER BYTES"),
        (Some(other_key), "ANOTHER KEY'S TOKEN"),
        (Some(old), "AN OLD TOKEN"),
    ] {
        let (st, said) = w.event(&join, token).await;
        assert_eq!(
            said, "inbound.refused",
            "AN EVENT WITH {what} IS TAKEN: {st}"
        );
        assert_eq!(
            w.presence(o, tutor).await.0,
            None,
            "AN EVENT WITH {what} KEEPS A JOIN"
        );
    }

    assert_eq!(
        w.genuine(&join).await,
        (StatusCode::OK, "handled".into()),
        "A SIGNED JOIN IS NOT TAKEN"
    );
    let joined = w.presence(o, tutor).await;
    assert_eq!(
        joined.0.as_deref(),
        Some("2027-02-01T16:01:00+00:00"),
        "A SIGNED JOIN IS NOT KEPT"
    );
    assert_eq!(
        w.genuine(&join).await.1,
        "repeated",
        "A REPEATED EVENT IS TAKEN AGAIN"
    );

    let leave = event("EV_left", "participant_left", &room, tutor, left_at);
    assert_eq!(
        w.genuine(&leave).await,
        (StatusCode::OK, "handled".into()),
        "A SIGNED LEAVE IS NOT TAKEN"
    );
    assert_eq!(
        w.presence(o, tutor).await,
        (joined.0.clone(), Some("2027-02-01T16:40:00+00:00".into())),
        "A LEAVE IS NOT KEPT"
    );
    // An older leave, delivered late, does not move the last one back.
    let late = event(
        "EV_left_early",
        "participant_left",
        &room,
        tutor,
        joined_at + 60,
    );
    w.genuine(&late).await;
    assert_eq!(
        w.presence(o, tutor).await.1.as_deref(),
        Some("2027-02-01T16:40:00+00:00"),
        "A LATE LEAVE MOVES THE LAST ONE"
    );

    // Other events, and rooms the platform did not name, are ignored.
    let other = json!({ "id": "EV_other", "event": "track_published", "createdAt": joined_at, "room": { "name": room } });
    assert_eq!(w.genuine(&other).await.1, "ignored");
    let stray = event(
        "EV_stray",
        "participant_joined",
        "a-room-of-nobody",
        child,
        joined_at,
    );
    assert_eq!(
        w.genuine(&stray).await.1,
        "ignored",
        "A ROOM THE PLATFORM DID NOT NAME IS TAKEN"
    );
    assert_eq!(w.presence(o, child).await.0, None);

    // A join older than the leave, delivered late, does not bring them back (review rev7 #495).
    let old = event("EV_old", "participant_joined", &room, tutor, left_at - 5);
    assert_eq!(w.genuine(&old).await.1, "handled");
    assert_eq!(
        w.presence(o, tutor).await.1.as_deref(),
        Some("2027-02-01T16:40:00+00:00"),
        "A JOIN OLDER THAN THE LEAVE BRINGS THEM BACK"
    );
    // Back in the call after a drop: no time they left until they leave again (review rev7 #487).
    let back = event("EV_back", "participant_joined", &room, tutor, left_at + 10);
    assert_eq!(w.genuine(&back).await.1, "handled");
    assert_eq!(
        w.presence(o, tutor).await,
        (joined.0.clone(), None),
        "SOMEONE BACK IN THE CALL IS STILL GONE"
    );
    // The video server's times are whole seconds: back in the same second they left (a page reloaded) is back too.
    let again = event("EV_left2", "participant_left", &room, tutor, left_at + 20);
    w.genuine(&again).await;
    let reload = event(
        "EV_reload",
        "participant_joined",
        &room,
        tutor,
        left_at + 20,
    );
    assert_eq!(w.genuine(&reload).await.1, "handled");
    assert_eq!(
        w.presence(o, tutor).await,
        (joined.0.clone(), None),
        "SOMEONE BACK IN THE SAME SECOND IS STILL GONE"
    );
    // A leave older than the join, delivered late, keeps nothing.
    let pupil_in = event(
        "EV_pupil_in",
        "participant_joined",
        &room,
        child,
        joined_at + 240,
    );
    w.genuine(&pupil_in).await;
    let before = event(
        "EV_pupil_before",
        "participant_left",
        &room,
        child,
        joined_at + 120,
    );
    w.genuine(&before).await;
    assert_eq!(
        w.presence(o, child).await.1,
        None,
        "A LEAVE BEFORE THE JOIN IS KEPT"
    );
    // A body over the platform's limit is refused before anything is read.
    let max =
        w.s.kernel
            .platform_setting(kernel_api::ConfigKey("inbound.body_max_bytes"))
            .unwrap();
    let mut big = event("EV_big", "participant_joined", &room, tutor, joined_at);
    big["pad"] = json!("x".repeat(usize::try_from(max.as_u64().unwrap()).unwrap()));
    assert_eq!(
        w.genuine(&big).await.1,
        "inbound.too_large",
        "A BODY OVER THE LIMIT IS TAKEN"
    );
}

fn room_event(id: &str, kind: &str, room: &str, at: i64) -> J {
    json!({ "id": id, "event": kind, "createdAt": at, "room": { "name": room, "sid": "RM_1" } })
}

impl W {
    async fn status(&self, o: Uuid) -> String {
        let (st, _, j) = self
            .req(&format!("/v1/occurrences/{o}"), &self.admin.clone(), None)
            .await;
        assert_eq!(st, StatusCode::OK, "{j}");
        j["status"].as_str().unwrap_or_default().to_string()
    }

    async fn at(&self, t: &str) {
        self.ok("/test/clock", json!({ "set": t })).await;
        self.ok("/test/timers/run", json!({})).await;
    }
}

/// A remote session whose call the video server closed after its start settles `video.settle_after_minutes` (2) later,
/// by who joined, before its planned end (k-video-webhooks, RULE-CORE2-051). A close before its start changes nothing,
/// and the call started again settles at its end again.
#[tokio::test]
async fn a_remote_session_settles_soon_after_the_video_server_closes_its_call() {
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
    let plan = |day: &str| {
        json!({ "site_id": w.site, "provider_id": tutor, "beneficiary_id": child, "title": "Maths",
            "starts_at": format!("2027-02-0{day}T16:00:00Z"), "ends_at": format!("2027-02-0{day}T17:00:00Z"),
            "delivery_mode": "remote" })
    };
    let early = uuid(&w.ok("/v1/occurrences", plan("1")).await["id"]);
    let again = uuid(&w.ok("/v1/occurrences", plan("2")).await["id"]);
    let room = |o: Uuid| format!("{}_{}", w.tenant.0.simple(), o.simple());
    let (day1, day2) = (1_801_497_600_i64, 1_801_584_000_i64); // 16:00 on 1 and 2 Feb 2027
    let min = 60;

    w.at("2027-02-01T16:01:00Z").await;
    for (who, id) in [(tutor, "EV_t1"), (child, "EV_c1")] {
        let j = event(id, "participant_joined", &room(early), who, day1 + min);
        assert_eq!(w.genuine(&j).await.1, "handled");
    }
    let closed = room_event("EV_fin1", "room_finished", &room(early), day1 + 20 * min);
    assert_eq!(
        w.genuine(&closed).await.1,
        "handled",
        "THE CLOSE OF A CALL IS NOT TAKEN"
    );
    w.at("2027-02-01T16:21:00Z").await;
    assert_eq!(
        w.status(early).await,
        "in_progress",
        "SETTLED BEFORE ITS WAIT"
    );
    w.at("2027-02-01T16:22:30Z").await;
    assert_eq!(
        w.status(early).await,
        "done",
        "A SESSION WHOSE CALL CLOSED EARLY DOES NOT SETTLE"
    );

    // Closed before its start (an empty room put away): it settles at its end, not before.
    let before = room_event("EV_fin2", "room_finished", &room(again), day2 - 30 * min);
    assert_eq!(w.genuine(&before).await.1, "handled");
    w.at("2027-02-02T16:05:00Z").await;
    assert_eq!(
        w.status(again).await,
        "in_progress",
        "A CLOSE BEFORE THE START SETTLES IT"
    );
    // Closed after its start, then started again: it settles at its end again.
    let j = event(
        "EV_t2",
        "participant_joined",
        &room(again),
        tutor,
        day2 + 5 * min,
    );
    w.genuine(&j).await;
    let closed = room_event("EV_fin3", "room_finished", &room(again), day2 + 10 * min);
    w.genuine(&closed).await;
    let reopened = room_event("EV_start", "room_started", &room(again), day2 + 11 * min);
    assert_eq!(w.genuine(&reopened).await.1, "handled");
    w.at("2027-02-02T16:15:00Z").await;
    assert_eq!(
        w.status(again).await,
        "in_progress",
        "A CALL STARTED AGAIN STILL SETTLES EARLY"
    );
    w.at("2027-02-02T17:20:00Z").await;
    assert_eq!(w.status(again).await, "beneficiary_absent");

    // An in-person session has no call: a signed close naming one is refused. The webhook
    // edits remote sessions only (policy `system-webhook-settles-remote-occurrences`, #496).
    let mut on_site = plan("3");
    on_site["delivery_mode"] = json!("in_person");
    let on_site = uuid(&w.ok("/v1/occurrences", on_site).await["id"]);
    let day3 = day2 + 24 * 60 * min;
    w.at("2027-02-03T16:01:00Z").await;
    let closed = room_event("EV_fin4", "room_finished", &room(on_site), day3 + min);
    assert_ne!(
        w.genuine(&closed).await.1,
        "handled",
        "THE WEBHOOK CHANGES AN IN-PERSON SESSION"
    );
}
