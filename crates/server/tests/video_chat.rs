//! Row k-call-chat-files, part 1: the chat of a session's call at `/v1/occurrences/{id}/chat` (`mod_occurrences::chat`).
//! The people in the call read and write inside the window, as themselves; staff in scope read at any time; nobody
//! else reads anything. A file of its own: the video provider is set once per process.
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
    /// Another site of the network, made before the admin's membership (whose scope must cover the whole tenant).
    elsewhere: Uuid,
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

    /// A POST of `body` as `tok`, acting for `subject` when given (the `x-acting-for` header).
    async fn post_as(
        &self,
        path: &str,
        tok: &str,
        subject: Option<Uuid>,
        body: J,
    ) -> (StatusCode, J) {
        let mut b = Request::builder()
            .method("POST")
            .uri(path)
            .header("authorization", format!("Bearer {tok}"))
            .header("content-type", "application/json");
        if let Some(a) = subject {
            b = b.header("x-acting-for", a.to_string());
        }
        let resp = app(self.s.clone())
            .oneshot(b.body(Body::from(body.to_string())).unwrap())
            .await
            .unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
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

/// The video provider, set before the server's first use of it (it reads the environment otherwise): once per
/// process, so the second test of this file finds it set.
fn provider() {
    if let Err(e) = server::api::video::configure(adapter_video::livekit::LiveKitConfig {
        url: "http://127.0.0.1:9".into(),
        api_key: KEY.into(),
        api_secret: SECRET.into(),
    }) {
        assert_eq!(e, "video: already set", "the provider");
    }
}

fn uuid(j: &J) -> Uuid {
    Uuid::parse_str(j.as_str().unwrap_or_else(|| panic!("not a uuid: {j}"))).unwrap()
}

/// The world of a test, with `video.chat.read_max` at `read_max` (a platform setting).
async fn world(read_max: i64) -> Option<(TestDb, W)> {
    let db = TestDb::new().await?;
    let m = manifest::tutoring();
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site, elsewhere) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_org(
        tenant,
        &[(net, None), (site, Some(net)), (elsewhere, Some(net))],
    )
    .await;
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
                .fold(base, |k, (key, v)| k.with_platform_setting(key, v).unwrap())
                .with_platform_setting("video.chat.read_max", json!(read_max))
                .unwrap(),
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
            elsewhere,
            admin,
            admin_id,
        },
    ))
}

