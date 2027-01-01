//! Sign-in over HTTP with the identity provider (ADR 006, `server::auth`, `server::signin`): a local identity provider
//! (key set and userinfo served by a local HTTP server, RSA keys made per run; nothing live, nothing paid), staff
//! inviting through the pack's commands, the first sign-in redeeming the invitation, and every refusal after the
//! positive case on the same data (GQ1).
#![cfg(feature = "testkit")]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use adapter_channels::CaptureChannels;
use axum::Router;
use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, Request, StatusCode};
use axum::routing::get;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use http_body_util::BodyExt;
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use kernel::testkit::TestDb;
use kernel::{Automations, Dispatcher, SystemClock};
use kernel_api::messaging::Message;
use kernel_api::{ActorId, Clock, TenantId, Uuid};
use rsa::pkcs1::EncodeRsaPrivateKey;
use rsa::traits::PublicKeyParts;
use rsa::{RsaPrivateKey, RsaPublicKey};
use serde_json::{Value as J, json};
use server::auth::{Auth, RedeemLimits, SignIn};
use server::oidc::OidcConfig;
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

const ISS: &str = "https://id.example.test";
const AUD: &str = "platform-project";
const APP: &str = "https://app.example.test/";

struct Key {
    kid: &'static str,
    private: RsaPrivateKey,
}

static TRUSTED: LazyLock<Key> = LazyLock::new(|| Key {
    kid: "k1",
    private: RsaPrivateKey::new(&mut rand::thread_rng(), 2048).unwrap(),
});
static ATTACKER: LazyLock<Key> = LazyLock::new(|| Key {
    kid: "k1",
    private: RsaPrivateKey::new(&mut rand::thread_rng(), 2048).unwrap(),
});

impl Key {
    fn jwk(&self) -> J {
        let p = RsaPublicKey::from(&self.private);
        json!({ "kty": "RSA", "alg": "RS256", "kid": self.kid,
            "n": URL_SAFE_NO_PAD.encode(p.n().to_bytes_be()), "e": URL_SAFE_NO_PAD.encode(p.e().to_bytes_be()) })
    }
    fn token(&self, sub: &str) -> String {
        let mut h = Header::new(Algorithm::RS256);
        h.kid = Some(self.kid.into());
        let now = chrono::Utc::now().timestamp();
        let c = json!({ "iss": ISS, "aud": [AUD], "sub": sub, "client_id": "client-1", "jti": Uuid::new_v4(), "iat": now, "exp": now + 300 });
        let k = EncodingKey::from_rsa_der(self.private.to_pkcs1_der().unwrap().as_bytes());
        jsonwebtoken::encode(&h, &c, &k).unwrap()
    }
}

/// What the local provider's userinfo answers per subject: (email, `email_verified` as sent, the `sub` it reports);
/// how often it was asked; and the subjects whose token it refuses (401).
#[derive(Default)]
struct Idp {
    users: Mutex<BTreeMap<String, (String, J, String)>>,
    calls: AtomicUsize,
    refused: Mutex<BTreeSet<String>>,
}

/// The subject of the bearer token (the local provider trusts its own tokens; the platform verifies them). Strict
/// like a provider may be: exactly `Bearer <token>`, anything else (another spelling of the scheme included) is
/// `None`, answered 401, so a test sees what the platform forwards.
fn sub_of(h: &HeaderMap) -> Option<String> {
    let t = h
        .get("authorization")?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")?;
    let payload = t.split('.').nth(1)?;
    let c: J = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()?;
    Some(c["sub"].as_str()?.to_string())
}

async fn userinfo(State(i): State<Arc<Idp>>, h: HeaderMap) -> (StatusCode, String) {
    i.calls.fetch_add(1, Ordering::SeqCst);
    let Some(sub) = sub_of(&h) else {
        return (StatusCode::UNAUTHORIZED, String::new());
    };
    if i.refused.lock().unwrap().contains(&sub) {
        return (StatusCode::UNAUTHORIZED, String::new());
    }
    let body = match i.users.lock().unwrap().get(&sub) {
        Some((email, verified, said)) => {
            json!({ "sub": said, "email": email, "email_verified": verified }).to_string()
        }
        None => json!({ "sub": sub }).to_string(),
    };
    (StatusCode::OK, body)
}

struct W {
    db: TestDb,
    s: Shared,
    idp: Arc<Idp>,
    a: TenantId,
    b: TenantId,
    net: Uuid,
    tutor: Uuid,
    parent: Uuid,
    staff: String,
    /// The client-address header lines the requests carry (the edge's header); none sends no header.
    address: Mutex<Vec<String>>,
    /// What sign-in logged (`SignIn::with_log`), line by line.
    logs: Arc<Mutex<Vec<String>>>,
}

const ADDRESS_HEADER: &str = "x-client-address";

async fn world() -> Option<W> {
    world_with(RedeemLimits {
        per_subject: 50,
        per_address: 500,
        keys_max: 10_000,
    })
    .await
}

async fn world_with(limits: RedeemLimits) -> Option<W> {
    let db = TestDb::new().await?;
    let idp = Arc::new(Idp::default());
    let keys = json!({ "keys": [TRUSTED.jwk()] }).to_string();
    let r = Router::new()
        .route("/keys", get(move || async move { keys.clone() }))
        .route("/userinfo", get(userinfo))
        .with_state(idp.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, r).await.unwrap() });
    let cfg = OidcConfig {
        issuer: ISS.into(),
        audience: AUD.into(),
        jwks_url: format!("{base}/keys"),
        cache: Duration::from_secs(600),
        refetch: Duration::from_secs(30),
        leeway_seconds: 30,
        max_bytes: 65536,
        fetch_timeout: Duration::from_secs(5),
    };
    let sign_in = SignIn::new(
        cfg,
        format!("{base}/userinfo"),
        limits,
        Some(ADDRESS_HEADER),
    )
    .unwrap();
    let logs = Arc::new(Mutex::new(Vec::new()));
    let sink = logs.clone();
    let sign_in = sign_in.with_log(Arc::new(move |l: &str| sink.lock().unwrap().push(l.into())));

    let (a, b) = (TenantId(Uuid::new_v4()), TenantId(Uuid::new_v4()));
    db.add_tenant(a, false).await;
    db.add_tenant(b, false).await;
    let net = Uuid::new_v4();
    db.add_org(a, &[(net, None)]).await;
    db.add_org(b, &[(Uuid::new_v4(), None)]).await;
    let (staff, tutor, parent) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.bootstrap_member(a, ActorId(staff), net, "coordinator", &[net])
        .await;
    db.bootstrap_member(a, ActorId(tutor), net, "tutor", &[])
        .await;
    db.bootstrap_member(a, ActorId(parent), net, "parent", &[])
        .await;
    // The staff member signed in before (an earlier invitation): account and link as a redeemed one leaves them.
    let account = Uuid::new_v4();
    db.exec(&format!(
        "INSERT INTO accounts (id, issuer, subject) VALUES ('{account}', '{ISS}', 'staff-1');
         INSERT INTO account_links (tenant_id, id, account_id, actor_id) VALUES ('{}', '{}', '{account}', '{staff}')",
        a.0,
        Uuid::new_v4()
    ))
    .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let m = manifest::tutoring();
    let s = Arc::new(AppState {
        kernel: Arc::new(
            db.kernel(clock.clone())
                .with_platform_setting("messaging.app_url", APP.into())
                .unwrap()
                // This clock is the real one: a night run would hold every email until the morning.
                .with_platform_setting("messaging.quiet_hours_channels", json!([]))
                .unwrap(),
        ),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: m,
        occurrence_blueprint: Arc::new(m.blueprint("occurrence").cloned().unwrap()),
        auth: Auth::Oidc(Box::new(sign_in)),
        edge: Default::default(),
        test_clock,
    });
    Some(W {
        db,
        s,
        idp,
        a,
        b,
        net,
        tutor,
        parent,
        staff: TRUSTED.token("staff-1"),
        address: Mutex::new(vec!["192.0.2.1".into()]),
        logs,
    })
}

impl W {
    async fn req(
        &self,
        method: &str,
        path: &str,
        tok: &str,
        tenant: Option<TenantId>,
        body: Option<J>,
    ) -> (StatusCode, J) {
        self.req_as(method, path, Some(&format!("Bearer {tok}")), tenant, body)
            .await
    }

