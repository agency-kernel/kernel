//! `POST /v1/inbound/{tenant}/{source}` over HTTP (k-inbound-signed): the walls of the one entry for signed messages
//! from outside providers, with the simulated provider. An unsigned, forged, old, repeated or oversized message
//! changes nothing; every request that is not genuine gets one answer; a message is handled once, also when it arrives
//! twice at the same time; two agencies with their own secret, window and size never act on each other's messages.
#![cfg(feature = "testkit")]

use std::sync::Arc;
use std::time::Duration;

use adapter_channels::CaptureChannels;
use adapter_inbound::simulator::{HEADER, SECRET, sign};
use axum::body::Body;
use axum::http::Request;
use base64::Engine;
use http_body_util::BodyExt;
use kernel::secrets::{Keyring, SecretValue};
use kernel::testkit::TestDb;
use kernel::{SettingsChange, SettingsDoc, SystemClock};
use kernel_api::inbound::{InboundHandler, InboundMessage, Received};
use kernel_api::{
    ActorId, Clock, DateTime, PortResult, Records, RequestCtx, Settings, TenantId, TimeDelta, Utc,
    Uuid,
};
use serde_json::{Value as J, json};
use server::auth::{Auth, RedeemLimits, SignIn};
use server::oidc::OidcConfig;
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

const ADDRESS: &str = "x-client-address";

struct W {
    db: TestDb,
    s: Shared,
}

/// An agency with a session under way: its secret, its session and the session's tutor.
struct Agency {
    tenant: TenantId,
    admin: RequestCtx,
    secret: &'static str,
    session: Uuid,
    tutor: Uuid,
}

fn now() -> DateTime<Utc> {
    Utc::now()
}

async fn world() -> Option<W> {
    world_with(DevAuth::generate().into(), &[]).await
}

async fn world_with(auth: Auth, platform: &[(&str, J)]) -> Option<W> {
    let db = TestDb::new().await?;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let m = manifest::tutoring();
    let key = base64::engine::general_purpose::STANDARD.encode([7u8; 32]);
    let kernel = platform.iter().fold(
        db.kernel(clock.clone())
            .with_secrets(Keyring::parse(&format!("k1:{key}")).unwrap()),
        |k, (key, v)| k.with_platform_setting(key, v.clone()).unwrap(),
    );
    let s = Arc::new(AppState {
        kernel: Arc::new(kernel),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: m,
        occurrence_blueprint: Arc::new(m.blueprint("occurrence").cloned().unwrap()),
        auth,
        edge: Default::default(),
        test_clock,
    });
    Some(W { db, s })
}

impl W {
    /// An agency that listens to the simulated provider, with `settings` of its own.
    async fn agency(&self, secret: &'static str, settings: J) -> Agency {
        let tenant = TenantId(Uuid::new_v4());
        self.db.add_tenant(tenant, true).await;
        let (net, site) = (Uuid::new_v4(), Uuid::new_v4());
        self.db
            .add_org_named(tenant, &[(net, None, "Network"), (site, Some(net), "Site")])
            .await;
        let who = ActorId(Uuid::new_v4());
        self.db
            .bootstrap_member(tenant, who, net, "coordinator", &[net])
            .await;
        let admin = RequestCtx::user(tenant, who);
        let k = &self.s.kernel;
        let mut values = json!({ "inbound.providers": ["simulator"] });
        for (key, v) in settings.as_object().unwrap() {
            values[key] = v.clone();
        }
        self.set(&admin, 0, values).await.unwrap();
        k.set_secret(&admin, SECRET, SecretValue::new(secret))
            .await
            .unwrap();
        let tutor = testkit::scenarios::provider_ready(&k.as_ref(), &admin, site)
            .await
            .unwrap();
        let (_, child) = testkit::scenarios::family_with_child(&k.as_ref(), &admin, site)
            .await
            .unwrap();
        let session = Uuid::new_v4();
        self.db
            .exec(&format!(
                "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, title, starts_at, ends_at, time_zone, status) \
                 VALUES ('{}', '{session}', '{site}', '{tutor}', '{child}', 'Maths', now(), now() + interval '1 hour', 'Europe/Paris', 'planned')",
                tenant.0
            ))
            .await;
        Agency {
            tenant,
            admin,
            secret,
            session,
            tutor,
        }
    }