#[tokio::test]
async fn the_chat_of_a_call_is_read_by_the_people_in_it_and_staff_in_scope_only() {
    provider();
    let Some((db, w)) = world(500).await else {
        return;
    };
    let tok = |a: Uuid| w.s.auth.issue(w.tenant, ActorId(a), 3600).unwrap();
    let at = |t: &str| w.ok("/test/clock", json!({ "set": t }));
    let admin_ctx = RequestCtx::user(w.tenant, ActorId(w.admin_id));
    let set = |key: &'static str, v: J| {
        let (w, c) = (&w, admin_ctx);
        async move {
            w.s.kernel
                .set_tenant_setting(&c, key, v)
                .await
                .unwrap_or_else(|e| panic!("set {key}: {e:?}"))
        }
    };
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
    // another family of the same site: in no call of this session
    let others = w
        .ok(
            "/test/scenarios/family_with_child",
            json!({ "site": w.site }),
        )
        .await;
    let (other_parent, other_child) = (uuid(&others["parent"]), uuid(&others["child"]));
    // a coordinator of another site of the network: the session is not in their scope
    let elsewhere = w.elsewhere;
    let outsider = Uuid::new_v4();
    db.bootstrap_member(
        w.tenant,
        ActorId(outsider),
        elsewhere,
        "coordinator",
        &[elsewhere],
    )
    .await;
    let session = |start: &str, end: &str, call: bool| {
        let body = json!({ "site_id": w.site, "provider_id": tutor, "beneficiary_id": child,
                           "title": "Maths", "starts_at": start, "ends_at": end });
        let w = &w;
        async move {
            let o = uuid(&w.ok("/v1/occurrences", body).await["id"]);
            if call {
                w.room(
                    o,
                    &format!("livekit:{}_{}", w.tenant.0.simple(), o.simple()),
                )
                .await;
            }
            o
        }
    };
    // closes at 17:15 (the window's 15 minutes past the end)
    let o = session("2027-02-01T16:00:00Z", "2027-02-01T17:00:00Z", true).await;
    // the same people's next session, whose window opens at 16:50 while the first one's is still open
    let next = session("2027-02-01T17:00:00Z", "2027-02-01T18:00:00Z", true).await;
    let o3 = session("2027-02-05T16:00:00Z", "2027-02-05T17:00:00Z", true).await;
    let no_call = session("2027-02-06T16:00:00Z", "2027-02-06T17:00:00Z", false).await;
    let o4 = session("2027-02-07T16:00:00Z", "2027-02-07T17:00:00Z", true).await;
    let read = |id: Uuid, who: Uuid| {
        let (path, t, w) = (format!("/v1/occurrences/{id}/chat"), tok(who), &w);
        async move {
            let (st, _, j) = w.req(&path, &t, None).await;
            (st, j)
        }
    };
    let send = |id: Uuid, who: Uuid, acting_for: Option<Uuid>, body: &str| {
        let (path, t, w, b) = (
            format!("/v1/occurrences/{id}/chat"),
            tok(who),
            &w,
            json!({ "body": body }),
        );
        async move { w.post_as(&path, &t, acting_for, b).await }
    };
    let bodies = |j: &J| -> Vec<(Uuid, String)> {
        j["messages"]
            .as_array()
            .unwrap_or_else(|| panic!("NO MESSAGES IN THE ANSWER: {j}"))
            .iter()
            .map(|m| (uuid(&m["by"]), m["body"].as_str().unwrap().to_string()))
            .collect()
    };
    let unknown = send(Uuid::now_v7(), child, None, "hello").await;
    assert_eq!(unknown.0, StatusCode::NOT_FOUND, "{unknown:?}");
    let unknown_read = read(Uuid::now_v7(), child).await;
    assert_eq!(
        unknown_read.0,
        StatusCode::NOT_FOUND,
        "THE CHAT OF AN UNKNOWN SESSION READ: {unknown_read:?}"
    );

    // Before the window: nobody writes or reads yet.
    at("2027-02-01T15:40:00Z").await;
    assert_eq!(
        send(o, child, None, "hello").await,
        unknown,
        "WRITTEN BEFORE THE CALL"
    );
    assert_eq!(read(o, child).await, unknown_read, "READ BEFORE THE CALL");

    // In the call: the pupil, the tutor and the parent (acting for the pupil, under their own name) write.
    at("2027-02-01T16:30:00Z").await;
    let (st, j) = send(o, child, None, "  hello  ").await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    assert_eq!(
        (uuid(&j["by"]), j["body"].clone()),
        (child, json!("hello")),
        "{j}"
    );
    assert_eq!(send(o, tutor, None, "hi").await.0, StatusCode::CREATED);
    let (st, j) = send(o, parent, Some(child), "from the parent").await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    assert_eq!(
        uuid(&j["by"]),
        parent,
        "WRITTEN AS THE PERSON ACTED FOR: {j}"
    );
    let (st, j) = read(o, child).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        bodies(&j),
        vec![
            (child, "hello".into()),
            (tutor, "hi".into()),
            (parent, "from the parent".into())
        ],
        "NOT THE MESSAGES IN SENDING ORDER: {j}"
    );
    assert_eq!(
        j["may_write"],
        json!(true),
        "A PERSON IN THE CALL MAY NOT WRITE: {j}"
    );
    // Empty and too long: refused, and nothing kept.
    let (st, j) = send(o, child, None, "   ").await;
    assert_eq!(
        (st, j["code"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("call.chat_empty")),
        "AN EMPTY MESSAGE TAKEN: {j}"
    );
    set("video.chat.max_chars", json!(10)).await;
    let (st, j) = send(o, child, None, "eleven char").await;
    assert_eq!(
        (st, j["code"].clone()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!("call.chat_too_long")
        ),
        "A MESSAGE OVER THE AGENCY'S LIMIT TAKEN: {j}"
    );
    assert_eq!(
        send(o, child, None, "ten chars!").await.0,
        StatusCode::CREATED,
        "A MESSAGE AT THE LIMIT REFUSED"
    );
    set("video.chat.max_chars", json!(1000)).await;
    assert_eq!(
        bodies(&read(o, child).await.1).len(),
        4,
        "A REFUSED MESSAGE WAS KEPT"
    );

    // A session's chat holds that session's messages only: the same people's next session, open at 16:50, has none.
    at("2027-02-01T16:50:00Z").await;
    let (st, j) = read(next, child).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert!(
        bodies(&j).is_empty(),
        "THE MESSAGES OF ANOTHER SESSION SHOWN: {j}"
    );
    assert_eq!(bodies(&read(o, child).await.1).len(), 4, "{j}");

    // Nobody outside the call reads or writes: another family, a coordinator out of scope, and staff without a watch
    // role (none is listed yet).
    for (who, why) in [
        (other_parent, "A PERSON OUTSIDE THE CALL"),
        (other_child, "A PUPIL OUTSIDE THE CALL"),
        (outsider, "STAFF OUT OF SCOPE"),
    ] {
        assert_eq!(read(o, who).await, unknown_read, "{why} READS THE CHAT");
        assert_eq!(
            send(o, who, None, "x").await,
            unknown,
            "{why} WRITES IN THE CHAT"
        );
    }
    // the coordinator is not in the call: without a watch role, the session's staff read nothing either
    assert_eq!(
        read(o, w.admin_id).await,
        unknown_read,
        "STAFF WITHOUT A WATCH ROLE READ THE CHAT"
    );
    // Staff in scope with a watch role read; staff out of scope still do not.
    set("video.watch.roles", json!(["coordinator"])).await;
    let (st, j) = read(o, w.admin_id).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "STAFF IN SCOPE DO NOT READ THE CHAT: {j}"
    );
    assert_eq!(bodies(&j).len(), 4, "{j}");
    assert_eq!(
        read(o, outsider).await,
        unknown_read,
        "STAFF OUT OF SCOPE READ THE CHAT"
    );
    // the coordinator is not in the call: a watcher reads and never writes
    assert_eq!(j["may_write"], json!(false), "A WATCHER MAY WRITE: {j}");
    assert_eq!(
        send(o, w.admin_id, None, "x").await,
        unknown,
        "A WATCHER WRITES IN THE CHAT"
    );

    // After the window: the people in the call no longer read or write; staff in scope still read.
    at("2027-02-01T17:15:01Z").await;
    assert_eq!(
        read(o, child).await,
        unknown_read,
        "READ AFTER THE CALL BY A PERSON IN IT"
    );
    assert_eq!(
        send(o, child, None, "late").await,
        unknown,
        "WRITTEN AFTER THE CALL"
    );
    assert_eq!(
        read(o, w.admin_id).await.0,
        StatusCode::OK,
        "STAFF DO NOT READ AFTER THE CALL"
    );
    // Kept for the agency's days: shown until then, from the second after to nobody.
    set("video.chat.keep_days", json!(1)).await;
    at("2027-02-02T16:30:00Z").await;
    assert_eq!(
        bodies(&read(o, w.admin_id).await.1).len(),
        4,
        "A MESSAGE HIDDEN BEFORE ITS DAYS"
    );
    at("2027-02-02T16:30:01Z").await;
    let (st, j) = read(o, w.admin_id).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert!(
        bodies(&j).is_empty(),
        "A MESSAGE SHOWN AFTER THE AGENCY'S DAYS: {j}"
    );

    // A cancelled session, and one without a call: no chat, inside the window too.
    at("2027-02-05T15:00:00Z").await;
    w.ok(
        &format!("/v1/commands/occurrences/{o3}/cancel"),
        json!({ "inputs": { "reason": "site_closed" } }),
    )
    .await;
    at("2027-02-05T16:30:00Z").await;
    assert_eq!(
        send(o3, child, None, "x").await,
        unknown,
        "WRITTEN IN A CANCELLED SESSION"
    );
    at("2027-02-06T16:30:00Z").await;
    assert_eq!(
        send(no_call, child, None, "x").await,
        unknown,
        "WRITTEN IN A SESSION WITHOUT A CALL"
    );

    // An agency that turns the chat off: nobody reads or writes, staff included.
    at("2027-02-07T16:30:00Z").await;
    assert_eq!(send(o4, child, None, "on").await.0, StatusCode::CREATED);
    set("video.chat.enabled", json!(false)).await;
    assert_eq!(
        send(o4, child, None, "off").await,
        unknown,
        "WRITTEN WITH THE CHAT OFF"
    );
    assert_eq!(
        read(o4, child).await,
        unknown_read,
        "READ WITH THE CHAT OFF"
    );
    assert_eq!(
        read(o4, w.admin_id).await,
        unknown_read,
        "STAFF READ WITH THE CHAT OFF"
    );

    // Nobody reads the messages but the flow principal: no person, through the kernel too, and no other system
    // principal (the timer has a blanket view of tenant records).
    let listed = |ctx: RequestCtx| {
        let w = &w;
        async move {
            kernel_api::Records::list(
                w.s.kernel.as_ref(),
                &ctx,
                "call_messages",
                Default::default(),
            )
            .await
            .map_or(0, |v| v.len())
        }
    };
    for who in [w.admin_id, tutor, parent, child, outsider] {
        assert_eq!(
            listed(RequestCtx::user(w.tenant, ActorId(who))).await,
            0,
            "A PERSON READS THE MESSAGES: {who}"
        );
    }
    for cause in [kernel_api::Cause::Timer, kernel_api::Cause::Webhook] {
        assert_eq!(
            listed(RequestCtx::system(w.tenant, cause)).await,
            0,
            "A SYSTEM PRINCIPAL BUT THE FLOW READS THE MESSAGES: {cause:?}"
        );
    }
    let flow = RequestCtx::system(w.tenant, kernel_api::Cause::Flow);
    assert_eq!(listed(flow).await, 5, "the five messages kept");
}