    /// A request with the whole `Authorization` value as given (another spelling of the scheme), or none.
    async fn req_as(
        &self,
        method: &str,
        path: &str,
        authorization: Option<&str>,
        tenant: Option<TenantId>,
        body: Option<J>,
    ) -> (StatusCode, J) {
        let mut b = Request::builder().method(method).uri(path);
        if let Some(a) = authorization {
            b = b.header("authorization", a);
        }
        for line in self.address.lock().unwrap().iter() {
            b = b.header(ADDRESS_HEADER, line.as_str());
        }
        if let Some(t) = tenant {
            b = b.header("x-tenant", t.0.to_string());
        }
        let req = match body {
            Some(j) => b
                .header("content-type", "application/json")
                .body(Body::from(j.to_string()))
                .unwrap(),
            None => b.body(Body::empty()).unwrap(),
        };
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    fn user(&self, sub: &str, email: &str, verified: bool) {
        self.idp
            .users
            .lock()
            .unwrap()
            .insert(sub.into(), (email.into(), json!(verified), sub.into()));
    }

    /// Staff create and send an invitation through the pack's routes; returns its id.
    async fn invite(&self, actor: Uuid, email: &str) -> Uuid {
        self.invite_as(actor, email, J::Null).await
    }

    /// The same, with the welcome `kind` its message uses.
    async fn invite_as(&self, actor: Uuid, email: &str, kind: J) -> Uuid {
        let (st, j) = self
            .req(
                "POST",
                "/v1/records/invitation",
                &self.staff,
                Some(self.a),
                Some(json!({ "org_unit_id": self.net, "actor_id": actor, "email": email, "kind": kind })),
            )
            .await;
        assert!(st.is_success(), "create: {st} {j}");
        let id = Uuid::parse_str(j["id"].as_str().unwrap()).unwrap();
        let (st, j) = self
            .req(
                "POST",
                &format!("/v1/commands/invitations/{id}/invite"),
                &self.staff,
                Some(self.a),
                Some(json!({ "inputs": { "valid_hours": 24 } })),
            )
            .await;
        assert!(st.is_success(), "invite: {st} {j}");
        assert_eq!(j["record"]["status"], "open");
        id
    }

    async fn redeem(&self, inv: Uuid, tok: &str, tenant: TenantId) -> (StatusCode, J) {
        self.req(
            "POST",
            &format!("/v1/sign-in/invitations/{inv}/redeem"),
            tok,
            Some(tenant),
            None,
        )
        .await
    }

    /// Runs what is due and returns what the agency's people were sent, as the adapter gets it.
    async fn sent(&self) -> Vec<Message> {
        let k = self.s.kernel.clone();
        Automations::new(k.clone()).drain(self.a).await.unwrap();
        let cap = Arc::new(CaptureChannels::new());
        let d = Dispatcher::new(k, cap.clone()).unwrap();
        d.drain(self.a).await.unwrap();
        cap.captured(self.a)
    }

    /// What the app does with a link: it opens the invitation in the agency the link names, in the link's round.
    async fn follow(&self, link: &J, tok: &str) -> (StatusCode, J) {
        let page = format!("{APP}#/page.invitation?");
        let args = link
            .as_str()
            .unwrap()
            .strip_prefix(&page)
            .expect("the page");
        let arg: BTreeMap<&str, &str> = args.split('&').filter_map(|a| a.split_once('=')).collect();
        let round: i64 = arg["round"].parse().unwrap();
        let path = format!("/v1/sign-in/invitations/{}/redeem", arg["id"]);
        let agency = TenantId(Uuid::parse_str(arg["agency"]).unwrap());
        let body = json!({ "round": round });
        self.req("POST", &path, tok, Some(agency), Some(body)).await
    }

    /// What the link's page asks before any sign-in: no token.
    async fn shown(&self, inv: &str, round: Option<&str>, tenant: Option<TenantId>) -> (u16, J) {
        let round = round.map(|r| format!("?round={r}")).unwrap_or_default();
        let path = format!("/v1/sign-in/invitations/{inv}{round}");
        let (st, j) = self.req_as("GET", &path, None, tenant, None).await;
        (st.as_u16(), j)
    }

    async fn list(&self, tok: &str, tenant: Option<TenantId>) -> (StatusCode, String) {
        let (st, j) = self.req("GET", "/v1/occurrences", tok, tenant, None).await;
        (st, j["code"].as_str().unwrap_or("").to_string())
    }
}

#[tokio::test]
async fn an_invited_tutor_signs_in_once_and_only_in_their_tenant() {
    let Some(w) = world().await else { return };
    let inv = w.invite(w.tutor, "tutor@example.test").await;
    let tok = TRUSTED.token("tutor-1");
    w.user("tutor-1", "Tutor@Example.test", true);
    // Before the invitation is redeemed, the subject is nobody.
    assert_eq!(
        w.list(&tok, Some(w.a)).await,
        (StatusCode::FORBIDDEN, "identity.unknown_account".into()),
        "unknown subject refused"
    );
    let (st, j) = w.redeem(inv, &tok, w.a).await;
    assert_eq!(
        (st, j["actor"].as_str()),
        (StatusCode::OK, Some(w.tutor.to_string().as_str()))
    );
    assert_eq!(w.list(&tok, Some(w.a)).await.0, StatusCode::OK);
    // Another tenant's token: the same signed-in person asking for tenant B.
    assert_eq!(
        w.list(&tok, Some(w.b)).await,
        (StatusCode::FORBIDDEN, "identity.not_member".into()),
        "token of tenant A refused in tenant B"
    );
    assert_eq!(
        w.list(&tok, None).await,
        (StatusCode::BAD_REQUEST, "auth.tenant_missing".into()),
        "a request without a tenant refused"
    );
    // Invitation reuse, by the same subject and by another one with the invited email: the state is told only after
    // the email check. Someone with another email learns nothing about the state.
    for sub in ["tutor-1", "tutor-2"] {
        w.user(sub, "tutor@example.test", true);
        let (st, j) = w.redeem(inv, &TRUSTED.token(sub), w.a).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (StatusCode::CONFLICT, Some("identity.invitation_not_open")),
            "invitation reuse refused"
        );
    }
    w.user("stranger", "someone@example.test", true);
    let (st, j) = w.redeem(inv, &TRUSTED.token("stranger"), w.a).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (
            StatusCode::FORBIDDEN,
            Some("identity.invitation_email_mismatch")
        ),
        "a used invitation tells someone else only that the email differs"
    );
    assert_eq!(w.db.count(w.a, "account_links").await, 2);
}

/// Everyone invited reads the welcome for the kind of person they are, at the invited address, with a link that signs
/// them in once. The outbox holds neither the address nor the link.
#[tokio::test]
async fn each_kind_of_person_is_written_to_and_signs_in_once_through_the_link() {
    let Some(w) = world().await else { return };
    for (kind, role, scope) in [
        (json!("online"), "tutor", vec![]),
        (json!("on_site"), "tutor", vec![]),
        (json!("family"), "parent", vec![]),
        (json!("volunteer"), "tutor", vec![]),
        (json!("staff"), "coordinator", vec![w.net]),
        (J::Null, "coordinator", vec![w.net]),
    ] {
        let who = Uuid::new_v4();
        w.db.bootstrap_member(w.a, ActorId(who), w.net, role, &scope)
            .await;
        let name = kind.as_str().unwrap_or("staff").to_string();
        let (sub, email) = (format!("sub-{who}"), format!("p-{who}@example.test"));
        w.invite_as(who, &email, kind).await;
        let got = w.sent().await;
        assert_eq!(got.len(), 1, "one message for {name}");
        let m = &got[0];
        assert_eq!(
            (m.template.as_str(), m.address.as_deref(), m.to),
            (
                format!("message.invitation.{name}").as_str(),
                Some(email.as_str()),
                who
            ),
            "the welcome of {name}"
        );
        assert_eq!(m.params["valid_hours"], 24);
        let kept = format!(
            "SELECT count(*) FROM deliveries d WHERE d::text LIKE '%{email}%' OR d::text LIKE '%{APP}%'"
        );
        assert_eq!(w.db.scalar(&kept).await, 0, "the outbox keeps no address");
        w.user(&sub, &email, true);
        let tok = TRUSTED.token(&sub);
        let link = &m.params["activation_link"];
        let (st, j) = w.follow(link, &tok).await;
        assert_eq!(st, StatusCode::OK, "{name} signs in through the link: {j}");
        assert_eq!(j["actor"], json!(who));
        let (st, j) = w.follow(link, &tok).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (StatusCode::CONFLICT, Some("identity.invitation_not_open")),
            "the link of {name} works once"
        );
    }
}

/// Sent again, expired or not: a new message, a new end, and only its link works. Who is not the invitee learns none of
/// it, and an app that names no round holds the first link.
#[tokio::test]
async fn an_invitation_sent_again_leaves_only_its_newest_link_working() {
    let Some(w) = world().await else { return };
    let email = "parent@example.test";
    let inv = w.invite_as(w.parent, email, json!("family")).await;
    let first = w.sent().await.remove(0).params["activation_link"].clone();
    let past = "UPDATE invitations SET expires_at = now() - interval '1 minute'";
    w.db.exec(past).await;
    let again = format!("/v1/commands/invitations/{inv}/resend");
    let inputs = json!({ "inputs": { "valid_hours": 48 } });
    let (st, j) = w
        .req("POST", &again, &w.staff, Some(w.a), Some(inputs))
        .await;
    assert!(st.is_success(), "resend: {st} {j}");
    let got = w.sent().await;
    assert_eq!(got.len(), 1, "an invitation sent again is a new message");
    assert_eq!(got[0].params["valid_hours"], 48);
    let newest = &got[0].params["activation_link"];
    assert_ne!(*newest, first, "a new message has a new link");

    let (other, tok) = (TRUSTED.token("stranger"), TRUSTED.token("parent-1"));
    w.user("stranger", "someone@example.test", true);
    w.user("parent-1", email, true);
    let (_, j) = w.follow(&first, &other).await;
    assert_eq!(
        j["code"], "identity.invitation_email_mismatch",
        "someone else learns that it was sent again"
    );
    let replaced = (StatusCode::CONFLICT, json!("identity.invitation_replaced"));
    let (st, j) = w.follow(&first, &tok).await;
    assert_eq!(
        (st, j["code"].clone()),
        replaced,
        "the link sent before still works"
    );
    let (st, j) = w.redeem(inv, &tok, w.a).await;
    assert_eq!(
        (st, j["code"].clone()),
        replaced,
        "no round means the first"
    );
    let bad = format!("/v1/sign-in/invitations/{inv}/redeem");
    let (st, j) = w
        .req("POST", &bad, &tok, Some(w.a), Some(json!({ "round": "x" })))
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("field.wrong_type"))
    );
    let (st, j) = w.follow(newest, &tok).await;
    assert_eq!(st, StatusCode::OK, "the newest link: {j}");
}