    /// The agency's secret was sealed with a key this deployment no longer has.
    async fn lose_key(&self, a: &Agency) {
        let t = a.tenant.0;
        self.db
            .exec(&format!(
                "UPDATE tenant_secrets SET key_id = 'gone' WHERE tenant_id = '{t}'"
            ))
            .await;
    }

    async fn set(&self, admin: &RequestCtx, version: i64, values: J) -> PortResult<SettingsDoc> {
        let values = values.as_object().unwrap().clone();
        let change = SettingsChange {
            version,
            values: values.into_iter().map(|(k, v)| (k, Some(v))).collect(),
            ..Default::default()
        };
        self.s.kernel.change_settings(admin, change, false).await
    }

    async fn post(
        &self,
        tenant: &str,
        provider: &str,
        headers: &[(&str, String)],
        body: Vec<u8>,
    ) -> (u16, J) {
        self.post_to(&format!("/v1/inbound/{tenant}/{provider}"), headers, body)
            .await
    }

    async fn post_to(&self, path: &str, headers: &[(&str, String)], body: Vec<u8>) -> (u16, J) {
        let mut b = Request::builder().method("POST").uri(path);
        for (n, v) in headers {
            b = b.header(*n, v);
        }
        let resp = app(self.s.clone())
            .oneshot(b.body(Body::from(body)).unwrap())
            .await
            .unwrap();
        let st = resp.status().as_u16();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    /// `body` as the provider of `a` sends it, signed with `a`'s secret at `at`.
    async fn send(&self, a: &Agency, at: DateTime<Utc>, body: &[u8]) -> (u16, J) {
        let sig = sign(a.secret, at, body);
        self.post(
            &a.tenant.0.to_string(),
            "simulator",
            &[(HEADER, sig)],
            body.to_vec(),
        )
        .await
    }

    /// (messages kept, people recorded as present) in the agency.
    async fn effects(&self, t: TenantId) -> (i64, i64) {
        let n = async |q: &str| self.db.scalar(&format!("{q} tenant_id = '{}'", t.0)).await;
        (
            n("SELECT count(*) FROM inbound_messages WHERE").await,
            n("SELECT count(*) FROM participations WHERE joined_at IS NOT NULL AND").await,
        )
    }
}

fn joined(id: &str, a: &Agency) -> Vec<u8> {
    json!({ "id": id, "kind": "participant.joined",
            "data": { "occurrence_id": a.session, "party_id": a.tutor, "at": now() } })
    .to_string()
    .into_bytes()
}

/// What is wrong, the agency and provider named, the headers and the body.
type Case<'a> = (&'a str, String, &'a str, Vec<(&'a str, String)>, &'a [u8]);

fn is_refused(r: &(u16, J)) -> bool {
    r.0 == 401 && r.1["code"] == "inbound.refused"
}

#[tokio::test]
async fn a_genuine_message_is_handled_once() {
    let Some(w) = world().await else { return };
    let a = w.agency("secret-of-a", json!({})).await;
    let body = joined("m-1", &a);
    let r = w.send(&a, now(), &body).await;
    assert_eq!(r, (200, json!({ "status": "handled" })));
    assert_eq!(
        w.effects(a.tenant).await,
        (1, 1),
        "the tutor is not present"
    );
    // The same request again, and the same message signed anew (a provider's retry).
    for at in [now(), now() + TimeDelta::seconds(1)] {
        let r = w.send(&a, at, &body).await;
        assert_eq!(
            r,
            (200, json!({ "status": "repeated" })),
            "A REPLAYED MESSAGE WAS HANDLED AGAIN"
        );
    }
    assert_eq!(w.effects(a.tenant).await, (1, 1));
}