/// At most `video.chat.read_max` messages a read: the newest ones, in sending order (a long call shows its latest
/// messages, never only its first ones).
#[tokio::test]
async fn a_read_shows_the_newest_messages_up_to_the_cap() {
    provider();
    let Some((_db, w)) = world(3).await else {
        return;
    };
    let tok = |a: Uuid| w.s.auth.issue(w.tenant, ActorId(a), 3600).unwrap();
    w.ok("/test/clock", json!({ "set": "2026-12-01T10:00:00Z" }))
        .await;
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
    let child = uuid(&family["child"]);
    let body = json!({ "site_id": w.site, "provider_id": tutor, "beneficiary_id": child,
                       "title": "Maths", "starts_at": "2027-02-01T16:00:00Z", "ends_at": "2027-02-01T17:00:00Z" });
    let o = uuid(&w.ok("/v1/occurrences", body).await["id"]);
    w.room(
        o,
        &format!("livekit:{}_{}", w.tenant.0.simple(), o.simple()),
    )
    .await;
    w.ok("/test/clock", json!({ "set": "2027-02-01T16:30:00Z" }))
        .await;
    let path = format!("/v1/occurrences/{o}/chat");
    for n in 1..=5 {
        let (st, j) = w
            .post_as(&path, &tok(child), None, json!({ "body": n.to_string() }))
            .await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
    }
    let (st, _, j) = w.req(&path, &tok(tutor), None).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let shown: Vec<&str> = j["messages"]
        .as_array()
        .unwrap_or_else(|| panic!("{j}"))
        .iter()
        .map(|m| m["body"].as_str().unwrap())
        .collect();
    assert_eq!(
        shown,
        ["3", "4", "5"],
        "NOT THE NEWEST MESSAGES UP TO THE CAP: {j}"
    );
}