/// Before any sign-in, a link shows who invites, as what and until when, and nothing else; looking uses nothing up. Every
/// link that would sign nobody in gets one answer, to the letter.
#[tokio::test]
async fn the_page_of_a_link_shows_who_invites_and_nothing_of_a_dead_one() {
    let Some(w) = world().await else { return };
    let dead = w
        .shown(&Uuid::new_v4().to_string(), Some("1"), Some(w.a))
        .await;
    assert_eq!(
        (dead.0, dead.1["code"].as_str()),
        (404, Some("identity.invitation_unusable")),
        "an unknown link has an answer of its own"
    );
    w.db.exec(&format!(
        "UPDATE org_units SET name = 'North school' WHERE id = '{}'",
        w.net
    ))
    .await;
    // A role at another unit is not said.
    let away = Uuid::new_v4();
    w.db.add_org(w.a, &[(away, Some(w.net))]).await;
    w.db.exec(&format!(
        "INSERT INTO org_closure (tenant_id, ancestor, descendant) VALUES ('{}', '{}', '{away}')",
        w.a.0, w.net
    ))
    .await;
    w.db.bootstrap_member(w.a, ActorId(w.tutor), away, "learner", &[])
        .await;
    // Nor one that has ended.
    w.db.bootstrap_member(w.a, ActorId(w.tutor), w.net, "referent", &[])
        .await;
    w.db.exec(
        "UPDATE memberships SET ends_at = now() - interval '1 minute' WHERE role = 'referent'",
    )
    .await;
    let inv = w.invite(w.tutor, "tutor@example.test").await;
    let link = inv.to_string();
    let rows = "SELECT count(*) FROM audit_log";
    let trail = w.db.scalar(rows).await;
    for round in [Some("1"), None, Some("1")] {
        let (st, j) = w.shown(&link, round, Some(w.a)).await;
        assert_eq!(st, 200, "a link looked at before is dead: {j}");
        let keys: Vec<&String> = j.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["from", "roles", "expires_at"], "a page shows more");
        assert_eq!(j["from"], "North school");
        assert_eq!(
            j["roles"],
            json!(["tutor"]),
            "a role at another unit, or an ended one, is said"
        );
        let until =
            chrono::DateTime::parse_from_rfc3339(j["expires_at"].as_str().unwrap()).unwrap();
        let left = (until.to_utc() - chrono::Utc::now()).num_minutes();
        assert!(
            (23 * 60..=24 * 60).contains(&left),
            "another end is said: {j}"
        );
    }
    assert_eq!(
        w.db.scalar(rows).await,
        trail,
        "looking at a link is written down"
    );

    let refused = async |what: &str, link: &str, round: Option<&str>, tenant: TenantId| {
        assert_eq!(w.shown(link, round, Some(tenant)).await, dead, "{what}");
    };
    refused("another agency's", &link, None, w.b).await;
    refused("an unknown agency", &link, None, TenantId(Uuid::new_v4())).await;
    refused("no id at all", "not-a-uuid", None, w.a).await;
    refused("no round at all", &link, Some("x"), w.a).await;
    for round in ["2", "0", "-1", "9223372036854775807"] {
        refused("a round never sent", &link, Some(round), w.a).await;
    }
    // Expired, then sent again: the newest link alone.
    let past = format!(
        "UPDATE invitations SET expires_at = now() - interval '1 minute' WHERE id = '{inv}'"
    );
    w.db.exec(&past).await;
    refused("expired", &link, None, w.a).await;
    let run = async |inv: Uuid, command: &str, inputs: J| {
        let path = format!("/v1/commands/invitations/{inv}/{command}");
        let (st, j) = w
            .req("POST", &path, &w.staff, Some(w.a), Some(inputs))
            .await;
        assert!(st.is_success(), "{command}: {st} {j}");
    };
    run(inv, "resend", json!({ "inputs": { "valid_hours": 24 } })).await;
    refused("replaced", &link, None, w.a).await;
    assert_eq!(
        w.shown(&link, Some("2"), Some(w.a)).await.0,
        200,
        "the newest link"
    );
    // A person who is a parent too, and lost the tutor's role; then everything.
    w.db.bootstrap_member(w.a, ActorId(w.tutor), w.net, "parent", &[])
        .await;
    let roles = async || w.shown(&link, Some("2"), Some(w.a)).await.1["roles"].clone();
    assert_eq!(roles().await, json!(["parent", "tutor"]), "both, in order");
    let record = w.person_record(w.tutor, "tutor", "suspended").await;
    assert_eq!(roles().await, json!(["parent"]), "a lost role is said");
    let only = "UPDATE memberships SET ends_at = now() - interval '1 minute' WHERE role IN ('parent', 'learner') AND actor_id = ";
    w.db.exec(&format!("{only}'{}'", w.tutor)).await;
    refused("someone whose access is closed", &link, Some("2"), w.a).await;
    w.set_status(record, "active").await;
    // Another open invitation of someone who signs in by now.
    let twin = w.invite(w.tutor, "tutor@example.test").await;
    let tok = TRUSTED.token("tutor-1");
    w.user("tutor-1", "tutor@example.test", true);
    let path = format!("/v1/sign-in/invitations/{inv}/redeem");
    let body = Some(json!({ "round": 2 }));
    let (st, j) = w.req("POST", &path, &tok, Some(w.a), body).await;
    assert_eq!(st, StatusCode::OK, "looking used the link up: {j}");
    refused("used", &link, Some("2"), w.a).await;
    refused("used, in no round", &link, Some("0"), w.a).await;
    refused("someone who signs in", &twin.to_string(), None, w.a).await;
    let back = w.invite(w.parent, "parent@example.test").await;
    run(back, "withdraw", json!({})).await;
    refused("withdrawn", &back.to_string(), None, w.a).await;
    // The staff member who invited has left: nobody vouches for the invitation any more.
    let last = w.invite(w.parent, "parent@example.test").await.to_string();
    assert_eq!(w.shown(&last, None, Some(w.a)).await.0, 200);
    let left =
        "UPDATE memberships SET ends_at = now() - interval '1 minute' WHERE role = 'coordinator'";
    w.db.exec(left).await;
    refused("nobody vouches", &last, None, w.a).await;
}

/// What a link answers to someone signed out: the status, every header and the body.
async fn whole_answer(w: &W, link: &str) -> (u16, Vec<(String, String)>, String) {
    let mut req = Request::builder()
        .uri(format!("/v1/sign-in/invitations/{link}"))
        .header("x-tenant", w.a.0.to_string());
    for line in w.address.lock().unwrap().iter() {
        req = req.header(ADDRESS_HEADER, line.as_str());
    }
    let req = req.body(Body::empty()).unwrap();
    let resp = app(w.s.clone()).oneshot(req).await.unwrap();
    let status = resp.status().as_u16();
    let said = |(k, v): (&axum::http::HeaderName, &axum::http::HeaderValue)| {
        (k.to_string(), v.to_str().unwrap().to_string())
    };
    let headers = resp.headers().iter().map(said).collect();
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    (status, headers, String::from_utf8(body.to_vec()).unwrap())
}

/// A link's answer is true for a moment only: no cache keeps it, a refusal no more than what a link shows.
#[tokio::test]
async fn no_cache_keeps_what_a_link_shows() {
    let Some(w) = world().await else { return };
    let inv = w.invite(w.tutor, "tutor@example.test").await;
    let no_store = ("cache-control".to_string(), "no-store".to_string());
    for (link, status) in [(inv, 200), (Uuid::new_v4(), 404)] {
        let (st, headers, body) = whole_answer(&w, &link.to_string()).await;
        assert_eq!(st, status, "{body}");
        assert!(headers.contains(&no_store), "a cache keeps it: {status}");
    }
}

/// While an agency is moved its links say so, the working one and one nobody sent alike: the wait gives none away.
#[tokio::test]
async fn while_an_agency_moves_every_link_gets_the_same_answer() {
    let Some(w) = world().await else { return };
    let live = w.invite(w.tutor, "tutor@example.test").await.to_string();
    let unknown = Uuid::new_v4().to_string();
    assert_eq!(whole_answer(&w, &live).await.0, 200, "the link works");
    let place = async |p: &str| {
        let sql = format!(
            "UPDATE tenants SET placement = '{p}' WHERE id = '{}'",
            w.a.0
        );
        w.db.exec(&sql).await;
    };
    place("moving").await;
    let answer = whole_answer(&w, &live).await;
    assert_eq!(
        answer,
        whole_answer(&w, &unknown).await,
        "a move gives a link away"
    );
    let body: J = serde_json::from_str(&answer.2).unwrap();
    assert_eq!(
        (answer.0, body["code"].as_str()),
        (503, Some("tenant.moving")),
        "a move is told as a dead link"
    );
    place("shared").await;
    assert_eq!(whole_answer(&w, &live).await.0, 200, "it works again");
}

/// Looking at links takes the attempts of the client address that redeeming takes, and a refusal is logged by its code.
#[tokio::test]
async fn looking_at_links_is_limited_per_client_address() {
    let limits = RedeemLimits {
        per_subject: 100,
        per_address: 2,
        keys_max: 10_000,
    };
    let Some(w) = world_with(limits).await else {
        return;
    };
    let any = Uuid::new_v4().to_string();
    // What is no link at all counts too.
    assert_eq!(w.shown("not-a-uuid", None, Some(w.a)).await.0, 404);
    let (st, _) = w.redeem(Uuid::new_v4(), &TRUSTED.token("s1"), w.a).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let (st, j) = w.shown(&any, None, Some(w.a)).await;
    assert_eq!(
        (st, &j["params"]["scope"]),
        (429, &json!("address")),
        "links are looked at without a limit"
    );
    let logs = w.logs.lock().unwrap().clone();
    assert_eq!(logs.len(), 3, "{logs:?}");
    assert!(logs[0].contains("identity.invitation_unusable"), "{logs:?}");
    assert!(
        logs.iter().all(|l| !l.contains(&any)),
        "the log names a link"
    );
}

