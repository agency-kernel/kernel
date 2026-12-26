//! SMS from the outbox to an agency's provider (c-sms-twilio), on the real kernel and dispatcher with the simulated
//! provider. The gate's own rules are tested in `crates/adapter-channels/src/sms/tests.rs`.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::sms::simulator::{self, KEY, Simulator};
use adapter_channels::sms::{Failure, Gate};
use adapter_channels::wording::Texts;
use adapter_channels::{CaptureChannels, conformance};
use base64::Engine;
use kernel::connections::{ConnectionPut, ProviderDecl};
use kernel::secrets::{Keyring, SecretValue};
use kernel::testkit::{ContactPoint, TestDb};
use kernel::{Dispatcher, Kernel, SystemClock};
use kernel_api::messaging::Environment;
use kernel_api::targets::Targets;
use kernel_api::{
    ActorId, Cause, DeliveryIntent, RecordId, Records, RequestCtx, TenantId, Uuid, Write,
};
use manifest::VarType;
use serde_json::json;
use server::PackTexts;

const DECLARED: ProviderDecl = simulator::DECLARATION;

struct W {
    db: TestDb,
    k: Arc<Kernel>,
    sms: Simulator,
    clock: Arc<testkit::ControlledClock>,
    out: Dispatcher,
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let key = base64::engine::general_purpose::STANDARD.encode([7u8; 32]);
    let k = Arc::new(
        db.kernel(clock.clone())
            .with_manifest(manifest::tutoring())
            .with_providers(vec![DECLARED])
            .unwrap()
            .with_secrets(Keyring::parse(&format!("k1:{key}")).unwrap()),
    );
    let sms = Simulator::default();
    let gate = Gate::new(
        k.clone(),
        Box::new(PackTexts(manifest::tutoring())),
        vec![Box::new(sms.clone())],
    );
    let out = Dispatcher::new(k.clone(), Arc::new(CaptureChannels::new()))
        .unwrap()
        .with_adapter("sms", Arc::new(gate));
    Some(W {
        db,
        k,
        sms,
        clock,
        out,
    })
}

impl W {
    /// A production agency, at noon, whose simulated provider has `key`.
    async fn agency(&self, key: Option<&str>) -> RequestCtx {
        let tenant = TenantId(Uuid::new_v4());
        self.db.add_tenant(tenant, false).await;
        self.clock
            .set(tenant, "2027-03-01T12:00:00Z".parse().unwrap());
        let net = Uuid::new_v4();
        self.db
            .add_org_named(tenant, &[(net, None, "Network")])
            .await;
        let who = ActorId(Uuid::new_v4());
        self.db
            .bootstrap_member(tenant, who, net, "coordinator", &[net])
            .await;
        let admin = RequestCtx::user(tenant, who);
        if let Some(key) = key {
            let put = ConnectionPut {
                provider: simulator::ID.into(),
                settings: Default::default(),
                off: None,
            };
            self.k.put_connection(&admin, "sms", put).await.unwrap();
            let secret = SecretValue::new(key);
            self.k.set_secret(&admin, KEY.0, secret).await.unwrap();
            let t = tenant.0;
            self.db
                .exec(&format!(
                    "UPDATE tenant_connections SET state = 'on' WHERE tenant_id = '{t}'"
                ))
                .await;
        }
        admin
    }

    /// A message for someone with this number waits in the outbox, and is sent now.
    async fn send(&self, a: &RequestCtx, number: &str) -> String {
        let to = Uuid::new_v4();
        let phone = ContactPoint::verified(to, "sms", number, &["session_updates"]);
        self.db.add_contact_point(a.tenant, phone).await;
        let intent = DeliveryIntent {
            flow: "occurrence".into(),
            step: "provider_late.tell_provider".into(),
            recipient: to,
            record: RecordId(Uuid::new_v4()),
            occurrence: "t1".into(),
            params: json!({ "starts_at": "2027-03-01T16:00:00+00:00" }),
            targets: Targets::default(),
        };
        let system = RequestCtx::system(a.tenant, Cause::Timer);
        self.k
            .batch(&system, vec![Write::Deliver(Box::new(intent))])
            .await
            .unwrap();
        self.out.drain(a.tenant).await.unwrap();
        let rows = self.db.deliveries(a.tenant).await;
        rows.last().unwrap().state.clone()
    }
}