/// A parent whose child has a place on a meeting is let in by it, and counted as there: by the provider's own message,
/// which one principal handles in one transaction. A place given back lets nobody in and counts nobody.
#[tokio::test]
async fn a_parent_let_in_by_a_childs_place_is_present() {
    let Some(w) = world().await else { return };
    let a = w.agency("secret-of-a", json!({})).await;
    let (t, parent, child) = (a.tenant.0, a.admin.actor.0, Uuid::new_v4());
    let (session, tutor) = (a.session, a.tutor);
    w.db.exec(&format!(
        "UPDATE occurrences SET kind = 'meeting', beneficiary_id = NULL WHERE id = '{session}';
         UPDATE memberships SET children = '[\"{child}\"]' WHERE tenant_id = '{t}' AND actor_id = '{parent}';
         INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role, provider_id, status)
         SELECT tenant_id, '{}', id, site_id, '{child}', 'beneficiary', '{tutor}', 'removed'
         FROM occurrences WHERE id = '{session}'",
        Uuid::now_v7()
    ))
    .await;
    let body = json!({ "id": "m-1", "kind": "participant.joined",
        "data": { "occurrence_id": session, "party_id": parent, "at": now() } })
    .to_string();
    let r = w.send(&a, now(), body.as_bytes()).await;
    assert_ne!(
        r.0, 403,
        "INBOUND: THE PLACE IS READ AS SOMEONE ELSE: {}",
        r.1
    );
    assert_eq!(
        (r.0, &r.1["code"]),
        (409, &json!("presence.not_a_participant")),
        "INBOUND: A PLACE GIVEN BACK COUNTS: {}",
        r.1
    );
    w.db.exec(&format!(
        "UPDATE participations SET status = 'active' WHERE occurrence_id = '{session}'"
    ))
    .await;
    let r = w.send(&a, now(), body.as_bytes()).await;
    assert_eq!(
        r,
        (200, json!({ "status": "handled" })),
        "INBOUND: A PARENT LET IN BY A PLACE IS REFUSED"
    );
    assert_eq!(w.effects(a.tenant).await, (1, 1));
}

/// A server that has one database connection still handles a message: its work asks for no second one while it holds
/// the first, which would wait for ever.
#[tokio::test]
async fn a_message_is_handled_on_one_connection() {
    let Some(w) = world().await else { return };
    let a = w.agency("secret-of-a", json!({})).await;
    let key = base64::engine::general_purpose::STANDARD.encode([7u8; 32]);
    let kernel =
        w.db.kernel_of(w.s.clock.clone(), w.s.manifest, 1)
            .with_secrets(Keyring::parse(&format!("k1:{key}")).unwrap());
    let one = W {
        db: w.db,
        s: Arc::new(AppState {
            kernel: Arc::new(kernel),
            channels: w.s.channels.clone(),
            clock: w.s.clock.clone(),
            manifest: w.s.manifest,
            occurrence_blueprint: w.s.occurrence_blueprint.clone(),
            auth: DevAuth::generate().into(),
            edge: Default::default(),
            test_clock: w.s.test_clock.clone(),
        }),
    };
    let body = joined("m-1", &a);
    let r = tokio::time::timeout(Duration::from_secs(20), one.send(&a, now(), &body)).await;
    assert_eq!(
        r.expect("INBOUND: A MESSAGE WAITS FOR A SECOND CONNECTION"),
        (200, json!({ "status": "handled" }))
    );
}