/// An invitation taken back, or over, while its message waits writes to nobody.
#[tokio::test]
async fn an_invitation_taken_back_before_it_leaves_writes_to_nobody() {
    let Some(w) = world().await else { return };
    let inv = w.invite(w.tutor, "tutor@example.test").await;
    Automations::new(w.s.kernel.clone())
        .drain(w.a)
        .await
        .unwrap();
    let back = format!("/v1/commands/invitations/{inv}/withdraw");
    let (st, j) = w
        .req("POST", &back, &w.staff, Some(w.a), Some(json!({})))
        .await;
    assert!(st.is_success(), "withdraw: {st} {j}");
    assert!(
        w.sent().await.is_empty(),
        "an invitation taken back is sent"
    );
    let failed = async || {
        let path = "/v1/messages/failed";
        let (st, j) = w.req("GET", path, &w.staff, Some(w.a), None).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let of = |i: &J| (i["record_id"].clone(), i["reason"]["code"].clone());
        j["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(of)
            .collect::<Vec<_>>()
    };
    let listed = failed().await;
    assert!(
        listed.is_empty(),
        "an invitation WITHDRAWN is a failure: {listed:?}"
    );
    let why = "SELECT count(*) FROM deliveries WHERE state = 'refused' AND reason->>'code' = 'messaging.no_longer_due'";
    assert_eq!(w.db.scalar(why).await, 1, "the row says why");

    let inv = w.invite(w.parent, "parent@example.test").await;
    Automations::new(w.s.kernel.clone())
        .drain(w.a)
        .await
        .unwrap();
    let over = format!("UPDATE invitations SET expires_at = now() WHERE id = '{inv}'");
    w.db.exec(&over).await;
    assert!(w.sent().await.is_empty(), "an expired invitation is sent");
    let listed = failed().await;
    let ran_out = (json!(inv), json!("messaging.ran_out"));
    assert_eq!(
        listed,
        [ran_out],
        "staff never learn of an invitation that RAN OUT"
    );
}

#[tokio::test]
async fn an_expired_invitation_or_an_unverified_email_links_nobody() {
    let Some(w) = world().await else { return };
    let inv = w.invite(w.parent, "parent@example.test").await;
    let tok = TRUSTED.token("parent-1");
    // Unverified email, then the provider answering about another subject.
    w.user("parent-1", "parent@example.test", false);
    let (st, j) = w.redeem(inv, &tok, w.a).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (
            StatusCode::FORBIDDEN,
            Some("identity.invitation_email_mismatch")
        ),
        "unverified email refused"
    );
    w.idp.users.lock().unwrap().insert(
        "parent-1".into(),
        (
            "parent@example.test".into(),
            json!(true),
            "someone-else".into(),
        ),
    );
    let (st, j) = w.redeem(inv, &tok, w.a).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("auth.invalid_token")),
        "userinfo of another subject refused"
    );
    // Expired (moved into the past by the owner, as time passing would).
    w.user("parent-1", "parent@example.test", true);
    w.db.exec(&format!(
        "UPDATE invitations SET expires_at = now() - interval '1 minute' WHERE id = '{inv}'"
    ))
    .await;
    let (st, j) = w.redeem(inv, &tok, w.a).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::CONFLICT, Some("identity.invitation_expired")),
        "expired invitation refused"
    );
    assert_eq!(
        w.db.count(w.a, "account_links").await,
        1,
        "only the staff member's link"
    );
    // A fresh invitation for the same person works.
    let again = w.invite(w.parent, "parent@example.test").await;
    assert_eq!(w.redeem(again, &tok, w.a).await.0, StatusCode::OK);
    // Another tenant's invitation is not found from tenant B.
    let other = w.invite(w.tutor, "tutor@example.test").await;
    w.user("tutor-9", "tutor@example.test", true);
    // Another tenant's invitation answers like a tenant the person is not in (no enumeration).
    let (st, j) = w.redeem(other, &TRUSTED.token("tutor-9"), w.b).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("identity.not_member")),
        "another tenant's invitation is not visible"
    );
}

#[tokio::test]
async fn only_the_providers_tokens_sign_in() {
    let Some(w) = world().await else { return };
    assert_eq!(w.list(&w.staff, Some(w.a)).await.0, StatusCode::OK);
    let forged = ATTACKER.token("staff-1");
    assert_eq!(
        w.list(&forged, Some(w.a)).await,
        (StatusCode::UNAUTHORIZED, "auth.invalid_token".into()),
        "forged token refused"
    );
    // A dev token is worth nothing when the server signs in with the identity provider.
    let dev = DevAuth::generate()
        .issue(w.a, ActorId(Uuid::new_v4()), 60)
        .unwrap();
    assert_eq!(
        w.list(&dev, Some(w.a)).await,
        (StatusCode::UNAUTHORIZED, "auth.invalid_token".into())
    );
    // Nor does the test API mint one.
    assert!(w.s.auth.issue(w.a, ActorId(Uuid::new_v4()), 60).is_err());
}

/// A good token whose person cannot be looked up (the database refuses the read) is a server error, never "not signed
/// in": on a 401 the app would sign the person out for a fault that is ours. Once the read works they go on.
#[tokio::test]
async fn a_failed_lookup_of_the_person_is_a_server_error_not_a_sign_out() {
    let Some(w) = world().await else { return };
    let tok = w.staff.clone();
    assert_eq!(w.list(&tok, Some(w.a)).await.0, StatusCode::OK);
    w.db.exec("ALTER TABLE accounts RENAME TO accounts_away")
        .await;
    let (st, code) = w.list(&tok, Some(w.a)).await;
    w.db.exec("ALTER TABLE accounts_away RENAME TO accounts")
        .await;
    assert!(
        st.is_server_error(),
        "A FAILED LOOKUP SIGNS THE PERSON OUT: {st} {code}"
    );
    assert_eq!(w.list(&tok, Some(w.a)).await.0, StatusCode::OK);
}

#[tokio::test]
async fn redeem_attempts_are_limited_and_the_provider_is_asked_only_for_an_open_invitation() {
    let Some(w) = world_with(RedeemLimits {
        per_subject: 3,
        per_address: 100,
        keys_max: 10_000,
    })
    .await
    else {
        return;
    };
    w.user("prober", "p@example.test", true);
    let tok = TRUSTED.token("prober");
    // Made-up invitations: answered like an unknown tenant, without asking the provider.
    let unknown_tenant = w
        .redeem(Uuid::new_v4(), &tok, TenantId(Uuid::new_v4()))
        .await;
    assert_eq!(unknown_tenant.0, StatusCode::FORBIDDEN);
    assert_eq!(unknown_tenant.1["code"], "identity.not_member");
    for _ in 0..2 {
        let made_up = w.redeem(Uuid::new_v4(), &tok, w.a).await;
        assert_eq!(
            made_up, unknown_tenant,
            "a made-up invitation answers like an unknown tenant"
        );
    }
    assert_eq!(
        w.idp.calls.load(Ordering::SeqCst),
        0,
        "the provider is not asked about a made-up invitation"
    );
    // The fourth attempt of the same subject within the minute is refused.
    let (st, j) = w.redeem(Uuid::new_v4(), &tok, w.a).await;
    assert_eq!(
        (st, j["code"].as_str(), j["params"]["scope"].as_str()),
        (
            StatusCode::TOO_MANY_REQUESTS,
            Some("edge.rate_limited"),
            Some("subject")
        ),
        "redeem attempts per subject limited"
    );
    // Another subject is not held by that limit.
    let other = w
        .redeem(Uuid::new_v4(), &TRUSTED.token("someone"), w.a)
        .await;
    assert_eq!(other.0, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn redeem_attempts_are_limited_per_client_address() {
    let Some(w) = world_with(RedeemLimits {
        per_subject: 100,
        per_address: 3,
        keys_max: 10_000,
    })
    .await
    else {
        return;
    };
    for i in 0..3 {
        let (st, _) = w
            .redeem(Uuid::new_v4(), &TRUSTED.token(&format!("s{i}")), w.a)
            .await;
        assert_eq!(st, StatusCode::FORBIDDEN);
    }
    let (st, j) = w.redeem(Uuid::new_v4(), &TRUSTED.token("s9"), w.a).await;
    assert_eq!(
        (st, j["params"]["scope"].as_str()),
        (StatusCode::TOO_MANY_REQUESTS, Some("address")),
        "redeem attempts per client address limited"
    );
    *w.address.lock().unwrap() = vec!["192.0.2.2".into()];
    let (st, _) = w.redeem(Uuid::new_v4(), &TRUSTED.token("s9"), w.a).await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "another address is not held by that limit"
    );
}

#[tokio::test]
async fn the_providers_answers_are_read_strictly() {
    let Some(w) = world().await else { return };
    let inv = w.invite(w.parent, "parent@example.test").await;
    // "false" as text is not verified: an email refusal, not an outage.
    w.idp.users.lock().unwrap().insert(
        "parent-1".into(),
        (
            "parent@example.test".into(),
            json!("false"),
            "parent-1".into(),
        ),
    );
    let (st, j) = w.redeem(inv, &TRUSTED.token("parent-1"), w.a).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (
            StatusCode::FORBIDDEN,
            Some("identity.invitation_email_mismatch")
        ),
        "a text false is unverified"
    );
    // The provider refusing the token (401) is the token's fault.
    w.idp.refused.lock().unwrap().insert("parent-1".into());
    let (st, j) = w.redeem(inv, &TRUSTED.token("parent-1"), w.a).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("auth.invalid_token")),
        "a 401 from userinfo is an invalid token"
    );
    // A tenant that does not exist answers like a tenant the person is not in.
    let staff_b = w
        .req("GET", "/v1/occurrences", &w.staff, Some(w.b), None)
        .await;
    let staff_x = w
        .req(
            "GET",
            "/v1/occurrences",
            &w.staff,
            Some(TenantId(Uuid::new_v4())),
            None,
        )
        .await;
    assert_eq!(staff_b.0, StatusCode::FORBIDDEN);
    assert_eq!(
        staff_x, staff_b,
        "an unknown tenant answers like another tenant"
    );
}

/// Redeem has no signed-in member to gate by module, so the module switch would be skipped: invitations must stay
/// a core record that no module owns. A pack that moves them into a module fails here (and then needs the redeem
/// route gated by the invitation tenant's switch).
#[test]
fn invitations_belong_to_no_module() {
    let m = manifest::tutoring();
    assert!(
        m.module_of_name("invitation").is_none() && m.module_of_name("invitations").is_none(),
        "invitations are owned by a module: gate the redeem route by it"
    );
}

#[tokio::test]
async fn only_the_last_client_address_value_counts() {
    let Some(w) = world_with(RedeemLimits {
        per_subject: 100,
        per_address: 3,
        keys_max: 10_000,
    })
    .await
    else {
        return;
    };
    // The client varies the first values of an appending header; the edge appends the real address last.
    for i in 0..3 {
        *w.address.lock().unwrap() = vec![format!("198.51.100.{i}, 192.0.2.9")];
        let (st, _) = w
            .redeem(Uuid::new_v4(), &TRUSTED.token(&format!("a{i}")), w.a)
            .await;
        assert_eq!(st, StatusCode::FORBIDDEN);
    }
    *w.address.lock().unwrap() = vec!["198.51.100.77, 192.0.2.9".into()];
    let (st, j) = w.redeem(Uuid::new_v4(), &TRUSTED.token("a9"), w.a).await;
    assert_eq!(
        (st, j["params"]["scope"].as_str()),
        (StatusCode::TOO_MANY_REQUESTS, Some("address")),
        "a client-chosen first value does not escape the limit"
    );
}

#[tokio::test]
async fn only_the_last_line_of_the_client_address_header_counts() {
    let Some(w) = world_with(RedeemLimits {
        per_subject: 100,
        per_address: 3,
        keys_max: 10_000,
    })
    .await
    else {
        return;
    };
    // The client sends header lines of its own before the edge's; only the last line, last value counts.
    for i in 0..3 {
        *w.address.lock().unwrap() = vec![
            format!("198.51.100.{i}"),
            format!("203.0.113.{i}, 198.51.100.200"),
            "192.0.2.9".into(),
        ];
        let (st, _) = w
            .redeem(Uuid::new_v4(), &TRUSTED.token(&format!("l{i}")), w.a)
            .await;
        assert_eq!(st, StatusCode::FORBIDDEN);
    }
    *w.address.lock().unwrap() = vec!["198.51.100.77".into(), "192.0.2.9".into()];
    let (st, j) = w.redeem(Uuid::new_v4(), &TRUSTED.token("l9"), w.a).await;
    assert_eq!(
        (st, j["params"]["scope"].as_str()),
        (StatusCode::TOO_MANY_REQUESTS, Some("address")),
        "client-chosen earlier lines do not escape the limit"
    );
}

