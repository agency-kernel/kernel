//! The test of an email or SMS connection (ADR 037 decision 3), on the real kernel with the simulated providers: it is
//! how such a connection becomes `on`, and its one message goes to a test recipient of the agency, never to a person
//! of its records.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::email::{self, SENDER_ADDRESS, SENDER_NAME};
use adapter_channels::sms;
use adapter_channels::trial::TestSend;
use base64::Engine;
use kernel::connections::{ConnectionPut, ConnectionTest};
use kernel::secrets::{Keyring, SecretValue};
use kernel::testkit::TestDb;
use kernel::{Kernel, SystemClock};
use kernel_api::connections::SettingValue;
use kernel_api::messaging::Environment;
use kernel_api::{ActorId, PortResult, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};

const TO: &str = "messaging.test_recipients";

struct W {
    db: TestDb,
    k: Kernel,
    mail: email::simulator::Simulator,
    phone: sms::simulator::Simulator,
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let key = base64::engine::general_purpose::STANDARD.encode([7u8; 32]);
    let mail = email::simulator::Simulator::default();
    let phone = sms::simulator::Simulator::default();
    let k = db
        .kernel(Arc::new(SystemClock))
        .with_manifest(manifest::tutoring())
        .with_secrets(Keyring::parse(&format!("k1:{key}")).unwrap())
        .with_providers(vec![
            email::simulator::DECLARATION,
            sms::simulator::DECLARATION,
        ])
        .and_then(|k| {
            k.with_testers(vec![
                Arc::new(TestSend::new(mail.clone())),
                Arc::new(TestSend::new(phone.clone())),
            ])
        })
        .unwrap();
    Some(W { db, k, mail, phone })
}

impl W {
    /// A production agency whose email and SMS connections are new.
    async fn agency(&self, language: &str) -> RequestCtx {
        let tenant = TenantId(Uuid::new_v4());
        self.db.add_tenant(tenant, false).await;
        let net = Uuid::new_v4();
        self.db
            .add_org_named(tenant, &[(net, None, "Network")])
            .await;
        let who = ActorId(Uuid::new_v4());
        // The admin role (`admin.roles`) is the manager: the agency's admin holds it beside the coordinator role.
        self.db.bootstrap_admin(tenant, who, net, &[net]).await;
        let a = RequestCtx::user(tenant, who);
        self.set(&a, "tenant.default_language", json!(language))
            .await;
        let sender = [
            (SENDER_NAME, "Agence Test"),
            (SENDER_ADDRESS, "hello@agency.example.test"),
        ];
        let sender = sender.map(|(k, v)| (k.to_string(), SettingValue::Text(v.to_string())));
        let mail = email::simulator::DECLARATION;
        let phone = sms::simulator::DECLARATION;
        for (d, settings) in [(mail, sender.into()), (phone, Default::default())] {
            let put = ConnectionPut {
                provider: d.id.into(),
                settings,
                off: None,
            };
            self.k.put_connection(&a, d.kind, put).await.unwrap();
            let key = SecretValue::new(tenant.0.to_string());
            self.k.set_secret(&a, d.secrets[0], key).await.unwrap();
        }
        a
    }

    async fn set(&self, a: &RequestCtx, key: &str, value: J) {
        self.k.set_tenant_setting(a, key, value).await.unwrap();
    }

    async fn test(&self, a: &RequestCtx, kind: &str) -> PortResult<ConnectionTest> {
        self.k.test_connection(a, kind).await
    }

    fn sent(&self, a: &RequestCtx) -> usize {
        let key = a.tenant.0.to_string();
        self.mail.messages(&key).len() + self.phone.messages(&key).len()
    }
}

#[tokio::test]
async fn an_email_or_sms_connection_is_on_once_its_test_recipient_got_a_message() {
    let Some(w) = world().await else { return };
    let a = w.agency("fr").await;
    let b = w.agency("en").await;
    let to = json!(["ana@example.test", "+33639980012"]);
    w.set(&a, TO, to.clone()).await;
    w.set(&b, TO, to).await;
    for (who, kind) in [(&a, "email"), (&a, "sms"), (&b, "email")] {
        let t = w.test(who, kind).await.unwrap();
        assert_eq!(t.failure, None);
        assert_eq!(
            t.connection.state,
            Some("on"),
            "A CONNECTION THAT PASSED ITS TEST STAYED IN TESTING"
        );
    }
    let mail = |c: &RequestCtx| w.mail.messages(&c.tenant.0.to_string()).remove(0);
    let (fr, en) = (mail(&a), mail(&b));
    assert_eq!(fr.to, "ana@example.test");
    assert!(!fr.text.is_empty() && !en.text.is_empty());
    assert_ne!(fr.text, en.text, "A TEST NOT IN THE AGENCY'S LANGUAGE");
    assert_eq!(w.phone.messages(&a.tenant.0.to_string())[0].text, fr.text);
    w.db.drop_db().await;
}

#[tokio::test]
async fn a_test_without_a_recipient_or_outside_production_sends_nothing() {
    let Some(w) = world().await else { return };
    let a = w.agency("en").await;
    // The code of a refusal; a test that was made says so, so the messages below are read.
    let code = |r: PortResult<ConnectionTest>| match r {
        Err(e) => e.reason().code.clone(),
        Ok(t) => format!("tested: {:?}", t.failure),
    };
    assert_eq!(
        code(w.test(&a, "email").await),
        "connection.no_test_recipient",
        "A TEST WITHOUT A RECIPIENT ASKED THE PROVIDER"
    );
    w.set(&a, TO, json!(["ana@example.test"])).await;
    for env in [Environment::Test, Environment::Staging] {
        w.db.set_environment(a.tenant, env).await;
        assert_eq!(
            code(w.test(&a, "email").await),
            "messaging.live_outside_production",
            "A TEST AGENCY SENT A REAL MESSAGE"
        );
    }
    // No test recipient has a phone.
    w.db.set_environment(a.tenant, Environment::Production)
        .await;
    let t = w.test(&a, "sms").await.unwrap();
    assert_eq!(t.failure.as_deref(), Some("connection.no_test_recipient"));
    assert_eq!(t.connection.state, Some("testing"));
    assert_eq!(w.sent(&a), 0);
    w.db.drop_db().await;
}