/// Staff reading a chat from outside the call leave a trace: one a reader, session and hour, written before the
/// messages are returned; the people in the call leave none. The traces are read by the people who may watch the
/// session, newest hour first, and by nobody else (row k-call-chat-trace).
#[tokio::test]
async fn a_staff_read_of_the_chat_leaves_one_trace_an_hour() {
    provider();
    let Some((db, w)) = world(500).await else {
        return;
    };
    let tok = |a: Uuid| w.s.auth.issue(w.tenant, ActorId(a), 3600).unwrap();
    let at = |t: &str| w.ok("/test/clock", json!({ "set": t }));
    at("2026-12-01T10:00:00Z").await;
    w.s.kernel
        .set_tenant_setting(
            &RequestCtx::user(w.tenant, ActorId(w.admin_id)),
            "video.watch.roles",
            json!(["coordinator"]),
        )
        .await
        .unwrap();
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
    let child = uuid(&family["child"]);
    let body = json!({ "site_id": w.site, "provider_id": tutor, "beneficiary_id": child,
                       "title": "Maths", "starts_at": "2027-02-01T16:00:00Z", "ends_at": "2027-02-01T17:00:00Z" });
    let o = uuid(&w.ok("/v1/occurrences", body).await["id"]);
    w.room(
        o,
        &format!("livekit:{}_{}", w.tenant.0.simple(), o.simple()),
    )
    .await;
    let read = |who: Uuid| {
        let (path, t, w) = (format!("/v1/occurrences/{o}/chat"), tok(who), &w);
        async move { w.req(&path, &t, None).await.0 }
    };
    let traces = |who: Uuid| {
        let (path, t, w) = (format!("/v1/occurrences/{o}/chat/reads"), tok(who), &w);
        async move {
            let (st, _, j) = w.req(&path, &t, None).await;
            (st, j)
        }
    };
    let hours = |j: &J| -> Vec<(Uuid, String, String)> {
        j["items"]
            .as_array()
            .unwrap_or_else(|| panic!("NO TRACES IN THE ANSWER: {j}"))
            .iter()
            .map(|r| {
                (
                    uuid(&r["reader_id"]),
                    r["hour"].as_str().unwrap().to_string(),
                    r["read_at"].as_str().unwrap().to_string(),
                )
            })
            .collect()
    };
    let admin = w.admin_id;

    // The people in the call read their own talk: no trace.
    at("2027-02-01T16:20:00Z").await;
    assert_eq!(read(child).await, StatusCode::OK);
    assert_eq!(read(tutor).await, StatusCode::OK);
    let (st, j) = traces(admin).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert!(hours(&j).is_empty(), "A READ IN THE CALL TRACED: {j}");

    // Staff reading from outside the call: one trace for the hour, however many reads.
    at("2027-02-01T16:30:00Z").await;
    assert_eq!(read(admin).await, StatusCode::OK);
    at("2027-02-01T16:45:00Z").await;
    assert_eq!(
        read(admin).await,
        StatusCode::OK,
        "A SECOND READ IN THE HOUR REFUSED"
    );
    let (_, j) = traces(admin).await;
    assert_eq!(
        hours(&j),
        vec![(
            admin,
            "2027-02-01T16:00:00+00:00".into(),
            "2027-02-01T16:30:00+00:00".into()
        )],
        "A STAFF READ LEFT NO TRACE, OR TWO TRACES IN ONE HOUR: {j}"
    );
    // the next hour, another trace, shown first; after the call as well
    at("2027-02-01T17:20:00Z").await;
    assert_eq!(read(admin).await, StatusCode::OK);
    let (_, j) = traces(admin).await;
    assert_eq!(
        hours(&j),
        vec![
            (
                admin,
                "2027-02-01T17:00:00+00:00".into(),
                "2027-02-01T17:20:00+00:00".into()
            ),
            (
                admin,
                "2027-02-01T16:00:00+00:00".into(),
                "2027-02-01T16:30:00+00:00".into()
            ),
        ],
        "NOT ONE TRACE AN HOUR, NEWEST FIRST: {j}"
    );

    // Only the people who may watch the session read the traces.
    for (who, why) in [(child, "THE PUPIL"), (tutor, "THE TUTOR")] {
        let (st, j) = traces(who).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{why} READS THE TRACES: {j}");
    }
    let (st, _, j) = w
        .req(
            &format!("/v1/occurrences/{}/chat/reads", Uuid::now_v7()),
            &tok(admin),
            None,
        )
        .await;
    assert_eq!(
        st,
        StatusCode::NOT_FOUND,
        "THE TRACES OF AN UNKNOWN SESSION: {j}"
    );

    // One session's traces only: a read of another session's chat is not among this one's (review rev6 #235 point 3).
    let body = json!({ "site_id": w.site, "provider_id": tutor, "beneficiary_id": child,
                       "title": "Maths", "starts_at": "2027-02-03T16:00:00Z", "ends_at": "2027-02-03T17:00:00Z" });
    let other = uuid(&w.ok("/v1/occurrences", body).await["id"]);
    w.room(
        other,
        &format!("livekit:{}_{}", w.tenant.0.simple(), other.simple()),
    )
    .await;
    let (st, _, j) = w
        .req(&format!("/v1/occurrences/{other}/chat"), &tok(admin), None)
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (_, _, j) = w
        .req(
            &format!("/v1/occurrences/{other}/chat/reads"),
            &tok(admin),
            None,
        )
        .await;
    assert_eq!(
        hours(&j).len(),
        1,
        "THE OTHER SESSION'S READ NOT TRACED: {j}"
    );
    let (_, j) = traces(admin).await;
    assert_eq!(
        hours(&j).len(),
        2,
        "THE TRACES OF ANOTHER SESSION SHOWN: {j}"
    );

    // Always as themself (point 2): staff reading while acting for the pupil by delegation leave their own name.
    kernel_api::Records::create(
        w.s.kernel.as_ref(),
        &RequestCtx::user(w.tenant, ActorId(admin)),
        "delegations",
        kernel_api::Record::from([
            ("actor_id".into(), Value::Uuid(admin)),
            ("subject_id".into(), Value::Uuid(child)),
            ("org_unit_id".into(), Value::Uuid(w.site)),
        ]),
    )
    .await
    .unwrap();
    at("2027-02-01T18:10:00Z").await;
    let get_as = |path: String, acting_for: Uuid| {
        let (t, w) = (tok(admin), &w);
        async move {
            let req = Request::builder()
                .uri(path)
                .header("authorization", format!("Bearer {t}"))
                .header("x-acting-for", acting_for.to_string())
                .body(Body::empty())
                .unwrap();
            let resp = app(w.s.clone()).oneshot(req).await.unwrap();
            let st = resp.status();
            let bytes = resp.into_body().collect().await.unwrap().to_bytes();
            (st, serde_json::from_slice::<J>(&bytes).unwrap_or(J::Null))
        }
    };
    let (st, j) = get_as(format!("/v1/occurrences/{o}/chat"), child).await;
    assert_eq!(st, StatusCode::OK, "staff acting for the pupil read: {j}");
    let (_, j) = traces(admin).await;
    assert_eq!(
        hours(&j).first(),
        Some(&(
            admin,
            "2027-02-01T18:00:00+00:00".into(),
            "2027-02-01T18:10:00+00:00".into()
        )),
        "THE TRACE NOT THE SIGNED-IN PERSON'S, acting for the pupil: {j}"
    );

    // No read without its trace (point 1): a trace that cannot be written gives no messages.
    db.exec("ALTER TABLE call_chat_reads ADD CONSTRAINT no_trace_kept CHECK (false) NOT VALID")
        .await;
    at("2027-02-01T19:10:00Z").await;
    let (st, _, j) = w
        .req(&format!("/v1/occurrences/{o}/chat"), &tok(admin), None)
        .await;
    db.exec("ALTER TABLE call_chat_reads DROP CONSTRAINT no_trace_kept")
        .await;
    assert!(
        st != StatusCode::OK && j.get("messages").is_none(),
        "A READ WHOSE TRACE FAILED GIVES THE MESSAGES: {st} {j}"
    );

    // Nobody reads the traces but the flow principal (points 4 and 5): no person, through the kernel too, and no
    // other system principal (the timer has a blanket view of tenant records).
    let listed = |ctx: RequestCtx| {
        let w = &w;
        async move {
            kernel_api::Records::list(
                w.s.kernel.as_ref(),
                &ctx,
                "call_chat_reads",
                Default::default(),
            )
            .await
            .map_or(0, |v| v.len())
        }
    };
    for who in [admin, tutor, child] {
        assert_eq!(
            listed(RequestCtx::user(w.tenant, ActorId(who))).await,
            0,
            "A PERSON READS THE TRACES: {who}"
        );
    }
    for cause in [kernel_api::Cause::Timer, kernel_api::Cause::Webhook] {
        assert_eq!(
            listed(RequestCtx::system(w.tenant, cause)).await,
            0,
            "A SYSTEM PRINCIPAL BUT THE FLOW READS THE TRACES: {cause:?}"
        );
    }
}