#[tokio::test]
async fn a_redeem_without_a_client_address_is_refused_not_pooled() {
    let Some(w) = world().await else { return };
    for lines in [
        vec![],
        vec![String::new()],
        vec!["192.0.2.3, ".into()],
        vec!["192.0.2.3, unknown".into()],
    ] {
        *w.address.lock().unwrap() = lines.clone();
        let (st, j) = w.redeem(Uuid::new_v4(), &w.staff, w.a).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Some("edge.client_address_missing")
            ),
            "{lines:?}: no client address is refused, never one shared window"
        );
    }
}

/// A refused redeem logs one line with its reason code and nothing else; a redeem that works logs nothing
/// (lesson signin-9: the log line is checked where it is written, not only how it is formatted).
#[tokio::test]
async fn a_refused_redeem_logs_its_code_and_nothing_else() {
    let Some(w) = world().await else { return };
    let inv = w.invite(w.tutor, "tutor@example.test").await;
    w.user("stranger", "someone@example.test", true);
    let stranger = TRUSTED.token("stranger");
    let (st, j) = w
        .req(
            "POST",
            "/v1/sign-in/invitations/not-a-uuid/redeem",
            &stranger,
            Some(w.a),
            None,
        )
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("field.wrong_type")),
        "a path id that is no uuid"
    );
    // No token: no header at all, and another scheme (lesson signin-11).
    let path = format!("/v1/sign-in/invitations/{inv}/redeem");
    for authorization in [None, Some("Basic x")] {
        let (st, j) = w
            .req_as("POST", &path, authorization, Some(w.a), None)
            .await;
        assert_eq!(
            (st, j["code"].as_str()),
            (StatusCode::UNAUTHORIZED, Some("auth.missing_token")),
            "a redeem without a bearer token ({authorization:?})"
        );
    }
    let (st, _) = w.redeem(inv, &stranger, w.a).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let forged = format!("{stranger}x");
    let (st, _) = w.redeem(inv, &forged, w.a).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    *w.address.lock().unwrap() = vec!["198.51.100.77, unknown".into()];
    let (st, _) = w.redeem(inv, &stranger, w.a).await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE);
    *w.address.lock().unwrap() = vec!["192.0.2.1".into()];
    w.user("tutor-1", "tutor@example.test", true);
    let (st, j) = w.redeem(inv, &TRUSTED.token("tutor-1"), w.a).await;
    assert_eq!(st, StatusCode::OK, "{j}");

    let logs = w.logs.lock().unwrap().clone();
    assert_eq!(
        logs,
        [
            "sign-in refused: field.wrong_type",
            "sign-in refused: auth.missing_token",
            "sign-in refused: auth.missing_token",
            "sign-in refused: identity.invitation_email_mismatch",
            "sign-in refused: auth.invalid_token",
            "sign-in refused: edge.client_address_missing",
        ],
        "one code-only line per refusal, none for the redeem that worked"
    );
    for l in &logs {
        for secret in [
            stranger.as_str(),
            "someone@example.test",
            "tutor@example.test",
            "stranger",
            "198.51.100.77",
            "not-a-uuid",
            ADDRESS_HEADER,
        ] {
            assert!(!l.contains(secret), "{l:?} names {secret:?}");
        }
    }
}

/// The `Bearer` scheme in any letter case, end to end with a valid token: the redeem works (the provider's userinfo,
/// strict about `Bearer `, gets the token under that spelling) and so does a request after it (lesson signin-10).
#[tokio::test]
async fn a_valid_token_signs_in_whatever_the_schemes_letter_case() {
    let Some(w) = world().await else { return };
    let inv = w.invite(w.tutor, "tutor@example.test").await;
    let tok = TRUSTED.token("tutor-1");
    w.user("tutor-1", "tutor@example.test", true);
    let (st, j) = w
        .req_as(
            "POST",
            &format!("/v1/sign-in/invitations/{inv}/redeem"),
            Some(&format!("bearer {tok}")),
            Some(w.a),
            None,
        )
        .await;
    assert_eq!(
        (st, j["actor"].as_str()),
        (StatusCode::OK, Some(w.tutor.to_string().as_str())),
        "a redeem sent with a lower-case scheme: {j}"
    );
    for scheme in ["bearer", "BEARER", "Bearer", "bEaReR"] {
        let (st, j) = w
            .req_as(
                "GET",
                "/v1/occurrences",
                Some(&format!("{scheme} {tok}")),
                Some(w.a),
                None,
            )
            .await;
        assert_eq!(st, StatusCode::OK, "{scheme}: {j}");
    }
    assert!(w.logs.lock().unwrap().is_empty(), "nothing was refused");
}

/// A sign-up opened at once over HTTP (f-self-signup, `identity.signup_opens`): the answer says the requester is in,
/// and their token reads as a member at once, with no coordinator.
#[tokio::test]
async fn a_request_the_agency_opens_signs_its_requester_in_at_once_over_http() {
    let Some(w) = world().await else { return };
    let tok = TRUSTED.token("new-2");
    w.user("new-2", "grace@example.test", true);
    w.db.exec(&format!(
        "INSERT INTO config_values (tenant_id, id, key, value) VALUES ('{}', '{}', 'identity.self_signup', 'true'), \
         ('{}', '{}', 'identity.terms_version', '\"v1\"'), ('{}', '{}', 'identity.terms_url', '\"https://example.test/terms\"'), \
         ('{}', '{}', 'identity.signup_opens', '[\"tutor\"]')",
        w.a.0, Uuid::new_v4(), w.a.0, Uuid::new_v4(), w.a.0, Uuid::new_v4(), w.a.0, Uuid::new_v4()
    ))
    .await;
    assert_eq!(
        w.list(&tok, Some(w.a)).await,
        (StatusCode::FORBIDDEN, "identity.unknown_account".into())
    );
    let body = json!({ "name": "Grace Hopper", "first_name": "Grace", "last_name": "Hopper", "account_type": "tutor", "track": "in_person", "terms_version": "v1" });
    let (st, j) = w
        .req("POST", "/v1/sign-up", &tok, Some(w.a), Some(body))
        .await;
    assert_eq!(
        (st, &j["opened"]),
        (StatusCode::OK, &json!(true)),
        "A REQUEST OF AN OPENED TYPE SAYS ITS REQUESTER IS IN: {j}"
    );
    let (st, j) = w.req("GET", "/v1/occurrences", &tok, Some(w.a), None).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "AN OPENED REQUESTER SIGNS IN AT ONCE: {j}"
    );
}

/// Self sign-up over HTTP (f-self-signup, `server::signup`): the provider's token files a request only where
/// the agency takes them, nobody makes or accepts one through the generic routes, and a coordinator's accept makes
/// the requester sign in as the chosen person.
#[tokio::test]
async fn a_signed_in_person_asks_to_join_and_a_coordinator_accepts_over_http() {
    let Some(w) = world().await else { return };
    let tok = TRUSTED.token("new-1");
    let ask = |tenant: TenantId| {
        w.req(
            "POST",
            "/v1/sign-up",
            &tok,
            Some(tenant),
            Some(json!({ "name": "Ada", "message": "I tutor maths", "account_type": "tutor", "track": "remote", "terms_version": "v1" })),
        )
    };
    let code = |r: (StatusCode, J)| (r.0, r.1["code"].as_str().unwrap_or("").to_string());
    w.user("new-1", "ada@example.test", false);
    // The body is typed only once admitted: without a sign-in, a malformed one is refused as no sign-in.
    let (st, _) = w
        .req_as(
            "POST",
            "/v1/sign-up",
            None,
            Some(w.a),
            Some(json!({ "name": 5 })),
        )
        .await;
    assert_eq!(
        st,
        StatusCode::UNAUTHORIZED,
        "the body waits for the sign-in"
    );
    // Closed, and unknown: one answer.
    let closed = code(ask(w.a).await);
    assert_eq!(
        closed,
        (StatusCode::FORBIDDEN, "identity.not_member".into()),
        "sign-up refused where the agency takes none"
    );
    assert_eq!(code(ask(TenantId(Uuid::new_v4())).await), closed);
    w.db.exec(&format!(
        "INSERT INTO config_values (tenant_id, id, key, value) VALUES ('{}', '{}', 'identity.self_signup', 'true'), \
         ('{}', '{}', 'identity.terms_version', '\"v1\"'), ('{}', '{}', 'identity.terms_url', '\"https://example.test/terms\"')",
        w.a.0,
        Uuid::new_v4(),
        w.a.0,
        Uuid::new_v4(),
        w.a.0,
        Uuid::new_v4()
    ))
    .await;
    assert_eq!(
        code(ask(w.a).await),
        (
            StatusCode::FORBIDDEN,
            "identity.signup_email_unverified".into()
        ),
        "a sign-in whose provider verified no email files nothing"
    );
    w.user("new-1", "ada@example.test", true);
    let (st, j) = ask(w.a).await;
    assert_eq!(
        (st, j["id"].is_string(), &j["opened"]),
        (StatusCode::OK, true, &json!(false)),
        "A REQUEST THE AGENCY DOES NOT OPEN SAYS SO: {j}"
    );
    let id = j["id"].as_str().unwrap().to_string();
    assert_eq!(
        code(ask(w.a).await),
        (StatusCode::CONFLICT, "identity.signup_pending".into())
    );
    // Still nobody until accepted.
    assert_eq!(
        w.list(&tok, Some(w.a)).await,
        (StatusCode::FORBIDDEN, "identity.unknown_account".into())
    );
    // The generic routes neither file nor accept one.
    let forged = json!({ "org_unit_id": w.net, "issuer": ISS, "subject": "staff-2", "email": "x@example.test", "name": "X" });
    let (st, j) = w
        .req(
            "POST",
            "/v1/records/signup",
            &w.staff,
            Some(w.a),
            Some(forged),
        )
        .await;
    assert_eq!(
        j["code"], "record.module_only",
        "no generic create of a request: {st} {j}"
    );
    let (st, j) = w
        .req(
            "POST",
            &format!("/v1/commands/signups/{id}/approve"),
            &w.staff,
            Some(w.a),
            Some(json!({ "inputs": { "actor_id": w.tutor } })),
        )
        .await;
    assert_eq!(
        j["code"], "command.unknown",
        "no generic accept without the link: {st} {j}"
    );
    let accept = format!("/v1/signups/{id}/approve");
    let (st, j) = w
        .req(
            "POST",
            &accept,
            &w.staff,
            Some(w.a),
            Some(json!({ "actor_id": "nope" })),
        )
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("field.wrong_type"))
    );
    let (st, j) = w
        .req(
            "POST",
            &accept,
            &w.staff,
            Some(w.a),
            Some(json!({ "actor_id": w.tutor })),
        )
        .await;
    assert_eq!(
        (st, j["actor"].as_str()),
        (StatusCode::OK, Some(w.tutor.to_string().as_str())),
        "{j}"
    );
    assert_eq!(w.list(&tok, Some(w.a)).await.0, StatusCode::OK);
    assert_eq!(
        w.list(&tok, Some(w.b)).await,
        (StatusCode::FORBIDDEN, "identity.not_member".into())
    );
}

