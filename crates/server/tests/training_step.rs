//! A completed training opens the sign-up step that waits for it, once (ADR 044, c-training-platform part 3), over HTTP
//! with the simulated platform: enrolled out, the signed `training.completed` back, the step open. A message for a key
//! this agency does not know, or not signed, opens nothing.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use adapter_inbound::simulator::{HEADER, SECRET, sign};
use adapter_training::simulator::{self, KEY, Simulator};
use adapter_training::{Gate, Service};
use axum::body::Body;
use axum::http::Request;
use base64::Engine;
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::connections::ConnectionPut;
use kernel::secrets::{Keyring, SecretValue};
use kernel::testkit::TestDb;
use kernel::training::Enrolment;
use kernel_api::{ActorId, Clock, RequestCtx, TenantId, TimeDelta, Utc, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

const SIGNED_WITH: &str = "secret-of-the-agency";

struct W {
    db: TestDb,
    s: Shared,
    platform: Simulator,
    sync: Enrolment<Gate<Arc<kernel::Kernel>>>,
}

struct Agency {
    tenant: TenantId,
    net: Uuid,
    admin: RequestCtx,
    token: String,
    /// The key of its account on the platform.
    key: &'static str,
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let m = manifest::tutoring();
    let key = base64::engine::general_purpose::STANDARD.encode([7u8; 32]);
    let k = Arc::new(
        db.kernel(clock.clone())
            .with_manifest(m)
            .with_providers(vec![simulator::DECLARATION])
            .unwrap()
            .with_secrets(Keyring::parse(&format!("k1:{key}")).unwrap()),
    );
    let platform = Simulator::default();
    let services: Vec<Box<dyn Service>> = vec![Box::new(platform.clone())];
    let sync = Enrolment::new(k.clone(), Gate::new(k.clone(), services));
    let s = Arc::new(AppState {
        kernel: k,
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: m,
        occurrence_blueprint: Arc::new(m.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    Some(W {
        db,
        s,
        platform,
        sync,
    })
}

impl W {
    async fn set(&self, a: &Agency, key: &str, v: J) {
        let k = &self.s.kernel;
        k.set_tenant_setting(&a.admin, key, v).await.unwrap();
    }

    /// An agency with no training platform.
    async fn bare(&self, key: &'static str) -> Agency {
        let tenant = TenantId(Uuid::new_v4());
        self.db.add_tenant(tenant, true).await;
        let net = Uuid::new_v4();
        self.db
            .add_org_named(tenant, &[(net, None, "Network")])
            .await;
        let who = ActorId(Uuid::new_v4());
        self.db
            .bootstrap_member(tenant, who, net, "coordinator", &[net])
            .await;
        Agency {
            tenant,
            net,
            admin: RequestCtx::user(tenant, who),
            token: self.s.auth.issue(tenant, who, 3600).unwrap(),
            key,
        }
    }

    /// An agency that enrols who teaches remotely, and hears the platform's messages.
    async fn agency(&self, key: &'static str) -> Agency {
        let a = self.bare(key).await;
        let k = &self.s.kernel;
        let put = ConnectionPut {
            provider: simulator::ID.into(),
            settings: Default::default(),
            off: None,
        };
        k.put_connection(&a.admin, "training", put).await.unwrap();
        for (name, value) in [(KEY.0, key), (SECRET, SIGNED_WITH)] {
            k.set_secret(&a.admin, name, SecretValue::new(value))
                .await
                .unwrap();
        }
        let t = a.tenant.0;
        self.db
            .exec(&format!(
                "UPDATE tenant_connections SET state = 'on' WHERE tenant_id = '{t}'"
            ))
            .await;
        self.set(&a, "training.groups", json!(["remote=online"]))
            .await;
        self.set(&a, "training.enrol", json!(true)).await;
        // These tests are about the training alone.
        self.set(&a, "background_check.dossier", json!(false)).await;
        self.set(&a, "inbound.providers", json!(["simulator"]))
            .await;
        a
    }

    /// A person whose meeting and charter are done: the team's validation is next.
    async fn person(&self, a: &Agency, kind: &str) -> Uuid {
        let (t, net, id) = (a.tenant.0, a.net, Uuid::new_v4());
        self.db
            .exec(&format!(
                "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, email, modes, \
                 info_meeting_on, rules_accepted_on) VALUES ('{t}', '{id}', '{net}', 'Ana', 'Martin', '{kind}', \
                 '{id}@example.test', '[\"remote\"]', '2026-10-01', '2026-10-02')"
            ))
            .await;
        id
    }

    async fn http(&self, req: Request<Body>) -> (u16, J) {
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status().as_u16();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    async fn call(&self, a: &Agency, method: &str, path: &str) -> (u16, J) {
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {}", a.token));
        self.http(req.body(Body::empty()).unwrap()).await
    }

    /// Staff put a certificate on the person's record.
    async fn certificate(&self, a: &Agency, person: Uuid) {
        let path = format!("/v1/files/individual/{person}/training_certificate?name=done.pdf");
        let req = Request::builder()
            .method("PUT")
            .uri(path)
            .header("authorization", format!("Bearer {}", a.token));
        let (st, j) = self
            .http(req.body(Body::from("%PDF-1.7\n  ")).unwrap())
            .await;
        assert_eq!(st, 200, "{j}");
    }

    /// Staff record that the person completed the training elsewhere: the status and the refusal's code.
    async fn by_hand(&self, a: &Agency, person: Uuid) -> (u16, J) {
        let path = format!("/v1/onboarding/{person}/training");
        let (st, j) = self.call(a, "POST", &path).await;
        (st, j["code"].clone())
    }

    /// The validation step: its state, and whether it waits for the training.
    async fn validation(&self, a: &Agency, person: Uuid) -> (String, bool) {
        let path = format!("/v1/onboarding/{person}");
        let (st, j) = self.call(a, "GET", &path).await;
        assert_eq!(st, 200, "{j}");
        let steps = j["steps"].as_array().unwrap();
        let s = steps.iter().find(|s| s["id"] == "validation").unwrap();
        let state = s["state"].as_str().unwrap().to_string();
        (state, s["needs_training"].as_bool().unwrap())
    }

    /// The platform of `a` says the person of `key` completed.
    async fn completed(&self, a: &Agency, id: &str, key: Uuid, secret: &str) -> (u16, J) {
        let at = Utc::now() + TimeDelta::days(3);
        let body =
            json!({ "id": id, "kind": "training.completed", "data": { "person": key, "at": at } });
        let body = body.to_string();
        let sig = sign(secret, Utc::now(), body.as_bytes());
        let req = Request::builder()
            .method("POST")
            .uri(format!("/v1/inbound/{}/simulator", a.tenant.0))
            .header(HEADER, sig);
        self.http(req.body(Body::from(body)).unwrap()).await
    }

    async fn enrol(&self, a: &Agency) {
        self.sync.run_once(a.tenant).await.unwrap();
    }

    /// The key of the one person on the platform of `a`.
    fn key(&self, a: &Agency) -> Uuid {
        let people = self.platform.people(a.key);
        assert_eq!(people.len(), 1);
        *people.keys().next().unwrap()
    }

    async fn count(&self, q: &str) -> i64 {
        self.db.scalar(&format!("SELECT count(*) FROM {q}")).await
    }
}

fn waits() -> (String, bool) {
    ("locked".into(), true)
}

fn open() -> (String, bool) {
    ("available".into(), false)
}

#[tokio::test]
async fn a_completed_training_opens_the_step_once() {
    let Some(w) = world().await else { return };
    let a = w.agency("key-a").await;
    let ana = w.person(&a, "tutor").await;
    let step = format!("/v1/onboarding/{ana}/steps/validation");
    // No step waits until the agency says which.
    assert_eq!(w.validation(&a, ana).await, open());
    w.set(&a, "training.steps", json!(["remote_tutor/validation"]))
        .await;
    assert_eq!(
        w.validation(&a, ana).await,
        waits(),
        "A STEP OPENED BEFORE THE TRAINING"
    );
    let (st, j) = w.call(&a, "POST", &step).await;
    assert_eq!(
        (st, &j["code"]),
        (409, &json!("onboarding.step_locked")),
        "A STEP WAS DONE BEFORE THE TRAINING: {j}"
    );
    w.enrol(&a).await;
    let key = w.key(&a);
    // Only the signed message may ask whose key it is.
    let asked = w.s.kernel.trained_person(&a.admin, key).await;
    assert!(asked.is_err(), "A USER ASKED WHOSE KEY THIS IS");
    let r = w.completed(&a, "m-1", key, SIGNED_WITH).await;
    assert_eq!(r, (200, json!({ "status": "handled" })));
    assert_eq!(
        w.validation(&a, ana).await,
        open(),
        "A COMPLETED TRAINING DID NOT OPEN THE STEP"
    );
    // Never a day to come, whatever the platform says.
    let today = Utc::now().date_naive();
    let on = format!("individuals WHERE id = '{ana}' AND trained_on = '{today}'");
    assert_eq!(w.count(&on).await, 1, "COMPLETED ON A DAY TO COME");
    // The same message again, and another one later: one write, and its day stays.
    let earlier = format!("UPDATE individuals SET trained_on = '2026-11-02' WHERE id = '{ana}'");
    w.db.exec(&earlier).await;
    let r = w.completed(&a, "m-1", key, SIGNED_WITH).await;
    assert_eq!(r.1["status"], "repeated");
    let r = w.completed(&a, "m-2", key, SIGNED_WITH).await;
    assert_eq!(r, (200, json!({ "status": "handled" })));
    let first = format!("individuals WHERE id = '{ana}' AND trained_on = '2026-11-02'");
    assert_eq!(w.count(&first).await, 1, "COMPLETED TWICE");
    let trail = format!("trail WHERE record_id = '{ana}' AND action = 'training_done'");
    assert_eq!(w.count(&trail).await, 1);
    let (st, j) = w.call(&a, "POST", &step).await;
    assert_eq!(st, 200, "{j}");
    assert_eq!(w.validation(&a, ana).await, ("completed".into(), false));
    w.db.drop_db().await;
}

#[tokio::test]
async fn a_message_about_nobody_here_opens_nothing() {
    let Some(w) = world().await else { return };
    let (a, b) = (w.agency("key-a").await, w.agency("key-b").await);
    let ana = w.person(&a, "tutor").await;
    let bea = w.person(&b, "tutor").await;
    for x in [&a, &b] {
        w.set(x, "training.steps", json!(["remote_tutor/validation"]))
            .await;
        w.enrol(x).await;
    }
    let refused = (409, json!("training.unknown_person"));
    // The person's own id is no key, and neither is the key of another agency's person.
    let mut answers = vec![];
    for (id, key) in [("m-1", ana), ("m-2", w.key(&b)), ("m-3", Uuid::new_v4())] {
        let (st, j) = w.completed(&a, id, key, SIGNED_WITH).await;
        answers.push((st, j["code"].clone()));
    }
    let (st, _) = w.completed(&a, "m-4", w.key(&a), "another-secret").await;
    assert_eq!(st, 401);
    assert_eq!(
        w.count("individuals WHERE trained_on IS NOT NULL").await,
        0,
        "A MESSAGE ABOUT NOBODY HERE COMPLETED A TRAINING"
    );
    assert_eq!(answers, vec![refused; 3]);
    assert_eq!(w.validation(&a, ana).await, waits());
    assert_eq!(w.validation(&b, bea).await, waits());
    assert_eq!(w.count("inbound_messages").await, 0);
    w.db.drop_db().await;
}

/// A guardian's journey has a step of the same name, and an agency may train the remote tutors alone.
#[tokio::test]
async fn only_the_people_who_are_trained_wait() {
    let Some(w) = world().await else { return };
    let a = w.agency("key-a").await;
    let steps = json!(["remote_tutor/validation", "guardian/validation"]);
    w.set(&a, "training.steps", steps).await;
    let gina = w.person(&a, "guardian").await;
    assert_eq!(
        w.validation(&a, gina).await,
        open(),
        "A PERSON NOBODY TRAINS WAITS FOR THE TRAINING"
    );
    let leo = w.person(&a, "tutor").await;
    assert_eq!(w.validation(&a, leo).await, waits());
    let on_site = format!("UPDATE individuals SET modes = '[\"in_person\"]' WHERE id = '{leo}'");
    w.db.exec(&on_site).await;
    assert_eq!(
        w.validation(&a, leo).await,
        open(),
        "A STEP OF ANOTHER JOURNEY WAITS"
    );
    // Done before the agency asked for the training: it stays done.
    let done = format!(
        "UPDATE individuals SET modes = '[\"remote\"]', record_validated_on = '2026-10-03' WHERE id = '{leo}'"
    );
    w.db.exec(&done).await;
    assert_eq!(
        w.validation(&a, leo).await,
        ("completed".into(), false),
        "A STEP DONE WAS TAKEN BACK"
    );
    w.db.drop_db().await;
}

/// Who completed the training is not enrolled again, and keeps their place.
#[tokio::test]
async fn who_completed_is_not_asked_for_again() {
    let Some(w) = world().await else { return };
    let a = w.agency("key-a").await;
    let done = w.person(&a, "tutor").await;
    w.db.exec(&format!(
        "UPDATE individuals SET trained_on = '2026-10-05' WHERE id = '{done}'"
    ))
    .await;
    w.enrol(&a).await;
    assert_eq!(
        w.count("training_people").await,
        0,
        "A PERSON TRAINED ALREADY WAS QUEUED"
    );
    w.person(&a, "tutor").await;
    w.enrol(&a).await;
    let key = w.key(&a);
    w.completed(&a, "m-1", key, SIGNED_WITH).await;
    w.db.exec("UPDATE training_people SET next_at = now() - interval '1 day'")
        .await;
    let r = w.sync.run_once(a.tenant).await.unwrap();
    assert_eq!(
        (r.enrolled, r.left),
        (0, 1),
        "ENROLLED AGAIN AFTER THE TRAINING"
    );
    assert_eq!(w.key(&a), key);
    w.db.drop_db().await;
}

/// With no platform at all: staff check the certificate and record the training.
#[tokio::test]
async fn a_certificate_checked_by_staff_opens_the_step() {
    let Some(w) = world().await else { return };
    let (a, b) = (w.bare("key-a").await, w.bare("key-b").await);
    w.set(&a, "training.steps", json!(["remote_tutor/validation"]))
        .await;
    let ana = w.person(&a, "tutor").await;
    assert_eq!(w.validation(&a, ana).await, waits());
    assert_eq!(
        w.by_hand(&a, ana).await,
        (409, json!("training.no_certificate")),
        "A TRAINING RECORDED WITHOUT ITS CERTIFICATE"
    );
    w.certificate(&a, ana).await;
    assert_eq!(w.validation(&a, ana).await, waits(), "A FILE IS NO PROOF");
    // Another agency's staff learn nothing of her.
    assert_eq!(w.by_hand(&b, ana).await.0, 404);
    assert_eq!(w.by_hand(&a, ana).await, (200, J::Null));
    assert_eq!(w.validation(&a, ana).await, open());
    // Once: the day of the first time stays.
    let earlier = format!("UPDATE individuals SET trained_on = '2026-11-02' WHERE id = '{ana}'");
    w.db.exec(&earlier).await;
    assert_eq!(
        w.by_hand(&a, ana).await,
        (409, json!("training.done_already")),
        "A TRAINING RECORDED TWICE"
    );
    // Nobody the pack does not train.
    let gina = w.person(&a, "guardian").await;
    w.certificate(&a, gina).await;
    assert_eq!(
        w.by_hand(&a, gina).await,
        (409, json!("training.not_for_them")),
        "A PERSON NOBODY TRAINS WAS TRAINED"
    );
    // Staff who teach too do not check their own.
    let me = w.person(&a, "tutor").await;
    w.certificate(&a, me).await;
    let actor = a.admin.actor.0;
    let own = format!("UPDATE individuals SET actor_id = '{actor}' WHERE id = '{me}'");
    w.db.exec(&own).await;
    assert_eq!(
        w.by_hand(&a, me).await,
        (409, json!("onboarding.staff_only")),
        "SOMEONE RECORDED THEIR OWN TRAINING"
    );
    w.db.drop_db().await;
}

/// Acting for a colleague changes nothing: neither one's own training nor the colleague's is recorded that way.
#[tokio::test]
async fn nobody_records_their_own_training_through_a_colleague() {
    let Some(w) = world().await else { return };
    let a = w.bare("key-a").await;
    let (t, net, me) = (a.tenant.0, a.net, a.admin.actor.0);
    // A second site: nobody acts for who manages the whole agency.
    w.db.add_org_named(a.tenant, &[(Uuid::new_v4(), None, "Other")])
        .await;
    let colleague = ActorId(Uuid::new_v4());
    w.db.bootstrap_member(a.tenant, colleague, net, "coordinator", &[net])
        .await;
    w.db.exec(&format!(
        "INSERT INTO delegations (tenant_id, id, actor_id, subject_id, org_unit_id) \
         VALUES ('{t}', gen_random_uuid(), '{me}', '{}', '{net}')",
        colleague.0
    ))
    .await;
    let acting = async |person: Uuid| {
        let req = Request::builder()
            .method("POST")
            .uri(format!("/v1/onboarding/{person}/training"))
            .header("authorization", format!("Bearer {}", a.token))
            .header("x-acting-for", colleague.0.to_string());
        let (st, j) = w.http(req.body(Body::empty()).unwrap()).await;
        (st, j["code"].clone())
    };
    for (whose, actor) in [("MY", me), ("THE COLLEAGUE'S", colleague.0)] {
        let person = w.person(&a, "tutor").await;
        w.certificate(&a, person).await;
        let own = format!("UPDATE individuals SET actor_id = '{actor}' WHERE id = '{person}'");
        w.db.exec(&own).await;
        assert_eq!(
            acting(person).await,
            (409, json!("onboarding.staff_only")),
            "{whose} OWN TRAINING WAS RECORDED THROUGH A COLLEAGUE"
        );
    }
    let done = "individuals WHERE trained_on IS NOT NULL";
    assert_eq!(w.count(done).await, 0);
    // Anyone else's is recorded, so the delegation itself works.
    let ana = w.person(&a, "tutor").await;
    w.certificate(&a, ana).await;
    assert_eq!(acting(ana).await, (200, J::Null));
    w.db.drop_db().await;
}

/// The certificate is between the staff: the person reads their own record without it, and gets no file.
#[tokio::test]
async fn the_person_does_not_see_the_certificate_staff_hold() {
    let Some(w) = world().await else { return };
    let a = w.bare("key-a").await;
    let ana = w.person(&a, "tutor").await;
    w.certificate(&a, ana).await;
    let her = ActorId(Uuid::new_v4());
    w.db.bootstrap_member(a.tenant, her, a.net, "tutor", &[])
        .await;
    w.db.exec(&format!(
        "UPDATE individuals SET actor_id = '{}' WHERE id = '{ana}'",
        her.0
    ))
    .await;
    let as_her = Agency {
        token: w.s.auth.issue(a.tenant, her, 3600).unwrap(),
        admin: RequestCtx::user(a.tenant, her),
        ..a
    };
    let record = format!("/v1/records/individual/{ana}");
    let file = format!("/v1/files/individual/{ana}/training_certificate");
    let (st, j) = w.call(&a, "GET", &record).await;
    assert_eq!(st, 200, "{j}");
    assert!(!j["training_certificate"].is_null(), "{j}");
    assert_eq!(w.call(&a, "GET", &file).await.0, 200);
    let (st, j) = w.call(&as_her, "GET", &record).await;
    assert_eq!((st, &j["first_name"]), (200, &json!("Ana")), "{j}");
    assert!(
        j["training_certificate"].is_null(),
        "THE PERSON SEES THE CERTIFICATE STAFF HOLD: {j}"
    );
    let (st, _) = w.call(&as_her, "GET", &file).await;
    assert_eq!(st, 404, "THE PERSON GETS THE FILE STAFF HOLD");
    w.db.drop_db().await;
}

/// The date is written by the two routes only, never by a generic edge.
#[tokio::test]
async fn no_generic_edge_records_a_training() {
    let Some(w) = world().await else { return };
    let a = w.bare("key-a").await;
    let ana = w.person(&a, "tutor").await;
    let path = format!("/v1/records/individual/{ana}");
    for (method, path, body) in [
        (
            "PATCH",
            path.clone(),
            json!({ "trained_on": "2026-11-02", "version": 1 }),
        ),
        (
            "POST",
            format!("/v1/records/individual/{ana}/training_done"),
            json!({ "trained_on": "2026-11-02" }),
        ),
        (
            "POST",
            format!("/v1/commands/individuals/{ana}/training_done"),
            json!({ "trained_on": "2026-11-02" }),
        ),
    ] {
        let req = Request::builder()
            .method(method)
            .uri(&path)
            .header("content-type", "application/json")
            .header("authorization", format!("Bearer {}", a.token));
        let (st, j) = w
            .http(req.body(Body::from(body.to_string())).unwrap())
            .await;
        assert!((400..500).contains(&st), "{method} {path}: {st} {j}");
    }
    let done = "individuals WHERE trained_on IS NOT NULL";
    assert_eq!(w.count(done).await, 0, "A GENERIC EDGE RECORDED A TRAINING");
    w.db.drop_db().await;
}
