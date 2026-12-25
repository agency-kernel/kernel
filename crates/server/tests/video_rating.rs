//! Row k-call-rating: after hanging up, the people `video.rating.ways` names are asked how the call went, once per
//! session; the join answer says whether to ask, and `POST /v1/occurrences/{id}/rating` keeps one answer per person
//! per session (`mod_occurrences::rating`). A file of its own: the video provider is set once per process.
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

#[tokio::test]
async fn a_call_is_rated_once_by_the_people_asked() {
    // Before the server's first use of it (it reads the environment otherwise).
    server::api::video::configure(adapter_video::livekit::LiveKitConfig {
        url: "http://127.0.0.1:9".into(),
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
    let family = w
        .ok(
            "/test/scenarios/family_with_child",
            json!({ "site": w.site }),
        )
        .await;
    let (parent, child) = (uuid(&family["parent"]), uuid(&family["child"]));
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
    let occ = |start: &str, end: &str| session(start, end, true);
    // closes at 17:15 (the window's 15 minutes past the end)
    let o = occ("2027-02-01T16:00:00Z", "2027-02-01T17:00:00Z").await;
    let o2 = occ("2027-02-03T16:00:00Z", "2027-02-03T17:00:00Z").await;
    let o3 = occ("2027-02-05T16:00:00Z", "2027-02-05T17:00:00Z").await;
    let asked = |id: Uuid, who: Uuid| {
        let path = format!("/v1/occurrences/{id}/join");
        let t = tok(who);
        let w = &w;
        async move {
            let (st, _, j) = w.req(&path, &t, None).await;
            assert_eq!(st, StatusCode::OK, "{j}");
            j["room"]["rating"]
                .as_bool()
                .unwrap_or_else(|| panic!("NO RATING IN THE JOIN ANSWER: {j}"))
        }
    };
    let rate = |id: Uuid, who: Uuid, acting_for: Option<Uuid>, stars: J| {
        let path = format!("/v1/occurrences/{id}/rating");
        let t = tok(who);
        let w = &w;
        async move {
            w.post_as(&path, &t, acting_for, json!({ "stars": stars }))
                .await
        }
    };
    let unknown = rate(Uuid::now_v7(), child, None, json!(4)).await;
    assert_eq!(unknown.0, StatusCode::NOT_FOUND, "{unknown:?}");

    // Before the window: nobody rates a call yet.
    at("2027-02-01T15:40:00Z").await;
    assert_eq!(
        rate(o, child, None, json!(4)).await,
        unknown,
        "RATED BEFORE THE CALL"
    );
    // In the call: the pack asks the pupil and the parent, not the tutor.
    at("2027-02-01T16:30:00Z").await;
    assert!(asked(o, child).await, "THE PUPIL IS NOT ASKED");
    assert!(asked(o, parent).await, "THE PARENT IS NOT ASKED");
    assert!(!asked(o, tutor).await, "THE TUTOR IS ASKED");
    assert_eq!(
        rate(o, tutor, None, json!(5)).await,
        unknown,
        "RATED BY SOMEONE NOT ASKED"
    );
    // "Not now" is an answer too: asked once, never again.
    let (st, j) = rate(o, child, None, J::Null).await;
    assert_eq!(st, StatusCode::CREATED, "not now: {j}");
    assert!(!asked(o, child).await, "ASKED AGAIN AFTER NOT NOW");
    let (st, j) = rate(o, child, None, json!(4)).await;
    assert_eq!(st, StatusCode::CONFLICT, "RATED TWICE: {j}");
    assert_eq!(
        j["code"],
        json!("call.already_rated"),
        "A SECOND RATING NOT TOLD AS SUCH: {j}"
    );
    assert!(
        asked(o, parent).await,
        "THE PARENT'S QUESTION WENT WITH THE PUPIL'S ANSWER"
    );

    // After the window: the parent, acting for the pupil, rates as themself (the pupil has answered already).
    at("2027-02-01T17:20:00Z").await;
    let (st, j) = rate(o, parent, Some(child), json!(5)).await;
    assert_eq!(
        st,
        StatusCode::CREATED,
        "RATED AS THE PERSON ACTED FOR: {j}"
    );
    assert_eq!(j["stars"], json!(5), "{j}");
    let (st, j) = rate(o, parent, None, json!(3)).await;
    assert_eq!(st, StatusCode::CONFLICT, "THE PARENT RATED TWICE: {j}");

    // Out of range: refused, and nothing kept.
    at("2027-02-03T16:30:00Z").await;
    for bad in [json!(0), json!(6)] {
        let (st, j) = rate(o2, child, None, bad.clone()).await;
        assert!(
            st.is_client_error() && st != StatusCode::CONFLICT,
            "STARS {bad} TAKEN: {st} {j}"
        );
    }
    assert!(asked(o2, child).await, "A REFUSED RATING WAS KEPT");
    // A tenant that keeps ratings for one hour after the window: at its end still, a second after it no more.
    w.s.kernel
        .set_tenant_setting(
            &RequestCtx::user(w.tenant, ActorId(w.admin_id)),
            "video.rating.hours",
            json!(1),
        )
        .await
        .unwrap();
    at("2027-02-03T18:15:01Z").await;
    assert_eq!(
        rate(o2, child, None, json!(3)).await,
        unknown,
        "RATED AFTER THE HOURS"
    );
    at("2027-02-03T18:15:00Z").await;
    let (st, j) = rate(o2, child, None, json!(3)).await;
    assert_eq!(
        st,
        StatusCode::CREATED,
        "RATED AT THE END OF THE HOURS: {j}"
    );

    // A cancelled session is not rated.
    at("2027-02-05T15:00:00Z").await;
    w.ok(
        &format!("/v1/commands/occurrences/{o3}/cancel"),
        json!({ "inputs": { "reason": "site_closed" } }),
    )
    .await;
    at("2027-02-05T16:30:00Z").await;
    assert_eq!(
        rate(o3, child, None, json!(4)).await,
        unknown,
        "A CANCELLED SESSION RATED"
    );
    // A session without a call (in person, or no room was opened) is not rated, inside its window too.
    at("2027-02-05T15:00:00Z").await;
    let no_call = session("2027-02-06T16:00:00Z", "2027-02-06T17:00:00Z", false).await;
    at("2027-02-06T16:30:00Z").await;
    assert_eq!(
        rate(no_call, child, None, json!(4)).await,
        unknown,
        "A SESSION WITHOUT A CALL RATED"
    );
    // Nobody reads the ratings but the flow principal: no person, through the kernel too, and no other system
    // principal (the timer has a blanket view of tenant records).
    let read = |ctx: RequestCtx| {
        let w = &w;
        async move {
            kernel_api::Records::list(
                w.s.kernel.as_ref(),
                &ctx,
                "call_ratings",
                Default::default(),
            )
            .await
            .map_or(0, |v| v.len())
        }
    };
    for who in [w.admin_id, tutor, parent, child] {
        let n = read(RequestCtx::user(w.tenant, ActorId(who))).await;
        assert_eq!(n, 0, "A PERSON READS THE RATINGS: {who}");
    }
    for cause in [kernel_api::Cause::Timer, kernel_api::Cause::Webhook] {
        let n = read(RequestCtx::system(w.tenant, cause)).await;
        assert_eq!(
            n, 0,
            "A SYSTEM PRINCIPAL BUT THE FLOW READS THE RATINGS: {cause:?}"
        );
    }
    let flow = RequestCtx::system(w.tenant, kernel_api::Cause::Flow);
    let kept = kernel_api::Records::list(
        w.s.kernel.as_ref(),
        &flow,
        "call_ratings",
        Default::default(),
    )
    .await
    .unwrap();
    assert_eq!(kept.len(), 3, "the three answers kept: {kept:?}");
    // An agency that turns it off: nobody is asked.
    w.s.kernel
        .set_tenant_setting(
            &RequestCtx::user(w.tenant, ActorId(w.admin_id)),
            "video.rating.ways",
            json!([]),
        )
        .await
        .unwrap();
    at("2027-02-03T16:30:00Z").await;
    let o4 = occ("2027-02-07T16:00:00Z", "2027-02-07T17:00:00Z").await;
    at("2027-02-07T16:30:00Z").await;
    assert!(!asked(o4, parent).await, "ASKED WITH THE RATING OFF");
    assert_eq!(
        rate(o4, parent, None, json!(4)).await,
        unknown,
        "RATED WITH THE RATING OFF"
    );
}