impl W {
    /// A person of tenant A (and of B) who signs in as `sub`, with the given memberships `(id, tenant, unit, role,
    /// scope)`; returns their token.
    async fn member(
        &self,
        person: Uuid,
        sub: &str,
        rows: &[(Uuid, TenantId, Uuid, &str, &[Uuid])],
    ) -> String {
        let account = Uuid::new_v4();
        let mut sql = format!(
            "INSERT INTO accounts (id, issuer, subject) VALUES ('{account}', '{ISS}', '{sub}');"
        );
        let mut linked = BTreeSet::new();
        for (id, t, unit, role, scope) in rows {
            if linked.insert(t.0) {
                sql.push_str(&format!(
                    "INSERT INTO account_links (tenant_id, id, account_id, actor_id) VALUES ('{}', '{}', '{account}', '{person}');",
                    t.0,
                    Uuid::new_v4()
                ));
            }
            let scope = json!(scope.iter().map(|u| u.to_string()).collect::<Vec<_>>());
            sql.push_str(&format!(
                "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope) VALUES \
                 ('{}', '{id}', '{person}', '{unit}', '{role}', '{scope}');",
                t.0
            ));
        }
        self.db.exec(&sql).await;
        TRUSTED.token(sub)
    }

    async fn end(&self, tok: &str, id: Uuid) -> (StatusCode, J) {
        self.req(
            "POST",
            &format!("/v1/memberships/{id}/end"),
            tok,
            Some(self.a),
            None,
        )
        .await
    }

    async fn memberships_seen(&self, tok: &str) -> usize {
        let (st, j) = self
            .req(
                "GET",
                "/v1/records/membership?limit=100",
                tok,
                Some(self.a),
                None,
            )
            .await;
        assert_eq!(st, StatusCode::OK, "{j}");
        j["items"].as_array().map_or(0, Vec::len)
    }
}

/// k-access-end: a role whose end has passed is not read, on the person's next request with the same token: their
/// other role stays, a role ending later still counts, and once every role has ended they sign in as nobody, in this
/// tenant only.
#[tokio::test]
async fn a_role_whose_end_has_passed_is_not_read() {
    let Some(w) = world().await else { return };
    let (person, b_unit) = (Uuid::new_v4(), Uuid::new_v4());
    w.db.add_org(w.b, &[(b_unit, None)]).await;
    let [coord, tutor] = [(); 2].map(|_| Uuid::new_v4());
    let tok = w
        .member(
            person,
            "person-1",
            &[
                (coord, w.a, w.net, "coordinator", &[w.net]),
                (tutor, w.a, w.net, "tutor", &[]),
                (Uuid::new_v4(), w.b, b_unit, "tutor", &[]),
            ],
        )
        .await;
    let ends = |id: Uuid, when: &str| {
        format!(
            "UPDATE memberships SET ends_at = now() {when} WHERE tenant_id = '{}' AND id = '{id}'",
            w.a.0
        )
    };
    // As coordinator the person sees every membership of the unit: the staff member's, the tutor's, the parent's and
    // their own two.
    assert_eq!(w.memberships_seen(&tok).await, 5);
    w.db.exec(&ends(coord, "- interval '1 minute'")).await;
    assert_eq!(
        w.memberships_seen(&tok).await,
        2,
        "with the same token, a role whose end has passed is gone and the other kept (own memberships only)"
    );
    w.db.exec(&ends(tutor, "+ interval '1 day'")).await;
    assert_eq!(
        w.memberships_seen(&tok).await,
        2,
        "a role that ends later still counts"
    );
    w.db.exec(&ends(tutor, "- interval '1 minute'")).await;
    assert_eq!(
        w.list(&tok, Some(w.a)).await,
        (StatusCode::FORBIDDEN, "identity.not_member".into()),
        "a person whose roles have all ended signs in as nobody, with the token they hold"
    );
    assert_eq!(
        w.list(&tok, Some(w.b)).await.0,
        StatusCode::OK,
        "tenant B is untouched"
    );
}

impl W {
    /// A person record of tenant A for `person` (an individual of the world's unit), in `status`.
    async fn person_record(&self, person: Uuid, kind: &str, status: &str) -> Uuid {
        let id = Uuid::new_v4();
        self.db
            .exec(&format!(
                "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id, status) \
                 VALUES ('{}', '{id}', '{}', 'Sam', 'Moreau', '{kind}', '{person}', '{status}')",
                self.a.0, self.net
            ))
            .await;
        id
    }

    async fn set_status(&self, record: Uuid, status: &str) {
        self.db
            .exec(&format!(
                "UPDATE individuals SET status = '{status}' WHERE tenant_id = '{}' AND id = '{record}'",
                self.a.0
            ))
            .await;
    }

    /// The occurrence list as `tok`, acting for `subject`: the status and the refusal code.
    async fn list_for(&self, tok: &str, subject: Uuid) -> (StatusCode, String) {
        let req = Request::builder()
            .uri("/v1/occurrences")
            .header("authorization", format!("Bearer {tok}"))
            .header("x-tenant", self.a.0.to_string())
            .header("x-acting-for", subject.to_string())
            .header(ADDRESS_HEADER, "192.0.2.1")
            .body(Body::empty())
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let j: J = serde_json::from_slice(&bytes).unwrap_or(J::Null);
        (st, j["code"].as_str().unwrap_or("").to_string())
    }
}

/// k-access-end: a person whose records are all suspended or archived signs in as nobody, with the token they hold,
/// until a record is active again; one open record keeps access. Their other tenant is untouched.
#[tokio::test]
async fn a_closed_person_signs_in_as_nobody_until_reactivated() {
    let Some(w) = world().await else { return };
    let (person, b_unit) = (Uuid::new_v4(), Uuid::new_v4());
    w.db.add_org(w.b, &[(b_unit, None)]).await;
    let tok = w
        .member(
            person,
            "person-2",
            &[
                (Uuid::new_v4(), w.a, w.net, "tutor", &[]),
                (Uuid::new_v4(), w.b, b_unit, "tutor", &[]),
            ],
        )
        .await;
    let closed = (StatusCode::FORBIDDEN, "identity.access_closed".to_string());
    let tutor = w.person_record(person, "tutor", "suspended").await;
    assert_eq!(
        w.list(&tok, Some(w.a)).await,
        closed,
        "a suspended person signs in as nobody"
    );
    assert_eq!(
        w.list(&tok, Some(w.b)).await.0,
        StatusCode::OK,
        "a person with no record in tenant B is not closed there"
    );
    w.set_status(tutor, "archived").await;
    assert_eq!(
        w.list(&tok, Some(w.a)).await,
        closed,
        "an archived person signs in as nobody"
    );
    // A live record of another kind gives back no tutor role: a guardian record carries the parent role only.
    let guardian = w.person_record(person, "guardian", "active").await;
    assert_eq!(
        w.list(&tok, Some(w.a)).await,
        closed,
        "a live record of another kind keeps no tutor role"
    );
    // Another record of the same kind, still open, keeps that kind's roles.
    let other = w.person_record(person, "tutor", "active").await;
    assert_eq!(
        w.list(&tok, Some(w.a)).await.0,
        StatusCode::OK,
        "one open record keeps access"
    );
    w.set_status(other, "pre_registered").await;
    assert_eq!(
        w.list(&tok, Some(w.a)).await.0,
        StatusCode::OK,
        "a pre-registered person still signs in, to finish joining"
    );
    w.set_status(other, "suspended").await;
    w.set_status(guardian, "suspended").await;
    assert_eq!(w.list(&tok, Some(w.a)).await, closed);
    w.set_status(tutor, "active").await;
    assert_eq!(
        w.list(&tok, Some(w.a)).await.0,
        StatusCode::OK,
        "a reactivated person signs in again"
    );
}

/// k-access-end: a guardian acts for their child until the child's access closes; a suspended guardian reads
/// nothing at all, their child included.
#[tokio::test]
async fn nobody_acts_for_a_closed_person_and_a_closed_guardian_reads_no_child() {
    let Some(w) = world().await else { return };
    let (parent, child) = (Uuid::new_v4(), Uuid::new_v4());
    let tok = w.member(parent, "parent-2", &[]).await;
    w.db.add_guardian(w.a, ActorId(parent), w.net, &[child])
        .await;
    w.db.exec(&format!(
        "INSERT INTO account_links (tenant_id, id, account_id, actor_id) \
         SELECT '{}', '{}', id, '{parent}' FROM accounts WHERE subject = 'parent-2'",
        w.a.0,
        Uuid::new_v4()
    ))
    .await;
    w.db.bootstrap_member(w.a, ActorId(child), w.net, "learner", &[])
        .await;
    let kid = w.person_record(child, "learner", "active").await;
    let me = w.person_record(parent, "guardian", "active").await;
    assert_eq!(
        w.list_for(&tok, child).await.0,
        StatusCode::OK,
        "a guardian acts for their child"
    );
    w.set_status(kid, "suspended").await;
    assert_eq!(
        w.list_for(&tok, child).await,
        (StatusCode::FORBIDDEN, "auth.acting_for_not_allowed".into()),
        "nobody acts for a person whose access is closed"
    );
    w.set_status(kid, "active").await;
    w.set_status(me, "suspended").await;
    let (st, j) = w
        .req(
            "GET",
            &format!("/v1/records/individual/{kid}"),
            &tok,
            Some(w.a),
            None,
        )
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("identity.access_closed")),
        "a suspended guardian reads no child: {j}"
    );
}

