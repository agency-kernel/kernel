//! Row k-call-guests part 2 (G-TRI-LK-4): guest links to a session's call. Someone without an account joins an online
//! session's call with camera and microphone only, by a link an organiser of the session made, while the agency has
//! guests on. Every refusal of a guest's join is the same not found; each join leaves a trace before the token; joins
//! are counted per link and per tenant (the address is `edge.rs`'s unit test: dev sign-in reads no address). The
//! LiveKit provider is set once per process (`provider`).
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

type Answer = (StatusCode, Option<String>, J);

impl W {
    async fn send(
        &self,
        method: &str,
        path: &str,
        tok: Option<&str>,
        body: Option<String>,
    ) -> Answer {
        let mut b = Request::builder().method(method).uri(path);
        if let Some(t) = tok {
            b = b.header("authorization", format!("Bearer {t}"));
        }
        let req = match body {
            Some(j) => b
                .header("content-type", "application/json")
                .body(Body::from(j)),
            None => b.body(Body::empty()),
        }
        .unwrap();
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
        let (st, _, j) = self
            .send("POST", path, Some(&self.admin), Some(body.to_string()))
            .await;
        assert!(st.is_success(), "POST {path}: {st} {j}");
        j
    }

    /// A guest's join: no token, the tenant and the link in the body.
    async fn guest(&self, tenant: TenantId, link: &str) -> Answer {
        let body = json!({ "tenant": tenant.0, "link": link }).to_string();
        self.send("POST", "/v1/guest-join", None, Some(body)).await
    }

    /// Stores a room record for `occurrence` the way the module does (as the flow principal).
    async fn room(&self, occurrence: Uuid) -> String {
        let name = format!("{}_{}", self.tenant.0.simple(), occurrence.simple());
        let link = format!("livekit:{name}");
        let r: kernel_api::Record = [
            ("id".to_string(), Value::Uuid(Uuid::now_v7())),
            ("occurrence_id".to_string(), Value::Uuid(occurrence)),
            ("room_id".to_string(), Value::Text(name.clone())),
            ("join_url".to_string(), Value::Text(link)),
        ]
        .into_iter()
        .collect();
        let flow = RequestCtx::system(self.tenant, kernel_api::Cause::Flow);
        kernel_api::Records::create(self.s.kernel.as_ref(), &flow, "occurrence_rooms", r)
            .await
            .expect("a room record");
        name
    }
}

fn uuid(j: &J) -> Uuid {
    Uuid::parse_str(j.as_str().unwrap_or_else(|| panic!("not a uuid: {j}"))).unwrap()
}