#[tokio::test]
async fn each_agency_sends_through_its_own_account() {
    let Some(w) = world().await else { return };
    let a = w.agency(Some("key-a")).await;
    let b = w.agency(Some("key-b")).await;
    assert_eq!(w.send(&a, "06 39 98 00 12").await, "sent");
    assert_eq!(w.send(&b, "+33639980013").await, "sent");
    let to = |key: &str| -> Vec<String> {
        let sent = w.sms.messages(key);
        assert!(
            sent.iter()
                .all(|m| !m.text.is_empty() && !m.text.contains('{'))
        );
        assert!(
            sent.iter().all(|m| !m.text.contains("T16:00")),
            "A TIME IS SHOWN RAW: {}",
            sent[0].text
        );
        sent.into_iter().map(|m| m.to).collect()
    };
    assert_eq!(
        to("key-a"),
        ["+33639980012"],
        "TWO AGENCIES SHARED AN ACCOUNT"
    );
    assert_eq!(to("key-b"), ["+33639980013"]);
}

#[tokio::test]
async fn without_a_connection_or_an_allowed_number_nothing_is_sent() {
    let Some(w) = world().await else { return };
    let a = w.agency(None).await;
    assert_ne!(w.send(&a, "+33639980012").await, "sent");
    let b = w.agency(Some("key-b")).await;
    assert_ne!(w.send(&b, "+33199000012").await, "sent");
    assert!(w.sms.messages("key-b").is_empty());
}

#[tokio::test]
async fn a_lost_answer_is_asked_again_and_the_message_is_sent_once() {
    let Some(w) = world().await else { return };
    let a = w.agency(Some("key-a")).await;
    w.sms.fail_next(Failure::NoAnswer);
    let state = w.send(&a, "+33639980012").await;
    assert_ne!(state, "dead");
    w.clock
        .set(a.tenant, "2027-03-01T13:00:00Z".parse().unwrap());
    w.out.drain(a.tenant).await.unwrap();
    assert_eq!(w.db.deliveries(a.tenant).await[0].state, "sent");
    assert_eq!(w.sms.messages("key-a").len(), 1);
}

/// Every template of the pack, in each of its variants and languages, reads whole: the variant's own words, and dates
/// as people write them.
#[tokio::test]
async fn every_template_of_the_pack_reads_whole() {
    let pack = manifest::tutoring();
    let texts = PackTexts(pack);
    let mut read = 0;
    for (t, v, locale) in pack.messaging.templates.iter().flat_map(|t| {
        let each = t.variants.iter();
        each.flat_map(move |v| ["en", "fr"].map(|l| (t, v, l)))
    }) {
        let mut m = conformance::sample(Environment::Production, "k1");
        m.template = t.key.clone();
        m.variant = v.id.clone();
        m.locale = Some(locale.into());
        let got = texts.template(&m).expect(&v.text);
        let own = pack.label_in(&v.text, Some(locale)).unwrap();
        assert_eq!(got.text, own, "ANOTHER VARIANT'S WORDS");
        let dates = (t.variables.iter()).filter(|(_, ty)| matches!(ty, VarType::Date));
        assert_eq!(
            got.dates.len(),
            dates.count(),
            "A DATE IS SHOWN RAW IN {}",
            t.key
        );
        read += 1;
    }
    assert!(read > 0);
}

/// Twilio is not on offer yet; what it declares (its kind and its secret key) is what the core pack knows.
#[tokio::test]
async fn the_core_pack_takes_twilios_declaration() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let k = db
        .kernel(Arc::new(SystemClock))
        .with_manifest(manifest::tutoring())
        .with_providers(vec![DECLARED, adapter_sms_twilio::DECLARATION]);
    assert!(k.is_ok(), "{:?}", k.err());
}