/// Sign-up codes over HTTP (`server::signup`, kernel `identity::codes`): only with the provider's token, only where
/// the agency takes sign-ups; the code goes out through the channel adapters (capture here) and its check answers a
/// proof once.
#[tokio::test]
async fn a_signed_in_person_gets_a_code_and_checks_it_over_http() {
    let Some(w) = world().await else { return };
    let (tok, other) = (TRUSTED.token("new-2"), TRUSTED.token("new-3"));
    let post = |path: &'static str, tok: Option<String>, body: J| {
        let auth = tok.map(|t| format!("Bearer {t}"));
        let w = &w;
        async move {
            let (st, j) = w
                .req_as("POST", path, auth.as_deref(), Some(w.a), Some(body))
                .await;
            (st, j["code"].as_str().unwrap_or("").to_string(), j)
        }
    };
    let send = json!({ "channel": "sms", "address": "+33 6 12 34 56 78" });
    let (st, c, _) = post("/v1/sign-up/code", Some(tok.clone()), send.clone()).await;
    let closed = (StatusCode::FORBIDDEN, "identity.not_member".to_string());
    assert_eq!(
        (st, c),
        closed,
        "no code where the agency takes no sign-ups"
    );
    w.db.exec(&format!(
        "INSERT INTO config_values (tenant_id, id, key, value) VALUES ('{0}', '{1}', 'identity.self_signup', 'true'), \
         ('{0}', '{2}', 'identity.terms_version', '\"v1\"')",
        w.a.0,
        Uuid::new_v4(),
        Uuid::new_v4()
    ))
    .await;
    let (st, ..) = post("/v1/sign-up/code", None, send.clone()).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "no code without a sign-in");
    assert!(w.s.channels.captured(w.a).is_empty());
    // A production agency with no SMS provider: the person is told, no code waits unseen.
    let (st, c, _) = post("/v1/sign-up/code", Some(tok.clone()), send.clone()).await;
    let no_provider = (StatusCode::CONFLICT, "sms.not_connected".to_string());
    assert_eq!((st, c), no_provider, "A CODE NOBODY SENDS");
    assert!(w.s.channels.captured(w.a).is_empty());
    w.db.set_environment(w.a, kernel_api::messaging::Environment::Test)
        .await;
    let (st, _, j) = post("/v1/sign-up/code", Some(tok.clone()), send).await;
    assert_eq!(
        (st, j),
        (StatusCode::OK, json!({})),
        "the code is never answered"
    );
    let sent = w.s.channels.captured(w.a);
    let [m] = sent.as_slice() else {
        panic!("one message: {sent:?}")
    };
    assert_eq!(
        (m.channel.as_str(), m.address.as_deref()),
        ("sms", Some("+33612345678"))
    );
    let check = json!({ "channel": "sms", "address": "+33612345678", "code": m.params["code"] });
    let invalid = (
        StatusCode::UNPROCESSABLE_ENTITY,
        "identity.code_invalid".to_string(),
    );
    let (st, c, _) = post("/v1/sign-up/code/check", Some(other), check.clone()).await;
    assert_eq!((st, c), invalid, "another sign-in's check");
    let (st, _, j) = post("/v1/sign-up/code/check", Some(tok.clone()), check.clone()).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "the sign-in's own check answers a proof: {j}"
    );
    assert_eq!(j["proof"].as_str().map(str::len), Some(64));
    let (st, c, _) = post("/v1/sign-up/code/check", Some(tok), check).await;
    assert_eq!((st, c), invalid, "used once");
}
/// k-access-end: a coordinator ends one of a person's roles, and the person's next request with the same token is
/// judged without it; their other role stays. A viewer who grants nothing ends nothing, nobody ends their own role,
/// an ended role cannot be ended again, and another tenant's membership is not found.
#[tokio::test]
async fn an_ended_role_closes_the_next_request_with_the_same_token() {
    let Some(w) = world().await else { return };
    let (person, b_unit) = (Uuid::new_v4(), Uuid::new_v4());
    w.db.add_org(w.b, &[(b_unit, None)]).await;
    let [coord, tutor, in_b] = [(); 3].map(|_| Uuid::new_v4());
    let tok = w
        .member(
            person,
            "person-1",
            &[
                (coord, w.a, w.net, "coordinator", &[w.net]),
                (tutor, w.a, w.net, "tutor", &[]),
                (in_b, w.b, b_unit, "tutor", &[]),
            ],
        )
        .await;
    // As coordinator the person sees every membership of the unit: the staff member's, the tutor's, the parent's and
    // their own two (the viewer below comes after this count).
    assert_eq!(w.memberships_seen(&tok).await, 5);
    // A remote coordinator reads staff memberships but grants none: they end none either. Nobody ends their own.
    let viewer = w
        .member(
            Uuid::new_v4(),
            "viewer-1",
            &[(Uuid::new_v4(), w.a, w.net, "remote_coordinator", &[])],
        )
        .await;
    let code = |r: (StatusCode, J)| (r.0, r.1["code"].as_str().unwrap_or("").to_string());
    assert_eq!(
        code(w.end(&viewer, tutor).await),
        (StatusCode::FORBIDDEN, "access.forbidden".into()),
        "a membership the caller could not grant is not theirs to end"
    );
    assert_eq!(
        code(w.end(&tok, tutor).await),
        (StatusCode::FORBIDDEN, "membership.self_grant".into()),
        "nobody ends their own role"
    );

    let (st, j) = w.end(&w.staff, coord).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert!(j["record"]["ends_at"].is_string(), "{j}");
    assert_eq!(
        w.memberships_seen(&tok).await,
        2,
        "with the same token, the ended coordinator role is gone and the tutor role kept (own memberships only)"
    );
    let (st, j) = w.end(&w.staff, coord).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::CONFLICT, Some("membership.ended")),
        "an ended role is not ended again: {j}"
    );

    // What an ended role no longer gives (sign-in, reach, the other tenant) is part 1's test,
    // a_role_whose_end_has_passed_is_not_read.
    let (st, _) = w.end(&w.staff, in_b).await;
    assert_eq!(
        st,
        StatusCode::NOT_FOUND,
        "another tenant's membership is not found"
    );
}

/// k-access-end: two tenant-wide admins ending each other at once leave the agency one; the other end is refused.
#[tokio::test]
async fn two_admins_ending_each_other_keep_one() {
    let Some(w) = world().await else { return };
    let (staff_m, other_m, other) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    // The world's staff member is the agency's one tenant-wide admin: the coordinator of its top unit is given the
    // admin role (`admin.roles`: manager) there too, and that row is named.
    w.db.exec(&format!(
        "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope) \
         SELECT tenant_id, '{staff_m}', actor_id, org_unit_id, 'manager', scope FROM memberships \
         WHERE tenant_id = '{}' AND role = 'coordinator' LIMIT 1",
        w.a.0
    ))
    .await;
    let tok = w
        .member(
            other,
            "staff-2",
            &[
                (other_m, w.a, w.net, "manager", &[w.net]),
                (Uuid::new_v4(), w.a, w.net, "coordinator", &[w.net]),
            ],
        )
        .await;
    let (x, y) = tokio::join!(w.end(&w.staff, other_m), w.end(&tok, staff_m));
    let mut got = vec![(x.0, x.1["code"].clone()), (y.0, y.1["code"].clone())];
    got.sort_by_key(|g| g.0);
    // Exactly one live admin row is left (the statement fails otherwise), checked first so that a real double end
    // shows as one whatever the answers were.
    w.db.exec(&format!(
        "DO $$ BEGIN IF (SELECT count(*) FROM memberships WHERE tenant_id = '{}' AND role = 'manager' \
         AND (ends_at IS NULL OR ends_at > now())) <> 1 THEN RAISE EXCEPTION 'one admin always remains'; \
         END IF; END $$",
        w.a.0
    ))
    .await;
    // The second end is refused, by whichever of end_membership's refusals meets the first end's commit first: as the
    // last admin's (`membership.last_admin`); as beyond the reach of a writer who no longer holds the role
    // (`membership.beyond_reach`); as a writer still in reach but no longer a tenant-wide admin
    // (`membership.admin_grant`); or, when the first committed before the second caller was even resolved, as a caller
    // with no grant left to create anything on memberships (`access.forbidden`).
    assert_eq!(got[0], (StatusCode::OK, J::Null), "one end goes through");
    assert!(
        [
            (StatusCode::CONFLICT, J::from("membership.last_admin")),
            (StatusCode::FORBIDDEN, J::from("membership.beyond_reach")),
            (StatusCode::FORBIDDEN, J::from("membership.admin_grant")),
            (StatusCode::FORBIDDEN, J::from("access.forbidden"))
        ]
        .contains(&got[1]),
        "the other end is refused: {got:?}"
    );
}

/// k-access-end: an admin whose role is set to end does not keep the agency. A stand-in given the admin role until
/// tomorrow cannot end the one lasting admin; with no end, they can.
#[tokio::test]
async fn an_admin_set_to_end_does_not_keep_the_agency() {
    let Some(w) = world().await else { return };
    let (staff_m, stand_in_m, stand_in) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    // The admin role (`admin.roles`) is the manager: the staff member, the network's coordinator, is given the
    // agency's admin membership too, and that is the one ended.
    w.db.exec(&format!(
        "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope) \
         SELECT tenant_id, '{staff_m}', actor_id, org_unit_id, 'manager', scope FROM memberships \
         WHERE tenant_id = '{}' AND role = 'coordinator' LIMIT 1",
        w.a.0
    ))
    .await;
    let tok = w
        .member(
            stand_in,
            "staff-2",
            &[
                (stand_in_m, w.a, w.net, "manager", &[w.net]),
                (Uuid::new_v4(), w.a, w.net, "coordinator", &[w.net]),
            ],
        )
        .await;
    let set_end = |sql: &'static str| {
        let db = &w.db;
        let a = w.a;
        async move {
            db.exec(&format!(
                "UPDATE memberships SET ends_at = {sql} WHERE tenant_id = '{}' AND id = '{stand_in_m}'",
                a.0
            ))
            .await
        }
    };
    set_end("now() + interval '1 day'").await;
    let r = w.end(&tok, staff_m).await;
    assert_eq!(
        (r.0, r.1["code"].clone()),
        (StatusCode::CONFLICT, J::from("membership.last_admin")),
        "a stand-in whose admin role ends tomorrow cannot end the lasting admin"
    );
    set_end("NULL").await;
    let r = w.end(&tok, staff_m).await;
    assert_eq!(r.0, StatusCode::OK, "a lasting stand-in can: {r:?}");
}