/// The test world; `platform` sets platform values after the widest rates (a guest limit to hold).
async fn world(platform: &[(&'static str, J)]) -> Option<(TestDb, W)> {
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
    let k = server::edge::widest_rates(m)
        .into_iter()
        .chain(platform.iter().cloned())
        .fold(base, |k, (key, v)| k.with_platform_setting(key, v).unwrap());
    let s = Arc::new(AppState {
        kernel: Arc::new(k),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: m,
        occurrence_blueprint: Arc::new(m.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    let token = s.auth.issue(tenant, ActorId(admin), 3600).unwrap();
    Some((
        db,
        W {
            s,
            tenant,
            site,
            admin: token,
            admin_id: admin,
        },
    ))
}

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

fn ts(t: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(t).unwrap().timestamp()
}

/// A tutor, a pupil, and an online session of theirs that the admin organises, with its LiveKit room.
async fn session(w: &W, start: &str, end: &str) -> (Uuid, Uuid, String) {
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
                       "starts_at": start, "ends_at": end, "organisers": [w.admin_id] });
    let o = uuid(&w.ok("/v1/occurrences", body).await["id"]);
    let room = w.room(o).await;
    (o, tutor, room)
}

#[tokio::test]
async fn a_guest_joins_a_call_with_camera_and_microphone_by_a_link_an_organiser_made() {
    let Some((db, w)) = world(&[]).await else {
        return;
    };
    let at = |t: &str| w.ok("/test/clock", json!({ "set": t }));
    let admin_ctx = RequestCtx::user(w.tenant, ActorId(w.admin_id));
    at("2026-12-01T10:00:00Z").await;
    let (o, tutor, room) = session(&w, "2027-02-01T16:00:00Z", "2027-02-01T17:00:00Z").await;
    let tok = |a: Uuid| w.s.auth.issue(w.tenant, ActorId(a), 3600).unwrap();
    let make = |id: Uuid, who: Uuid| {
        let (w, t) = (&w, tok(who));
        async move {
            w.send(
                "POST",
                &format!("/v1/occurrences/{id}/guest-links"),
                Some(&t),
                Some("{}".into()),
            )
            .await
        }
    };
    let list = |id: Uuid, who: Uuid| {
        let (w, t) = (&w, tok(who));
        async move {
            w.send(
                "GET",
                &format!("/v1/occurrences/{id}/guest-links"),
                Some(&t),
                None,
            )
            .await
        }
    };
    let revoke = |id: Uuid, link: Uuid, who: Uuid| {
        let (w, t) = (&w, tok(who));
        let path = format!("/v1/occurrences/{id}/guest-links/{link}/revoke");
        async move { w.send("POST", &path, Some(&t), Some("{}".into())).await }
    };
    let unknown = make(Uuid::now_v7(), w.admin_id).await;
    assert_eq!(unknown.0, StatusCode::NOT_FOUND, "{unknown:?}");

    at("2027-02-01T10:00:00Z").await;
    // off until the agency turns guests on: the people in a call may be minors
    assert_eq!(
        make(o, w.admin_id).await,
        unknown,
        "A GUEST LINK MADE WITH GUESTS OFF"
    );
    assert_eq!(
        list(o, w.admin_id).await.0,
        StatusCode::NOT_FOUND,
        "GUEST LINKS LISTED WITH GUESTS OFF"
    );
    w.s.kernel
        .set_tenant_setting(&admin_ctx, "video.guests.enabled", json!(true))
        .await
        .unwrap();
    // only an organiser of the session: not its tutor, nor anyone else
    assert_eq!(
        make(o, tutor).await,
        unknown,
        "A GUEST LINK MADE BY SOMEONE WHO DOES NOT ORGANISE THE SESSION"
    );
    assert_eq!(
        list(o, tutor).await.0,
        StatusCode::NOT_FOUND,
        "GUEST LINKS LISTED BY A NON-ORGANISER"
    );

    let (st, cache, made) = make(o, w.admin_id).await;
    assert_eq!(st, StatusCode::OK, "{made}");
    assert_eq!(cache.as_deref(), Some("no-store"), "A GUEST LINK CACHEABLE");
    // never past the window's close (17:00 and the 15 minutes' grace), however many hours a link may last
    assert_eq!(
        made["expires_at"],
        json!("2027-02-01T17:15:00Z"),
        "A GUEST LINK OUTLIVES THE SESSION'S WINDOW: {made}"
    );
    // the agency's id comes with the link: the guest's join names both, and a page knows its agency by its name only
    assert_eq!(
        made["tenant"],
        json!(w.tenant.0),
        "THE MADE LINK DOES NOT SAY ITS AGENCY: {made}"
    );
    let link = made["link"].as_str().unwrap().to_string();
    let id = uuid(&made["id"]);
    let secret = link.split_once('.').unwrap().1.to_string();
    assert_eq!(secret.len(), 64, "{link}");
    // the secret is kept nowhere: only its hash, which no answer carries
    use sha2::Digest;
    let kept: String = sha2::Sha256::digest(secret.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let stored = |v: &str| {
        let q = format!(
            "select count(*)::int8 from occurrence_guest_links where tenant_id = '{}' and id = '{id}' and secret_hash = '{v}'",
            w.tenant.0
        );
        let db = &db;
        async move { db.scalar(&q).await }
    };
    assert_eq!(
        stored(&kept).await,
        1,
        "A GUEST LINK KEEPS SOMETHING ELSE THAN ITS SECRET'S HASH"
    );
    assert_eq!(
        stored(&secret).await,
        0,
        "THE SECRET OF A GUEST LINK IS KEPT"
    );
    w.s.kernel
        .set_tenant_setting(&admin_ctx, "video.guests.valid_hours", json!(6))
        .await
        .unwrap();
    let (_, _, short) = make(o, w.admin_id).await;
    assert_eq!(
        short["expires_at"],
        json!("2027-02-01T16:00:00Z"),
        "A GUEST LINK LASTS PAST ITS HOURS: {short}"
    );
    let short_link = short["link"].as_str().unwrap().to_string();
    assert_ne!(
        short_link.split_once('.').unwrap().1,
        secret,
        "TWO LINKS SHARE A SECRET"
    );
    // a session cancelled: its links stop, and no new one is made
    let (third, _, _) = session(&w, "2027-02-03T16:00:00Z", "2027-02-03T17:00:00Z").await;
    let (_, _, t) = make(third, w.admin_id).await;
    let third_link = t["link"].as_str().unwrap().to_string();
    assert_eq!(
        w.guest(w.tenant, &third_link).await.2,
        json!({ "opens_at": "2027-02-03T15:50:00Z" })
    );
    w.ok(
        &format!("/v1/commands/occurrences/{third}/cancel"),
        json!({ "inputs": { "reason": "site_closed" } }),
    )
    .await;
    assert_eq!(
        w.guest(w.tenant, &third_link).await.0,
        StatusCode::NOT_FOUND,
        "A LINK JOINS A CANCELLED SESSION"
    );
    assert_eq!(
        make(third, w.admin_id).await,
        unknown,
        "A GUEST LINK MADE FOR A CANCELLED SESSION"
    );

    let (st, _, listed) = list(o, w.admin_id).await;
    assert_eq!(st, StatusCode::OK, "{listed}");
    let text = listed.to_string();
    assert!(
        !text.contains(&secret) && !text.contains(&kept),
        "A LIST OF GUEST LINKS SHOWS A SECRET OR ITS HASH: {text}"
    );
    assert_eq!(listed["items"].as_array().unwrap().len(), 2, "{listed}");
    assert_eq!(
        listed["items"][1]["id"],
        json!(id),
        "NOT NEWEST FIRST: {listed}"
    );

    // before the window: when it opens, and no trace
    let (st, cache, j) = w.guest(w.tenant, &link).await;
    assert_eq!(
        (st, cache.as_deref()),
        (StatusCode::OK, Some("no-store")),
        "{j}"
    );
    assert_eq!(
        j,
        json!({ "opens_at": "2027-02-01T15:50:00Z" }),
        "A GUEST IN BEFORE THE WINDOW: {j}"
    );

    at("2027-02-01T15:50:00Z").await;
    let (st, cache, j) = w.guest(w.tenant, &link).await;
    assert_eq!(st, StatusCode::OK, "a guest joins by the link alone: {j}");
    assert_eq!(
        cache.as_deref(),
        Some("no-store"),
        "A GUEST'S TOKEN CACHEABLE"
    );
    assert_eq!(j["room"]["guest"], json!(true), "{j}");
    assert_eq!(j["until"], json!("2027-02-01T17:15:00Z"), "{j}");
    let c = claims(j["room"]["token"].as_str().expect("a token"));
    assert!(
        c["sub"].as_str().unwrap().starts_with("guest-"),
        "A GUEST NAMED AS SOMEONE OF THE TENANT: {c}"
    );
    assert_eq!(
        c["video"],
        json!({ "room": room, "roomJoin": true, "canPublish": true, "canSubscribe": true, "canPublishData": false,
                "canPublishSources": ["camera", "microphone"] }),
        "A GUEST MAY DO MORE THAN CAMERA AND MICROPHONE: {c}"
    );
    assert_eq!(
        c["attributes"],
        json!({ "role": "guest" }),
        "THE CALL IS NOT TOLD A GUEST IS IN IT: {c}"
    );
    assert_eq!(
        c["exp"],
        json!(ts("2027-02-01T17:15:00Z")),
        "A GUEST'S TOKEN OUTLIVES ITS LINK OR WINDOW: {c}"
    );
    // each join is a guest of its own, and leaves a trace
    let (_, _, again) = w.guest(w.tenant, &link).await;
    assert_ne!(
        claims(again["room"]["token"].as_str().unwrap())["sub"],
        c["sub"],
        "TWO JOINS SHARE A GUEST'S NAME"
    );
    let (_, _, listed) = list(o, w.admin_id).await;
    assert_eq!(
        listed["items"][1]["joins"],
        json!(2),
        "A GUEST JOIN LEFT NO TRACE: {listed}"
    );
    assert_eq!(listed["items"][0]["joins"], json!(0), "{listed}");
    // a short link: until its own end
    let (_, _, j) = w.guest(w.tenant, &short_link).await;
    assert_eq!(
        claims(j["room"]["token"].as_str().unwrap())["exp"],
        json!(ts("2027-02-01T16:00:00Z")),
        "{j}"
    );

    // every refusal is one answer: an unknown link, another secret, another tenant, a body that is no link
    let nobody = w
        .guest(w.tenant, &format!("{}.{secret}", Uuid::now_v7()))
        .await;
    assert_eq!(nobody.0, StatusCode::NOT_FOUND, "{nobody:?}");
    let flipped = format!(
        "{id}.{}{}",
        if secret.starts_with('0') { '1' } else { '0' },
        &secret[1..]
    );
    assert_eq!(
        w.guest(w.tenant, &flipped).await,
        nobody,
        "A GUEST IN WITH ANOTHER SECRET"
    );
    let elsewhere = TenantId(Uuid::new_v4());
    db.add_tenant(elsewhere, true).await;
    assert_eq!(
        w.guest(elsewhere, &link).await,
        nobody,
        "A GUEST LINK WORKS IN ANOTHER TENANT"
    );
    assert_eq!(
        w.guest(TenantId(Uuid::new_v4()), &link).await,
        nobody,
        "AN UNKNOWN TENANT ANSWERED OTHERWISE"
    );
    assert_eq!(
        w.guest(w.tenant, &id.to_string()).await,
        nobody,
        "A LINK WITHOUT ITS SECRET ANSWERED OTHERWISE"
    );
    for body in ["{}", "not json", r#"{"tenant":"x","link":"y"}"#] {
        assert_eq!(
            w.send("POST", "/v1/guest-join", None, Some(body.into()))
                .await,
            nobody,
            "A BODY THAT IS NO LINK ANSWERED OTHERWISE: {body}"
        );
    }
    let (_, _, listed) = list(o, w.admin_id).await;
    assert_eq!(
        listed["items"][1]["joins"],
        json!(2),
        "A REFUSED GUEST LEFT A TRACE: {listed}"
    );

    // revoked by an organiser only; then it no longer joins
    assert_eq!(
        revoke(o, id, tutor).await.0,
        StatusCode::NOT_FOUND,
        "A GUEST LINK REVOKED BY A NON-ORGANISER"
    );
    // a link id that is no uuid: the same not found, for the session's own organiser as for anyone else
    for who in [w.admin_id, tutor] {
        let path = format!("/v1/occurrences/{o}/guest-links/not-a-link/revoke");
        let (st, _, j) = w
            .send("POST", &path, Some(&tok(who)), Some("{}".into()))
            .await;
        assert_eq!(
            st,
            StatusCode::NOT_FOUND,
            "A LINK ID THAT IS NO UUID IS NOT A NOT FOUND: {j}"
        );
    }
    let (other, _, _) = session(&w, "2027-02-01T18:00:00Z", "2027-02-01T19:00:00Z").await;
    assert_eq!(
        revoke(other, id, w.admin_id).await.0,
        StatusCode::NOT_FOUND,
        "A LINK REVOKED THROUGH ANOTHER SESSION"
    );
    assert_eq!(
        w.guest(w.tenant, &link).await.0,
        StatusCode::OK,
        "revoked by nothing above"
    );
    let (st, _, j) = revoke(o, id, w.admin_id).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        w.guest(w.tenant, &link).await,
        nobody,
        "A REVOKED LINK STILL JOINS"
    );
    let (_, _, listed) = list(o, w.admin_id).await;
    assert_eq!(
        listed["items"][1]["revoked_at"],
        json!("2027-02-01T15:50:00Z"),
        "{listed}"
    );
    assert_eq!(
        revoke(o, id, w.admin_id).await.0,
        StatusCode::OK,
        "revoked again: as it was"
    );

    // past its own end; with guests turned off; for a cancelled session; past the window
    at("2027-02-01T16:00:00Z").await;
    assert_eq!(
        w.guest(w.tenant, &short_link).await,
        nobody,
        "AN EXPIRED LINK STILL JOINS"
    );
    let (_, _, listed) = list(o, w.admin_id).await;
    assert_eq!(
        listed["items"][0]["joins"],
        json!(1),
        "AN EXPIRED LINK LEFT A TRACE: {listed}"
    );
    let (_, _, fresh) = make(o, w.admin_id).await;
    let fresh = fresh["link"].as_str().unwrap().to_string();
    assert_eq!(w.guest(w.tenant, &fresh).await.0, StatusCode::OK);
    w.s.kernel
        .set_tenant_setting(&admin_ctx, "video.guests.enabled", json!(false))
        .await
        .unwrap();
    assert_eq!(
        w.guest(w.tenant, &fresh).await,
        nobody,
        "A LINK JOINS WITH GUESTS TURNED OFF"
    );
    w.s.kernel
        .set_tenant_setting(&admin_ctx, "video.guests.enabled", json!(true))
        .await
        .unwrap();
    let (_, _, late) = make(other, w.admin_id).await;
    let late = late["link"].as_str().unwrap().to_string();
    at("2027-02-01T18:00:00Z").await;
    assert_eq!(
        w.guest(w.tenant, &late).await.0,
        StatusCode::OK,
        "inside its own window"
    );
    at("2027-02-01T19:15:00Z").await;
    assert_eq!(
        w.guest(w.tenant, &late).await,
        nobody,
        "A LINK JOINS PAST THE WINDOW"
    );
    assert_eq!(
        make(other, w.admin_id).await,
        unknown,
        "A GUEST LINK MADE PAST THE WINDOW"
    );
    let joins: i64 = db
        .scalar(&format!(
            "select count(*)::int8 from occurrence_guest_joins where tenant_id = '{}'",
            w.tenant.0
        ))
        .await;
    assert_eq!(joins, 6, "NOT ONE TRACE A JOIN");
}

#[tokio::test]
async fn guest_joins_are_counted_per_link_before_any_check() {
    let Some((db, w)) = world(&[
        ("edge.guest_burst", json!(2)),
        ("edge.guest_per_minute", json!(1)),
    ])
    .await
    else {
        return;
    };
    let admin_ctx = RequestCtx::user(w.tenant, ActorId(w.admin_id));
    w.ok("/test/clock", json!({ "set": "2027-02-01T15:50:00Z" }))
        .await;
    w.s.kernel
        .set_tenant_setting(&admin_ctx, "video.guests.enabled", json!(true))
        .await
        .unwrap();
    let (o, _, _) = session(&w, "2027-02-01T16:00:00Z", "2027-02-01T17:00:00Z").await;
    let made = w
        .ok(&format!("/v1/occurrences/{o}/guest-links"), json!({}))
        .await;
    let link = made["link"].as_str().unwrap();
    let (id, secret) = link.split_once('.').unwrap();
    let wrong = format!("{id}.{}", "0".repeat(secret.len()));
    // a wrong secret costs as much as the right one: guessing is held too
    assert_eq!(w.guest(w.tenant, &wrong).await.0, StatusCode::NOT_FOUND);
    assert_eq!(w.guest(w.tenant, link).await.0, StatusCode::OK);
    let (st, _, j) = w.guest(w.tenant, link).await;
    assert_eq!(
        st,
        StatusCode::TOO_MANY_REQUESTS,
        "A GUEST LINK'S JOINS ARE NOT COUNTED: {j}"
    );
    assert_eq!(j["params"]["class"], json!("guest"), "{j}");
    assert_eq!(j["params"]["scope"], json!("link"), "{j}");
    // another link is not held by this one's count
    let other = w
        .ok(&format!("/v1/occurrences/{o}/guest-links"), json!({}))
        .await;
    assert_eq!(
        w.guest(w.tenant, other["link"].as_str().unwrap()).await.0,
        StatusCode::OK
    );
    drop(db);
}
