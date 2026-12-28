//! f-ai-assistant part 1: `POST /v1/occurrences/{id}/assistant`. A tutor of the session (`video.assistant.ways`) asks
//! the AI about it once the agency lists `session_assistant` in `ai.features` and the simulator is connected; the
//! pupil, the parent, another tutor and a stranger get not found; what reaches the provider is the platform text, the
//! session's closed choices the agency allows (`video.assistant.context`, `video.assistant.allowed`) and times, and the
//! conversation, never a title or a person.
//! A file of its own: the video provider is set once per process.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_ai::simulator;
use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::secrets::{Keyring, SecretValue};
use kernel::testkit::TestDb;
use kernel::{SettingsChange, SystemClock};
use kernel_api::{ActorId, Clock, RecordId, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

const KEY: &str = "test-key";
const SECRET: &str = "test-secret-at-least-32-bytes-long-0123";

struct W {
    db: TestDb,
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
}

fn uuid(j: &J) -> Uuid {
    Uuid::parse_str(j.as_str().unwrap_or_else(|| panic!("not a uuid: {j}"))).unwrap()
}

async fn world() -> Option<W> {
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
    let key = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, [7u8; 32]);
    let base = db
        .kernel_on(clock.clone(), m)
        .with_providers(vec![simulator::DECLARATION])
        .unwrap()
        .with_secrets(Keyring::parse(&format!("k1:{key}")).unwrap());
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
    Some(W {
        db,
        s,
        tenant,
        site,
        admin,
        admin_id,
    })
}

impl W {
    fn admin_ctx(&self) -> RequestCtx {
        RequestCtx::user(self.tenant, ActorId(self.admin_id))
    }

    /// Writes the agency's settings as `values`, over the version `version` (0 for the first write).
    async fn set(&self, version: i64, values: J) {
        let change = SettingsChange {
            version,
            values: values
                .as_object()
                .unwrap()
                .clone()
                .into_iter()
                .map(|(k, v)| (k, Some(v)))
                .collect(),
            ..Default::default()
        };
        self.s
            .kernel
            .change_settings(&self.admin_ctx(), change, false)
            .await
            .unwrap();
    }

    /// The simulator connected, with its key, proven (on).
    async fn connect(&self) {
        let put = kernel::connections::ConnectionPut {
            provider: simulator::ID.into(),
            settings: Default::default(),
            off: None,
        };
        let k = &self.s.kernel;
        k.put_connection(&self.admin_ctx(), "ai", put)
            .await
            .unwrap();
        k.set_secret(
            &self.admin_ctx(),
            simulator::KEY.0,
            SecretValue::new("a-key"),
        )
        .await
        .unwrap();
        let t = self.tenant.0;
        self.db
            .exec(&format!(
                "UPDATE tenant_connections SET state = 'on' WHERE tenant_id = '{t}'"
            ))
            .await;
    }