/// An admin whose record is closed (suspended, archived) cannot sign in, so they do not keep the agency
/// (k-last-admin-closed): a stand-in whose admin role ends tomorrow ends the one admin left who can only while
/// another lasting admin's record is active.
#[tokio::test]
async fn an_admin_whose_access_is_closed_does_not_keep_the_agency() {
    let Some(w) = world().await else { return };
    let (staff_m, stand_in_m, other_m) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let (other, record) = (Uuid::new_v4(), Uuid::new_v4());
    // The admin role (`admin.roles`) is the manager: the staff member, the network's coordinator, is given the
    // agency's admin membership too, and that is the one ended.
    w.db.exec(&format!(
        "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope) \
         SELECT tenant_id, '{staff_m}', actor_id, org_unit_id, 'manager', scope FROM memberships \
         WHERE tenant_id = '{}' AND role = 'coordinator' LIMIT 1",
        w.a.0
    ))
    .await;
    let tok = w
        .member(
            Uuid::new_v4(),
            "staff-2",
            &[
                (stand_in_m, w.a, w.net, "manager", &[w.net]),
                (Uuid::new_v4(), w.a, w.net, "coordinator", &[w.net]),
            ],
        )
        .await;
    w.member(
        other,
        "staff-3",
        &[
            (other_m, w.a, w.net, "manager", &[w.net]),
            (Uuid::new_v4(), w.a, w.net, "coordinator", &[w.net]),
        ],
    )
    .await;
    w.db.exec(&format!(
        "UPDATE memberships SET ends_at = now() + interval '1 day' WHERE tenant_id = '{}' AND id = '{stand_in_m}'",
        w.a.0
    ))
    .await;
    w.db.exec(&format!(
        "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id, status) \
         VALUES ('{}', '{record}', '{}', 'Kit', 'Bee', 'staff', '{other}', 'active')",
        w.a.0, w.net
    ))
    .await;
    for status in ["suspended", "archived"] {
        w.db.exec(&format!(
            "UPDATE individuals SET status = '{status}' WHERE id = '{record}'"
        ))
        .await;
        let r = w.end(&tok, staff_m).await;
        assert_eq!(
            (r.0, r.1["code"].clone()),
            (StatusCode::CONFLICT, J::from("membership.last_admin")),
            "A CLOSED ADMIN KEEPS THE AGENCY: the other lasting admin is {status}"
        );
    }
    w.db.exec(&format!(
        "UPDATE individuals SET status = 'active' WHERE id = '{record}'"
    ))
    .await;
    let r = w.end(&tok, staff_m).await;
    assert_eq!(
        r.0,
        StatusCode::OK,
        "the other admin can sign in again: {r:?}"
    );
}

/// The sign-up screen's read (k-signup-screen part B): the agency's terms version and the caller's own open request,
/// under the same checks as a request. Closed and unknown agencies answer alike, another subject's request is never
/// the caller's, and a person linked in the agency is told so.
#[tokio::test]
async fn the_sign_up_screen_reads_the_terms_version_and_the_callers_own_open_request() {
    let Some(w) = world().await else { return };
    let (tok, other) = (TRUSTED.token("new-1"), TRUSTED.token("new-2"));
    w.user("new-1", "ada@example.test", true);
    w.user("new-2", "bo@example.test", true);
    let wr = &w;
    let status = |tok: String, tenant: TenantId| async move {
        let (st, j) = wr.req("GET", "/v1/sign-up", &tok, Some(tenant), None).await;
        (st, j)
    };
    let code = |r: (StatusCode, J)| (r.0, r.1["code"].as_str().unwrap_or("").to_string());
    let (st, _) = w.req_as("GET", "/v1/sign-up", None, Some(w.a), None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "no sign-in, no answer");
    // Closed, unknown and without terms: one answer, which names nothing of the agency.
    let closed = code(status(tok.clone(), w.a).await);
    assert_eq!(
        closed,
        (StatusCode::FORBIDDEN, "identity.not_member".into()),
        "the screen reads nothing where the agency takes no sign-ups"
    );
    assert_eq!(
        code(status(tok.clone(), TenantId(Uuid::new_v4())).await),
        closed
    );
    let set = |key: &'static str, value: &'static str| async move {
        wr.db
            .exec(&format!(
                "INSERT INTO config_values (tenant_id, id, key, value) VALUES ('{}', '{}', '{key}', '{value}') \
                 ON CONFLICT (tenant_id, key) DO UPDATE SET value = EXCLUDED.value",
                wr.a.0,
                Uuid::new_v4(),
            ))
            .await;
    };
    set("identity.terms_version", "\"v1\"").await;
    assert_eq!(
        code(status(tok.clone(), w.a).await),
        closed,
        "terms but no sign-ups: closed like an agency that takes none"
    );
    set("identity.self_signup", "true").await;
    set("identity.terms_version", "\"\"").await;
    assert_eq!(
        code(status(tok.clone(), w.a).await),
        closed,
        "an agency without a terms version takes no requests, and says so like a closed one"
    );
    set("identity.terms_version", "\"v1\"").await;
    // kmob #147: a version without the text's address: the screen says so, and no client can file a consent
    let (st, j) = status(tok.clone(), w.a).await;
    assert_eq!(
        (st, j.clone()),
        (
            StatusCode::OK,
            json!({ "terms_version": "v1", "terms_url": null, "open_request": null })
        ),
        "terms not published yet"
    );
    let (st, j) = w
        .req(
            "POST",
            "/v1/sign-up",
            &tok,
            Some(w.a),
            Some(json!({ "name": "Ada", "account_type": "parent", "terms_version": "v1" })),
        )
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (
            StatusCode::CONFLICT,
            Some("identity.signup_terms_unpublished")
        ),
        "AN OLD CLIENT FILES NO CONSENT TO AN UNPUBLISHED TEXT"
    );
    set("identity.terms_url", "\"https://example.test/terms\"").await;
    let (st, j) = status(tok.clone(), w.a).await;
    assert_eq!(
        (st, j.clone()),
        (
            StatusCode::OK,
            json!({ "terms_version": "v1", "terms_url": "https://example.test/terms", "open_request": null })
        ),
        "the terms to consent to, their text, and no request yet"
    );
    let (st, j) = w
        .req(
            "POST",
            "/v1/sign-up",
            &tok,
            Some(w.a),
            Some(json!({ "name": "Ada", "account_type": "parent", "terms_version": "v1" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let id = j["id"].clone();
    assert_eq!(
        status(tok.clone(), w.a).await.1["open_request"],
        id,
        "the caller's own open request"
    );
    assert_eq!(
        status(other.clone(), w.a).await.1,
        json!({ "terms_version": "v1", "terms_url": "https://example.test/terms", "open_request": null }),
        "another subject's request is not theirs"
    );
    assert_eq!(
        code(status(tok.clone(), w.b).await),
        closed,
        "nor is it in another agency"
    );
    // A declined request is not open: the other subject's, filed then declined by a coordinator.
    let (st, j) = w
        .req(
            "POST",
            "/v1/sign-up",
            &other,
            Some(w.a),
            Some(json!({ "name": "Bo", "account_type": "parent", "terms_version": "v1" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = w
        .req(
            "POST",
            &format!("/v1/commands/signups/{}/decline", j["id"].as_str().unwrap()),
            &w.staff,
            Some(w.a),
            Some(json!({ "inputs": {} })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        status(other, w.a).await.1["open_request"],
        J::Null,
        "a declined request is not open"
    );
    // Accepted: the person is linked, and the screen says so.
    let (st, j) = w
        .req(
            "POST",
            &format!("/v1/signups/{}/approve", id.as_str().unwrap()),
            &w.staff,
            Some(w.a),
            Some(json!({ "actor_id": w.tutor })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        code(status(tok, w.a).await),
        (StatusCode::CONFLICT, "identity.already_linked".into()),
        "a linked person is told so"
    );
}

/// The sign-up screen's read spends the attempt windows of a request (rev7 kmob #125): a person who is nobody in the
/// agency cannot ask the provider and the database without limit, and every refusal logs its code like a request's.
#[tokio::test]
async fn the_sign_up_screen_reads_within_the_attempt_windows_and_logs_each_refusal() {
    let Some(w) = world_with(RedeemLimits {
        per_subject: 3,
        per_address: 100,
        keys_max: 10_000,
    })
    .await
    else {
        return;
    };
    w.user("reader", "r@example.test", true);
    let tok = TRUSTED.token("reader");
    for _ in 0..3 {
        let (st, j) = w.req("GET", "/v1/sign-up", &tok, Some(w.a), None).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (StatusCode::FORBIDDEN, Some("identity.not_member"))
        );
    }
    let (st, j) = w.req("GET", "/v1/sign-up", &tok, Some(w.a), None).await;
    assert_eq!(
        (st, j["code"].as_str(), j["params"]["scope"].as_str()),
        (
            StatusCode::TOO_MANY_REQUESTS,
            Some("edge.rate_limited"),
            Some("subject")
        ),
        "the sign-up screen's reads per subject limited"
    );
    // the window is the request's own: the person cannot ask either
    let (st, _) = w
        .req(
            "POST",
            "/v1/sign-up",
            &tok,
            Some(w.a),
            Some(json!({ "terms_version": "v1" })),
        )
        .await;
    assert_eq!(
        st,
        StatusCode::TOO_MANY_REQUESTS,
        "one window for reads and requests"
    );
    assert_eq!(
        w.logs.lock().unwrap().clone(),
        [
            "sign-in refused: identity.not_member",
            "sign-in refused: identity.not_member",
            "sign-in refused: identity.not_member",
            "sign-in refused: edge.rate_limited",
            "sign-in refused: edge.rate_limited",
        ],
        "the sign-up screen logs one code-only line per refusal"
    );
}
