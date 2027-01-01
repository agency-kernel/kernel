//! What an admin does about a connection's health over HTTP (ADR 037 decision 3): test it and clear its failure. The
//! provider is asked with the tenant's own key and nothing else, for a tenant-wide admin only, and its answer counts
//! only for the connection that was tested. The delivery log is tested with the messages that were not sent
//! (`tests/failed_messages.rs`).
#![cfg(feature = "testkit")]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::Request;
use base64::Engine;
use http_body_util::BodyExt;
use kernel::connections::{Connection, ConnectionTester, Outcome, ProviderDecl};
use kernel::secrets::Keyring;
use kernel::testkit::TestDb;
use kernel::{Kernel, SystemClock};
use kernel_api::connections::{TemplateNames, Tested, Trial};
use kernel_api::secrets::OpenedSecrets;
use kernel_api::{ActorId, Clock, Reason, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tokio::sync::Notify;
use tower::ServiceExt;

const PATH: &str = "/v1/settings/connections";
const KEY: &str = adapter_crm::simulator::KEY.0;

/// The test of `crm-simulator` as this file wants it: it notes the key it got and answers as told, at once or when let.
#[derive(Default)]
struct Script {
    keys: Mutex<Vec<String>>,
    fails: Mutex<Option<&'static str>>,
    waits: Mutex<bool>,
    asked: Notify,
    go: Notify,
}

struct Scripted(Arc<Script>);

impl ConnectionTester for Scripted {
    fn provider(&self) -> &'static str {
        adapter_crm::simulator::ID
    }

    fn test<'a>(
        &'a self,
        _: &'a Connection,
        secrets: &'a OpenedSecrets,
        _: Option<&'a Trial>,
    ) -> Tested<'a> {
        Box::pin(async move {
            let key = secrets.get(KEY).unwrap().expose().to_string();
            self.0.keys.lock().unwrap().push(key);
            let waits = *self.0.waits.lock().unwrap();
            if waits {
                self.0.asked.notify_one();
                self.0.go.notified().await;
            }
            match *self.0.fails.lock().unwrap() {
                Some(code) => Outcome::Failed(Reason::new(code)),
                None => Outcome::Succeeded,
            }
        })
    }
}

fn providers() -> Vec<ProviderDecl> {
    vec![
        adapter_ai::simulator::DECLARATION,
        ProviderDecl {
            templates: Some(TemplateNames {
                key: "email.provider_templates",
                numbered: true,
            }),
            ..adapter_crm::simulator::DECLARATION
        },
        ProviderDecl {
            kind: "video",
            id: "video-test",
            settings: &[],
            secrets: &[],
            hosts: &[],
            templates: None,
        },
    ]
}

struct W {
    db: TestDb,
    s: Shared,
    script: Arc<Script>,
}