    /// A call room for `occurrence`, as the video adapter opens one.
    async fn room(&self, occurrence: Uuid) {
        let id = format!("{}_{}", self.tenant.0.simple(), occurrence.simple());
        let r: kernel_api::Record = [
            ("id", kernel_api::Value::Uuid(Uuid::now_v7())),
            ("occurrence_id", kernel_api::Value::Uuid(occurrence)),
            ("room_id", kernel_api::Value::Text(id.clone())),
            ("join_url", kernel_api::Value::Text(format!("livekit:{id}"))),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        let flow = RequestCtx::system(self.tenant, kernel_api::Cause::Flow);
        kernel_api::Records::create(self.s.kernel.as_ref(), &flow, "occurrence_rooms", r)
            .await
            .expect("a room record");
    }

    async fn calls(&self) -> i64 {
        let t = self.tenant.0;
        self.db
            .scalar(&format!(
                "SELECT count(*)::int8 FROM ai_calls WHERE tenant_id = '{t}' AND feature = 'session_assistant'"
            ))
            .await
    }
}

fn question(text: &str) -> J {
    json!({ "messages": [{ "from": "person", "text": text }] })
}

#[tokio::test]
async fn a_tutor_of_the_session_asks_the_assistant_and_nobody_else_may() {
    server::api::video::configure(adapter_video::livekit::LiveKitConfig {
        url: "http://127.0.0.1:9".into(),
        api_key: KEY.into(),
        api_secret: SECRET.into(),
    })
    .expect("the provider set before any request");
    let Some(w) = world().await else { return };
    let tok = |a: Uuid| w.s.auth.issue(w.tenant, ActorId(a), 3600).unwrap();
    w.ok("/test/clock", json!({ "set": "2027-02-01T10:00:00Z" }))
        .await;
    let tutor = uuid(
        &w.ok("/test/scenarios/provider_ready", json!({ "site": w.site }))
            .await["tutor"],
    );
    let other_tutor = uuid(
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
    let organiser = uuid(
        &w.ok("/test/scenarios/provider_ready", json!({ "site": w.site }))
            .await["tutor"],
    );
    let substitute = uuid(
        &w.ok("/test/scenarios/provider_ready", json!({ "site": w.site }))
            .await["tutor"],
    );
    let body = json!({ "site_id": w.site, "provider_id": tutor, "beneficiary_id": child,
                       "title": "Maths with Lea Martin", "starts_at": "2027-02-01T16:00:00Z",
                       "ends_at": "2027-02-01T17:00:00Z", "organisers": [organiser] });
    let o = uuid(&w.ok("/v1/occurrences", body).await["id"]);
    w.db.exec(&format!(
        "UPDATE occurrences SET substitute_id = '{substitute}' WHERE id = '{o}'"
    ))
    .await;
    w.room(o).await;
    let path = format!("/v1/occurrences/{o}/assistant");
    // What the join answer says of the assistant (the page offers it only then), in the call's window.
    let offered = |who: Uuid| {
        let (t, path, w) = (tok(who), format!("/v1/occurrences/{o}/join"), &w);
        async move {
            w.ok("/test/clock", json!({ "set": "2027-02-01T15:55:00Z" }))
                .await;
            let (st, _, j) = w.req(&path, &t, None).await;
            w.ok("/test/clock", json!({ "set": "2027-02-01T10:00:00Z" }))
                .await;
            assert_eq!(st, StatusCode::OK, "{j}");
            j["room"]["assistant"]
                .as_bool()
                .unwrap_or_else(|| panic!("NO ASSISTANT IN THE JOIN ANSWER: {j}"))
        }
    };
    let ask = |who: Uuid, b: J| {
        let (t, path, w) = (tok(who), path.clone(), &w);
        async move { w.post_as(&path, &t, None, b).await }
    };
    let unknown = w
        .post_as(
            &format!("/v1/occurrences/{}/assistant", Uuid::now_v7()),
            &tok(tutor),
            None,
            question("x"),
        )
        .await;
    assert_eq!(unknown.0, StatusCode::NOT_FOUND, "{unknown:?}");

    // Off: not connected, then connected but not listed in ai.features. Nothing is counted.
    let (st, j) = ask(tutor, question("Key points?")).await;
    assert_eq!(j["code"], "ai.not_connected", "{st} {j}");
    w.connect().await;
    let (st, j) = ask(tutor, question("Key points?")).await;
    assert_eq!(
        j["code"], "ai.switched_off",
        "THE SESSION ASSISTANT ON BY DEFAULT: {st} {j}"
    );
    assert_eq!(w.calls().await, 0, "a refused question holds nothing");

    assert!(
        !offered(tutor).await,
        "THE ASSISTANT OFFERED BEFORE THE AGENCY SWITCHED IT ON"
    );
    // On, with the session's title and pupil listed for the context too: they are left out (below).
    // The agency's clock is Paris's: the session's time reaches the AI in it (owner, 27 Dec).
    w.set(0, json!({ "ai.features": ["session_assistant"], "tenant.time_zone": "Europe/Paris",
                  "video.assistant.context": ["title", "kind", "beneficiary_id", "starts_at", "data"],
                  "video.assistant.allowed": ["kind.tutorial"] }))
        .await;
    let (st, j) = ask(tutor, question("Key points?")).await;
    assert_eq!(st, StatusCode::OK, "THE SESSION'S TUTOR MAY NOT ASK: {j}");
    assert_eq!(
        j["text"], "This is a simulated answer. Nothing was sent.",
        "{j}"
    );
    assert_eq!(w.calls().await, 1, "the question is counted once");
    assert!(
        offered(tutor).await,
        "THE ASSISTANT NOT OFFERED TO THE SESSION'S TUTOR"
    );
    assert!(!offered(child).await, "THE ASSISTANT OFFERED TO THE PUPIL");

    // The pupil, the parent and another tutor: the answer an unknown session gets. A stranger (no member of the
    // agency) is refused before any session is looked at, as on every route.
    for (who, name) in [
        (child, "THE PUPIL"),
        (parent, "THE PARENT"),
        (other_tutor, "ANOTHER TUTOR"),
    ] {
        let got = ask(who, question("Key points?")).await;
        assert_eq!(
            got.0,
            StatusCode::NOT_FOUND,
            "{name} MAY ASK THE SESSION ASSISTANT: {got:?}"
        );
    }
    // The parent acting for the pupil is still the parent: the call's join rules read the person signed in.
    let got = w
        .post_as(&path, &tok(parent), Some(child), question("Key points?"))
        .await;
    assert_eq!(
        got.0,
        StatusCode::NOT_FOUND,
        "ACTING FOR THE PUPIL, A PARENT MAY ASK THE SESSION ASSISTANT: {got:?}"
    );
    let got = ask(Uuid::new_v4(), question("Key points?")).await;
    assert_eq!(
        got.0,
        StatusCode::FORBIDDEN,
        "A STRANGER MAY ASK THE SESSION ASSISTANT: {got:?}"
    );
    let got = ask(child, json!({ "messages": "not a conversation" })).await;
    assert_eq!(
        got.0,
        StatusCode::NOT_FOUND,
        "A BODY JUDGED BEFORE THE CALLER: {got:?}"
    );
    assert_eq!(w.calls().await, 1, "a refused caller holds nothing");
    // The session's organiser and its substitute ask, as the pack lists the organiser and the provider.
    for (who, name) in [(organiser, "THE ORGANISER"), (substitute, "THE SUBSTITUTE")] {
        let (st, j) = ask(who, question("Key points?")).await;
        assert_eq!(st, StatusCode::OK, "{name} OF THE SESSION MAY NOT ASK: {j}");
    }
    assert_eq!(w.calls().await, 3, "each question is counted once");

    // What reaches the provider: the session's closed choices and times only, even with its title and pupil listed.
    let b: server::help_chat::Body = serde_json::from_value(question("Key points?")).unwrap();
    let q = server::session_assistant::question(
        &w.s,
        &RequestCtx::user(w.tenant, ActorId(tutor)),
        RecordId(o),
        Ok(b),
    )
    .await
    .unwrap_or_else(|e| panic!("{:?}", e.0));
    let sent = format!("{}\n{:?}", q.instructions, q.messages);
    for name in ["Lea", "Martin", &child.to_string()] {
        assert!(
            !sent.contains(name),
            "A PUPIL REACHES THE PROVIDER ({name}): {sent}"
        );
    }
    assert!(sent.ends_with("The session:\ntime_zone: Europe/Paris\nkind: tutorial\nstarts_at: 2027-02-01T17:00:00+01:00\n[AiMessage { speaker: Person, text: \"Key points?\" }]"), "THE SESSION'S FACTS ARE NOT TOLD IN THE AGENCY'S ZONE: {sent}");

    // A choice the agency did not allow is not told, though its field is listed (owner, 28 Dec: a closed choice can
    // still say something about a pupil).
    w.set(1, json!({ "ai.features": ["session_assistant"], "tenant.time_zone": "Europe/Paris",
                  "video.assistant.context": ["title", "kind", "beneficiary_id", "starts_at", "data"],
                  "video.assistant.allowed": ["kind.meeting"] }))
        .await;
    let b: server::help_chat::Body = serde_json::from_value(question("Key points?")).unwrap();
    let q = server::session_assistant::question(
        &w.s,
        &RequestCtx::user(w.tenant, ActorId(tutor)),
        RecordId(o),
        Ok(b),
    )
    .await
    .unwrap_or_else(|e| panic!("{:?}", e.0));
    let sent = format!("{}\n{:?}", q.instructions, q.messages);
    assert!(
        !sent.contains("kind:") && sent.contains("starts_at: 2027-02-01T17:00:00+01:00"),
        "A CHOICE THE AGENCY DID NOT ALLOW REACHES THE PROVIDER: {sent}"
    );

    // A cancelled session: the answer an unknown session gets, for its tutor too.
    w.ok(
        &format!("/v1/commands/occurrences/{o}/cancel"),
        json!({ "inputs": { "reason": "site_closed" } }),
    )
    .await;
    let got = ask(tutor, question("Key points?")).await;
    assert_eq!(
        got.0,
        StatusCode::NOT_FOUND,
        "THE ASSISTANT ASKED ABOUT A CANCELLED SESSION: {got:?}"
    );
}