#[tokio::test]
async fn a_message_that_is_not_genuine_changes_nothing_and_gets_one_answer() {
    let Some(w) = world().await else { return };
    let a = w.agency("secret-of-a", json!({})).await;
    let b = w.agency("secret-of-b", json!({})).await;
    let off = w
        .agency("secret-of-off", json!({ "inbound.providers": [] }))
        .await;
    let unset = w.agency("secret-of-unset", json!({})).await;
    w.s.kernel
        .delete_secret(&unset.admin, SECRET, None)
        .await
        .unwrap();
    let lost = w.agency("secret-of-lost", json!({})).await;
    w.lose_key(&lost).await;
    let body = joined("m-1", &a);
    let id = |t: &Agency| t.tenant.0.to_string();
    let good = |s: &str| vec![(HEADER, sign(s, now(), &body))];
    let mut changed = body.clone();
    changed.push(b' ');
    let twice = [good("secret-of-a"), good("wrong")].concat();
    let hour = TimeDelta::hours(1);
    let old = vec![(HEADER, sign("secret-of-a", now() - hour, &body))];
    let early = vec![(HEADER, sign("secret-of-a", now() + hour, &body))];
    let none = Uuid::new_v4().to_string();
    let cases: [Case; 15] = [
        ("NO SIGNATURE", id(&a), "simulator", vec![], &body),
        (
            "GARBLED SIGNATURE",
            id(&a),
            "simulator",
            vec![(HEADER, "t=1,v1=zz".into())],
            &body,
        ),
        (
            "SIGNED WITH ANOTHER SECRET",
            id(&a),
            "simulator",
            good("wrong"),
            &body,
        ),
        (
            "SIGNED FOR ANOTHER AGENCY",
            id(&b),
            "simulator",
            good("secret-of-a"),
            &body,
        ),
        (
            "A CHANGED BODY",
            id(&a),
            "simulator",
            good("secret-of-a"),
            &changed,
        ),
        ("TWO SIGNATURES", id(&a), "simulator", twice, &body),
        ("AN OLD MESSAGE", id(&a), "simulator", old, &body),
        (
            "A MESSAGE FROM THE FUTURE",
            id(&a),
            "simulator",
            early,
            &body,
        ),
        (
            "A PROVIDER SWITCHED OFF",
            id(&off),
            "simulator",
            good("secret-of-off"),
            &body,
        ),
        (
            "A PROVIDER WITH NO SECRET",
            id(&unset),
            "simulator",
            good("secret-of-unset"),
            &body,
        ),
        (
            "A SECRET THAT DOES NOT OPEN",
            id(&lost),
            "simulator",
            vec![],
            &body,
        ),
        (
            "A SECRET THAT DOES NOT OPEN, SIGNED,",
            id(&lost),
            "simulator",
            good("secret-of-lost"),
            &body,
        ),
        (
            "AN UNKNOWN PROVIDER",
            id(&a),
            "other",
            good("secret-of-a"),
            &body,
        ),
        (
            "AN UNKNOWN AGENCY",
            none,
            "simulator",
            good("secret-of-a"),
            &body,
        ),
        (
            "NOT AN AGENCY",
            "x".into(),
            "simulator",
            good("secret-of-a"),
            &body,
        ),
    ];
    let mut answers = std::collections::BTreeSet::new();
    for (what, tenant, provider, headers, body) in cases {
        let r = w.post(&tenant, provider, &headers, body.to_vec()).await;
        assert!(is_refused(&r), "{what} WAS NOT REFUSED: {r:?}");
        answers.insert(r.1.to_string());
    }
    assert_eq!(
        answers.len(),
        1,
        "the answers tell the cases apart: {answers:?}"
    );
    for t in [&a, &b, &off, &unset, &lost] {
        assert_eq!(w.effects(t.tenant).await, (0, 0), "a refused message acted");
    }
    // The walls above are not a broken test: the same message, genuine, is handled.
    assert_eq!(w.send(&a, now(), &body).await.0, 200);
}

/// Each agency's own window and size, and the platform's above them.
#[tokio::test]
async fn an_agency_narrows_the_window_and_the_size_for_itself_only() {
    let Some(w) = world_with(
        DevAuth::generate().into(),
        &[("inbound.body_max_bytes", json!(4096))],
    )
    .await
    else {
        return;
    };
    let tight = json!({ "inbound.window_seconds": 30, "inbound.body_max_bytes": 1024 });
    let a = w.agency("secret-of-a", tight).await;
    let b = w.agency("secret-of-b", json!({})).await;
    let late = now() - TimeDelta::seconds(120);
    let r = w.send(&a, late, &joined("late", &a)).await;
    assert!(
        is_refused(&r),
        "THE AGENCY'S OWN WINDOW DOES NOT HOLD: {r:?}"
    );
    assert_eq!(w.send(&b, late, &joined("late", &b)).await.0, 200);
    let padded = |id: &str, t: &Agency, n: usize| {
        let mut body = joined(id, t);
        body.resize(n, b' ');
        body
    };
    let r = w.send(&a, now(), &padded("big", &a, 1025)).await;
    assert_eq!(
        (r.0, &r.1["code"], &r.1["params"]["max"]),
        (413, &json!("inbound.too_large"), &json!(1024)),
        "THE AGENCY'S OWN SIZE LIMIT DOES NOT HOLD"
    );
    assert_eq!(w.effects(a.tenant).await, (0, 0));
    assert_eq!(w.send(&b, now(), &padded("big", &b, 1025)).await.0, 200);
    // Over the platform's limit: refused for anyone, before the agency or the signature is looked at.
    let none = Uuid::new_v4().to_string();
    let r = w.post(&none, "simulator", &[], vec![b' '; 4097]).await;
    assert_eq!(
        (r.0, &r.1["params"]["max"]),
        (413, &json!(4096)),
        "THE PLATFORM'S SIZE LIMIT DOES NOT HOLD"
    );
    // An agency only narrows: a value over the platform's is refused by the settings write.
    let wide = json!({ "inbound.body_max_bytes": 8192 });
    let r = w.set(&b.admin, 1, wide).await;
    assert!(r.is_err(), "an agency raised the size limit: {r:?}");
}