struct Agency {
    tenant: TenantId,
    admin: String,
    site_admin: String,
    tutor: String,
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let man = manifest::tutoring();
    let key = base64::engine::general_purpose::STANDARD.encode([7u8; 32]);
    let script = Arc::new(Script::default());
    let kernel = db
        .kernel(clock.clone())
        .with_manifest(man)
        .with_secrets(Keyring::parse(&format!("k1:{key}")).unwrap())
        .with_providers(providers())
        .and_then(|k| {
            k.with_testers(vec![
                Arc::new(adapter_ai::simulator::Simulator),
                Arc::new(Scripted(script.clone())),
            ])
        })
        .unwrap();
    let s = Arc::new(AppState {
        kernel: Arc::new(kernel),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    Some(W { db, s, script })
}

async fn call(s: &Shared, tok: &str, method: &str, path: &str, body: J) -> (u16, J) {
    let req = Request::builder()
        .method(method)
        .uri(path)
        .header("authorization", format!("Bearer {tok}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let resp = app(s.clone()).oneshot(req).await.unwrap();
    let st = resp.status().as_u16();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
}

fn said((st, j): (u16, J)) -> (u16, String) {
    (st, j["code"].as_str().unwrap_or_default().to_string())
}

impl W {
    async fn agency(&self) -> Agency {
        let tenant = TenantId(Uuid::new_v4());
        self.db.add_tenant(tenant, true).await;
        let (net, site) = (Uuid::new_v4(), Uuid::new_v4());
        self.db
            .add_org(tenant, &[(net, None), (site, Some(net))])
            .await;
        let mut tokens = vec![];
        for (role, manages) in [
            ("coordinator", vec![net]),
            ("coordinator", vec![site]),
            ("tutor", vec![]),
        ] {
            let who = ActorId(Uuid::new_v4());
            if role == "coordinator" {
                // The admin role (`admin.roles`) is the manager: each admin holds it beside the coordinator role.
                self.db.bootstrap_admin(tenant, who, net, &manages).await;
            } else {
                self.db
                    .bootstrap_member(tenant, who, net, role, &manages)
                    .await;
            }
            tokens.push(self.s.auth.issue(tenant, who, 3600).unwrap());
        }
        let [admin, site_admin, tutor] = tokens.try_into().unwrap();
        Agency {
            tenant,
            admin,
            site_admin,
            tutor,
        }
    }

    async fn post(&self, tok: &str, kind: &str, act: &str) -> (u16, J) {
        call(
            &self.s,
            tok,
            "POST",
            &format!("{PATH}/{kind}/{act}"),
            json!({}),
        )
        .await
    }

    async fn put(&self, a: &Agency, kind: &str, body: J) {
        let (st, j) = call(&self.s, &a.admin, "PUT", &format!("{PATH}/{kind}"), body).await;
        assert_eq!(st, 200, "{j}");
    }

    async fn key(&self, a: &Agency, name: &str, value: &str) {
        let path = format!("/v1/settings/secrets/{name}");
        let (st, j) = call(&self.s, &a.admin, "PUT", &path, json!({ "value": value })).await;
        assert_eq!(st, 200, "{j}");
    }

    async fn no_key(&self, a: &Agency, name: &str) {
        let path = format!("/v1/settings/secrets/{name}");
        let (st, j) = call(&self.s, &a.admin, "DELETE", &path, J::Null).await;
        assert_eq!(st, 204, "{j}");
    }

    /// An agency with the scripted CRM chosen and its key entered.
    async fn with_crm(&self, key: &str) -> Agency {
        let a = self.agency().await;
        self.put(&a, "crm", json!({ "provider": "crm-simulator" }))
            .await;
        self.key(&a, KEY, key).await;
        a
    }

    /// The state and the failure the settings readers see.
    async fn shown(&self, a: &Agency, kind: &str) -> (String, J) {
        let (st, j) = call(&self.s, &a.admin, "GET", PATH, J::Null).await;
        assert_eq!(st, 200, "{j}");
        let all = j["items"].as_array().unwrap();
        let c = all.iter().find(|c| c["kind"] == kind).unwrap();
        let state = c["state"].as_str().unwrap_or_default().to_string();
        (state, c["last_failure"].clone())
    }

    /// The words of the last failure, by language.
    async fn failure_words(&self, a: &Agency, kind: &str) -> J {
        let (_, j) = call(&self.s, &a.admin, "GET", PATH, J::Null).await;
        let all = j["items"].as_array().unwrap();
        let c = all.iter().find(|c| c["kind"] == kind).unwrap();
        c["last_failure_words"].clone()
    }

    fn fails(&self, code: Option<&'static str>) {
        *self.script.fails.lock().unwrap() = code;
    }

    fn asked(&self) -> Vec<String> {
        self.script.keys.lock().unwrap().clone()
    }
}

fn at(state: &str, failure: J) -> (String, J) {
    (state.to_string(), failure)
}

/// With the simulators a deployment offers: a key the provider refuses, then one it accepts.
#[tokio::test]
async fn a_connection_turns_on_when_the_provider_accepts_its_key() {
    let Some(w) = world().await else { return };
    let a = w.agency().await;
    let test = async || w.post(&a.admin, "ai", "test").await;
    assert_eq!(said(test().await), (409, "connection.none_chosen".into()));
    w.put(&a, "ai", json!({ "provider": "ai-simulator" })).await;
    assert_eq!(
        said(test().await),
        (409, "connection.missing_secret".into()),
        "A CONNECTION WITHOUT ITS KEY WAS TESTED"
    );
    let name = adapter_ai::simulator::KEY.0;
    w.key(&a, name, adapter_ai::simulator::REFUSED_KEY).await;
    let (st, j) = test().await;
    assert_eq!(
        (st, &j["failure"], &j["connection"]["state"]),
        (200, &json!("connection.key_refused"), &json!("testing")),
        "{j}"
    );
    w.key(&a, name, "a-good-key").await;
    let (st, j) = test().await;
    assert_eq!((st, &j["failure"]), (200, &J::Null), "{j}");
    assert_eq!(
        j["connection"]["state"], "on",
        "A SUCCESSFUL TEST DID NOT TURN THE CONNECTION ON"
    );
    assert!(!j.to_string().contains("a-good-key"), "THE KEY CAME BACK");
    assert_eq!(w.shown(&a, "ai").await, at("on", J::Null));
    w.db.drop_db().await;
}

#[tokio::test]
async fn only_a_tenant_wide_admin_asks_the_provider_and_only_when_it_can_answer() {
    let Some(w) = world().await else { return };
    let a = w.with_crm("key-a").await;
    for act in ["test", "clear-failure"] {
        assert_eq!(
            said(w.post(&a.tutor, "crm", act).await),
            (403, "access.forbidden".into()),
            "A TUTOR PASSED THE DOOR OF A CONNECTION'S HEALTH: {act}"
        );
        assert_eq!(
            said(w.post(&a.site_admin, "crm", act).await),
            (403, "access.not_admin".into()),
            "ONE SITE'S ADMIN ACTED ON THE AGENCY'S CONNECTION: {act}"
        );
        assert_eq!(
            said(w.post(&a.admin, "fax", act).await),
            (422, "connection.unknown_kind".into())
        );
    }
    w.put(&a, "video", json!({ "provider": "video-test" }))
        .await;
    assert_eq!(
        said(w.post(&a.admin, "video", "test").await),
        (409, "connection.no_test".into())
    );
    w.put(
        &a,
        "crm",
        json!({ "provider": "crm-simulator", "off": true }),
    )
    .await;
    assert_eq!(
        said(w.post(&a.admin, "crm", "test").await),
        (409, "connection.switched_off".into()),
        "AN OFF CONNECTION WAS TESTED"
    );
    assert_eq!(w.asked(), Vec::<String>::new(), "the provider was asked");
    w.db.drop_db().await;
}

#[tokio::test]
async fn a_test_uses_the_agencys_own_key_and_a_failure_shows_until_it_is_cleared() {
    let Some(w) = world().await else { return };
    let a = w.with_crm("key-a").await;
    let b = w.with_crm("key-b").await;
    for x in [&a, &b] {
        assert_eq!(w.post(&x.admin, "crm", "test").await.0, 200);
    }
    assert_eq!(
        w.asked(),
        ["key-a", "key-b"],
        "A TEST USED ANOTHER AGENCY'S KEY"
    );
    w.fails(Some("connection.no_answer"));
    for x in [&a, &b] {
        assert_eq!(w.post(&x.admin, "crm", "test").await.0, 200);
    }
    let failing = at("failing", json!("connection.no_answer"));
    assert_eq!(w.shown(&a, "crm").await, failing);
    // Cleared: the failure goes, the state stays, and the change row says what was cleared.
    let (st, j) = w.post(&a.admin, "crm", "clear-failure").await;
    assert_eq!((st, &j["last_failure"]), (200, &J::Null), "{j}");
    assert_eq!(
        w.shown(&a, "crm").await,
        at("failing", J::Null),
        "CLEARING A FAILURE LEFT IT, OR CHANGED THE STATE"
    );
    assert_eq!(
        w.shown(&b, "crm").await,
        failing,
        "another agency's failure"
    );
    // Nothing left to clear: nothing is written.
    assert_eq!(w.post(&a.admin, "crm", "clear-failure").await.0, 200);
    let cleared = |t: TenantId| {
        format!(
            "SELECT count(*) FROM trail WHERE tenant_id = '{}' AND action = 'connections.clear_failure' \
             AND inputs->>'failure' = 'connection.no_answer'",
            t.0
        )
    };
    assert_eq!(w.db.scalar(&cleared(a.tenant)).await, 1);
    assert_eq!(w.db.scalar(&cleared(b.tenant)).await, 0);
    w.fails(None);
    assert_eq!(w.post(&a.admin, "crm", "test").await.0, 200);
    assert_eq!(w.shown(&a, "crm").await, at("on", J::Null));
    w.db.drop_db().await;
}

/// What a provider has no template for is in every answer that shows its connection. No message goes to a CRM: none.
#[tokio::test]
async fn every_answer_says_which_templates_are_missing() {
    let Some(w) = world().await else { return };
    let a = w.with_crm("key-a").await;
    let want =
        json!([{ "provider": "crm-simulator", "key": "email.provider_templates", "missing": [] }]);
    let (_, all) = call(&w.s, &a.admin, "GET", PATH, J::Null).await;
    let all = all["items"].as_array().unwrap();
    let crm = all.iter().find(|c| c["kind"] == "crm").unwrap();
    assert_eq!(crm["templates"], want, "THE LIST SAYS NOTHING OF TEMPLATES");
    let body = json!({ "provider": "crm-simulator" });
    let (_, put) = call(&w.s, &a.admin, "PUT", &format!("{PATH}/crm"), body).await;
    assert_eq!(put["templates"], want, "A CHANGE SAYS NOTHING OF TEMPLATES");
    let (_, tested) = w.post(&a.admin, "crm", "test").await;
    let tested = &tested["connection"]["templates"];
    assert_eq!(tested, &want, "A TEST SAYS NOTHING OF TEMPLATES");
    let (_, cleared) = w.post(&a.admin, "crm", "clear-failure").await;
    let cleared = &cleared["templates"];
    assert_eq!(
        cleared, &want,
        "A CLEARED FAILURE SAYS NOTHING OF TEMPLATES"
    );
    w.db.drop_db().await;
}

/// The provider is asked outside any transaction, so an admin can change the connection meanwhile: a new key, no key,
/// or `off`. What the provider then says is about a connection that is no more.
#[tokio::test]
async fn an_answer_about_a_changed_connection_counts_for_nothing() {
    let Some(w) = world().await else { return };
    let a = w.with_crm("old-key").await;
    *w.script.waits.lock().unwrap() = true;
    for (what, state) in [
        ("new key", "testing"),
        ("key deleted", "testing"),
        ("off", "off"),
    ] {
        let (s, tok) = (w.s.clone(), a.admin.clone());
        let path = format!("{PATH}/crm/test");
        let run = tokio::spawn(async move { call(&s, &tok, "POST", &path, json!({})).await });
        w.script.asked.notified().await;
        let change = async {
            match what {
                "new key" => w.key(&a, KEY, "new-key").await,
                "key deleted" => w.no_key(&a, KEY).await,
                _ => {
                    let off = json!({ "provider": "crm-simulator", "off": true });
                    w.put(&a, "crm", off).await;
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(20), change)
            .await
            .expect("A TEST HELD THE CONNECTION WHILE THE PROVIDER ANSWERED");
        w.script.go.notify_one();
        assert_eq!(
            said(run.await.unwrap()),
            (409, "connection.changed".into()),
            "A TEST OF A CHANGED CONNECTION WAS ANSWERED AS IF IT COUNTED: {what}"
        );
        assert_eq!(w.shown(&a, "crm").await, at(state, J::Null));
        if what == "key deleted" {
            w.key(&a, KEY, "again").await;
        }
    }
    w.db.drop_db().await;
}

/// A connection that worked is not shown `on` once its key is deleted.
#[tokio::test]
async fn a_connection_without_its_key_is_not_on() {
    let Some(w) = world().await else { return };
    let a = w.with_crm("key-a").await;
    assert_eq!(w.post(&a.admin, "crm", "test").await.0, 200);
    assert_eq!(w.shown(&a, "crm").await, at("on", J::Null));
    w.no_key(&a, KEY).await;
    assert_eq!(
        w.shown(&a, "crm").await,
        at("testing", J::Null),
        "A CONNECTION WHOSE KEY WAS DELETED STAYED ON"
    );
    assert_eq!(
        said(w.post(&a.admin, "crm", "test").await),
        (409, "connection.missing_secret".into())
    );
    w.db.drop_db().await;
}

#[tokio::test]
async fn a_test_of_an_undeclared_provider_stops_start_up() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let start = |testers: Vec<Arc<dyn ConnectionTester>>| -> Result<Kernel, _> {
        db.kernel(Arc::new(SystemClock))
            .with_manifest(manifest::tutoring())
            .with_providers(vec![adapter_ai::simulator::DECLARATION])
            .and_then(|k| k.with_testers(testers))
    };
    let ai = || -> Arc<dyn ConnectionTester> { Arc::new(adapter_ai::simulator::Simulator) };
    assert!(start(vec![ai()]).is_ok());
    assert!(
        start(vec![Arc::new(Scripted(Default::default()))]).is_err(),
        "A TEST OF AN UNDECLARED PROVIDER WAS TAKEN"
    );
    assert!(start(vec![ai(), ai()]).is_err());
    db.drop_db().await;
}

#[tokio::test]
async fn a_failure_is_told_in_words_of_each_language() {
    let Some(w) = world().await else { return };
    let a = w.with_crm("key-1").await;
    assert_eq!(w.failure_words(&a, "crm").await, J::Null);
    w.fails(Some("connection.key_refused"));
    let (st, j) = w.post(&a.admin, "crm", "test").await;
    assert_eq!(st, 200, "{j}");
    let said = &j["failure_words"];
    let (en, fr) = (said["en"].as_str(), said["fr"].as_str());
    assert!(
        en.is_some_and(|t| t.contains(' ')) && fr.is_some() && en != fr,
        "A FAILURE TOLD AS A CODE: {j}"
    );
    assert_eq!(&w.failure_words(&a, "crm").await, said);
    w.db.drop_db().await;
}