/// A message its rules refuse leaves nothing, so the provider's next try runs again.
#[tokio::test]
async fn a_message_a_rule_refuses_leaves_no_trace_and_may_come_again() {
    let Some(w) = world().await else { return };
    let mut a = w.agency("secret-of-a", json!({})).await;
    let tutor = std::mem::replace(&mut a.tutor, Uuid::new_v4());
    let r = w.send(&a, now(), &joined("m-1", &a)).await;
    assert_eq!(r.1["code"], "presence.not_a_participant", "{r:?}");
    assert_eq!(
        w.effects(a.tenant).await,
        (0, 0),
        "A REFUSED MESSAGE WAS KEPT AS HANDLED"
    );
    a.tutor = tutor;
    let r = w.send(&a, now(), &joined("m-1", &a)).await;
    assert_eq!(r, (200, json!({ "status": "handled" })));
    // Another agency's session does not exist here.
    let b = w.agency("secret-of-b", json!({})).await;
    let r = w.send(&b, now(), &joined("m-2", &a)).await;
    assert_eq!(r.0, 404, "ANOTHER AGENCY'S SESSION WAS REACHED: {r:?}");
    // Kinds nobody acts on, and bodies that do not read, change nothing.
    let other = json!({ "id": "m-3", "kind": "room.finished" }).to_string();
    let r = w.send(&a, now(), other.as_bytes()).await;
    assert_eq!(r, (200, json!({ "status": "ignored" })));
    let long = "x".repeat(10_000);
    let id = |id: &str| json!({ "id": id, "kind": "participant.joined", "data": {} }).to_string();
    let ids = [id(""), id("a\u{7}b"), id(&long)];
    for bad in [
        &ids[0],
        &ids[1],
        &ids[2],
        "not json",
        r#"{"id":"m-4","kind":"participant.joined","data":{}}"#,
    ] {
        let r = w.send(&a, now(), bad.as_bytes()).await;
        assert_eq!((r.0, &r.1["code"]), (422, &json!("inbound.malformed")));
    }
    assert_eq!(w.effects(a.tenant).await, (1, 1));
}

/// Counts its runs, slowly enough that a second copy arrives while the first still runs.
struct Slow(std::sync::atomic::AtomicUsize);

impl InboundHandler for Slow {
    fn handles(&self, _: &str) -> bool {
        true
    }
    async fn run<U: Records + Settings>(
        &self,
        _: &U,
        _: &RequestCtx,
        _: &InboundMessage,
    ) -> PortResult<()> {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(200)).await;
        Ok(())
    }
}

#[tokio::test]
async fn copies_arriving_at_once_act_once_and_only_the_webhook_principal_receives() {
    let Some(w) = world().await else { return };
    let a = w.agency("secret-of-a", json!({})).await;
    let m = InboundMessage {
        id: "m-1".into(),
        kind: "any".into(),
        signed_at: now(),
        data: J::Null,
    };
    let slow = Slow(Default::default());
    let k = &w.s.kernel;
    let hook = RequestCtx::system(a.tenant, kernel_api::Cause::Webhook);
    let got = tokio::join!(
        k.receive_inbound(&hook, "simulator", &m, &slow),
        k.receive_inbound(&hook, "simulator", &m, &slow),
        k.receive_inbound(&hook, "simulator", &m, &slow),
    );
    let got = [got.0.unwrap(), got.1.unwrap(), got.2.unwrap()];
    assert_eq!(
        (
            got.iter().filter(|r| **r == Received::Handled).count(),
            slow.0.load(std::sync::atomic::Ordering::SeqCst)
        ),
        (1, 1),
        "COPIES ARRIVING AT ONCE ACTED MORE THAN ONCE: {got:?}"
    );
    // The same id from another provider, or in another agency, is another message.
    let b = w.agency("secret-of-b", json!({})).await;
    let other = RequestCtx::system(b.tenant, kernel_api::Cause::Webhook);
    for (ctx, provider) in [(&hook, "other"), (&other, "simulator")] {
        let r = k.receive_inbound(ctx, provider, &m, &slow).await.unwrap();
        assert_eq!(
            r,
            Received::Handled,
            "an id is not one agency's and provider's own"
        );
    }
    let r = k.receive_inbound(&a.admin, "simulator", &m, &slow).await;
    assert_eq!(
        r,
        Err(kernel_api::PortError::Forbidden),
        "A PERSON RAN A PROVIDER'S MESSAGE"
    );
}

/// An address that keeps sending refused messages is stopped; another address, and genuine messages, are not.
#[tokio::test]
async fn refused_messages_are_limited_per_client_address() {
    let sign_in = SignIn::new(
        OidcConfig {
            issuer: "https://id.example.test".into(),
            audience: "platform".into(),
            jwks_url: "https://id.example.test/keys".into(),
            cache: Duration::from_secs(600),
            refetch: Duration::from_secs(30),
            leeway_seconds: 30,
            max_bytes: 65536,
            fetch_timeout: Duration::from_secs(5),
        },
        "https://id.example.test/userinfo".into(),
        RedeemLimits {
            per_subject: 1,
            per_address: 1,
            keys_max: 100,
        },
        Some(ADDRESS),
    )
    .unwrap();
    let limit = [("inbound.refused_per_minute_address", json!(3))];
    let Some(w) = world_with(Auth::Oidc(Box::new(sign_in)), &limit).await else {
        return;
    };
    let a = w.agency("secret-of-a", json!({})).await;
    let id = a.tenant.0.to_string();
    let from = |ip: &str| (ADDRESS, ip.to_string());
    let body = joined("m-1", &a);
    let signed = |ip: &str| vec![from(ip), (HEADER, sign(a.secret, now(), &body))];
    for _ in 0..5 {
        let r = w
            .post(&id, "simulator", &signed("192.0.2.1"), body.clone())
            .await;
        assert_eq!(r.0, 200, "genuine messages are counted: {r:?}");
    }
    for _ in 0..3 {
        let r = w
            .post(&id, "simulator", &[from("192.0.2.1")], body.clone())
            .await;
        assert!(is_refused(&r), "{r:?}");
    }
    let r = w
        .post(&id, "simulator", &[from("192.0.2.1")], body.clone())
        .await;
    assert_eq!(
        (r.0, &r.1["params"]["scope"]),
        (429, &json!("address")),
        "REFUSED MESSAGES ARE NOT LIMITED"
    );
    let r = w
        .post(&id, "simulator", &signed("192.0.2.2"), body.clone())
        .await;
    assert_eq!(r.0, 200, "another address is stopped too: {r:?}");
    let r = w.post(&id, "simulator", &[], body.clone()).await;
    assert_eq!(r.1["code"], "edge.client_address_missing", "{r:?}");
    // A secret that does not open costs database work like any other refusal, so it is counted too.
    w.lose_key(&a).await;
    let mut last = 0;
    for _ in 0..4 {
        last = w
            .post(&id, "simulator", &[from("192.0.2.3")], body.clone())
            .await
            .0;
    }
    assert_eq!(last, 429, "UNCHECKED MESSAGES ARE NOT LIMITED");
}

/// The video server's address counts refusals per client address like the entry of every other provider
/// (k-video-webhooks, review rev7 #487). No video server is needed: without one, every event is refused all the same.
#[tokio::test]
async fn refused_video_events_are_limited_per_client_address() {
    let sign_in = SignIn::new(
        OidcConfig {
            issuer: "https://id.example.test".into(),
            audience: "platform".into(),
            jwks_url: "https://id.example.test/keys".into(),
            cache: Duration::from_secs(600),
            refetch: Duration::from_secs(30),
            leeway_seconds: 30,
            max_bytes: 65536,
            fetch_timeout: Duration::from_secs(5),
        },
        "https://id.example.test/userinfo".into(),
        RedeemLimits {
            per_subject: 1,
            per_address: 1,
            keys_max: 100,
        },
        Some(ADDRESS),
    )
    .unwrap();
    let limit = [("inbound.refused_per_minute_address", json!(3))];
    let Some(w) = world_with(Auth::Oidc(Box::new(sign_in)), &limit).await else {
        return;
    };
    let event = |ip: &str| {
        let headers = vec![
            (ADDRESS, ip.to_string()),
            ("authorization", "not-a-token".into()),
        ];
        let w = &w;
        async move {
            w.post_to("/v1/inbound/livekit", &headers, b"{}".to_vec())
                .await
        }
    };
    for _ in 0..3 {
        let r = event("192.0.2.1").await;
        assert!(is_refused(&r), "{r:?}");
    }
    let r = event("192.0.2.1").await;
    assert_eq!(
        (r.0, &r.1["params"]["scope"]),
        (429, &json!("address")),
        "REFUSED VIDEO EVENTS ARE NOT LIMITED"
    );
    let r = event("192.0.2.2").await;
    assert!(is_refused(&r), "another address is stopped too: {r:?}");
}
