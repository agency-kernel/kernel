//! SMS from the outbox to an agency's provider, and email (c-sms-twilio, c-email-smtp), on the real kernel and
//! dispatcher with the simulated providers. The gates' own rules are tested in `crates/adapter-channels`.
#![cfg(feature = "testkit")]

use std::sync::Arc;
use std::time::Duration;

use adapter_channels::email::{self, EmailGate, SENDER_ADDRESS, SENDER_NAME};
use adapter_channels::sms::simulator::{self, KEY, Simulator};
use adapter_channels::sms::{Failure, Gate};
use adapter_channels::wording::Texts;
use adapter_channels::{CaptureChannels, conformance};
use base64::Engine;
use kernel::connections::{ConnectionPut, ProviderDecl};
use kernel::secrets::{Keyring, SecretValue};
use kernel::testkit::{ContactPoint, TestDb};
use kernel::{Dispatcher, Kernel, SystemClock};
use kernel_api::Channels;
use kernel_api::connections::SettingValue;
use kernel_api::messaging::Environment;
use kernel_api::targets::Targets;
use kernel_api::{
    ActorId, Cause, DeliveryIntent, RecordId, Records, RequestCtx, TenantId, Uuid, Write,
};
use manifest::VarType;
use serde_json::json;
use server::{AppState, DevAuth, PackTexts};

const DECLARED: ProviderDecl = simulator::DECLARATION;

struct W {
    db: TestDb,
    k: Arc<Kernel>,
    sms: Simulator,
    email: email::simulator::Simulator,
    mail: EmailGate<Arc<Kernel>>,
    clock: Arc<testkit::ControlledClock>,
    out: Dispatcher,
}

fn kernel(db: &TestDb, clock: Arc<testkit::ControlledClock>) -> Kernel {
    let key = base64::engine::general_purpose::STANDARD.encode([7u8; 32]);
    db.kernel(clock)
        .with_manifest(manifest::tutoring())
        .with_providers(vec![DECLARED, email::simulator::DECLARATION])
        .unwrap()
        .with_secrets(Keyring::parse(&format!("k1:{key}")).unwrap())
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let k = Arc::new(kernel(&db, clock.clone()));
    let sms = Simulator::default();
    let texts = || Box::new(PackTexts(manifest::tutoring()));
    let gate = Gate::new(k.clone(), texts(), vec![Box::new(sms.clone())]);
    let email = email::simulator::shared();
    let man = manifest::tutoring();
    // The email channel as the server wires it.
    let state = AppState {
        kernel: k.clone(),
        channels: Arc::new(CaptureChannels::new()),
        clock: clock.clone(),
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock: clock.clone(),
    };
    let mail = state.email();
    let out = Dispatcher::new(k.clone(), Arc::new(CaptureChannels::new()))
        .unwrap()
        .with_adapter("sms", Arc::new(gate));
    Some(W {
        db,
        k,
        sms,
        email,
        mail,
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
            self.connect(&admin, "sms", put, KEY.0, key).await;
        }
        admin
    }

    async fn connect(&self, a: &RequestCtx, kind: &str, put: ConnectionPut, name: &str, key: &str) {
        self.k.put_connection(a, kind, put).await.unwrap();
        let secret = SecretValue::new(key);
        self.k.set_secret(a, name, secret).await.unwrap();
        let t = a.tenant.0;
        self.db
            .exec(&format!(
                "UPDATE tenant_connections SET state = 'on' WHERE tenant_id = '{t}'"
            ))
            .await;
    }

    /// An agency whose simulated email provider has `key`, and whose messages are from `name`.
    async fn mailing(&self, key: &str, name: &str, address: &str) -> RequestCtx {
        let a = self.agency(None).await;
        let settings = [(SENDER_NAME, name), (SENDER_ADDRESS, address)];
        let text = |(k, v): (&str, &str)| (k.to_string(), SettingValue::Text(v.to_string()));
        let put = ConnectionPut {
            provider: email::simulator::ID.into(),
            settings: settings.map(text).into(),
            off: None,
        };
        self.connect(&a, "email", put, email::simulator::KEY.0, key)
            .await;
        a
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

/// A longer text costs more, so the platform's number holds whatever the agency saved before it was lowered.
#[tokio::test]
async fn an_agencys_sms_is_never_longer_than_the_platforms() {
    let Some(w) = world().await else { return };
    let a = w.agency(Some("key-a")).await;
    let longer = json!(300);
    w.k.set_tenant_setting(&a, "sms.text_max", longer)
        .await
        .unwrap();
    let mut m = conformance::sample(Environment::Production, "k1");
    m.address = Some("+33639980012".into());
    m.template = "message.report.write_now".into();
    m.params["title"] = "x".repeat(100).into();
    let gate = |k: Arc<Kernel>| {
        let texts = Box::new(PackTexts(manifest::tutoring()));
        Gate::new(k, texts, vec![Box::new(w.sms.clone())])
    };
    let low = kernel(&w.db, w.clock.clone()).with_platform_setting("sms.text_max", json!(70));
    let r = gate(Arc::new(low.unwrap())).send(&a, &m).await;
    let code = r.map_err(|e| e.reason().code);
    assert_eq!(
        code.err().as_deref(),
        Some("sms.text_too_long"),
        "AN AGENCY RAISED THE LENGTH THE PLATFORM PAYS FOR"
    );
    gate(w.k.clone()).send(&a, &m).await.unwrap();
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

/// No step of the pack sends email yet, so the gate is asked directly.
#[tokio::test]
async fn each_agency_writes_from_its_own_sender() {
    let Some(w) = world().await else { return };
    let agencies = [
        ("key-a", "Agence A", "a@agency.example.test"),
        ("key-b", "Agence B", "b@agency.example.test"),
    ];
    let mut m = conformance::sample(Environment::Production, "k1");
    m.address = Some("ana@example.test".into());
    m.template = "message.report.write_now".into();
    m.params["title"] = "Maths <1>".into();
    m.locale = Some("fr".into());
    for (key, name, address) in agencies {
        let a = w.mailing(key, name, address).await;
        w.mail.send(&a, &m).await.unwrap();
    }
    for (key, name, address) in agencies {
        let sent = w.email.messages(key);
        let who: Vec<_> = sent.iter().map(|m| m.from.clone()).collect();
        let want = vec![(name.to_string(), address.to_string())];
        assert_eq!(who, want, "A MESSAGE LEFT FROM ANOTHER AGENCY");
        assert_eq!(sent[0].subject, format!("Un message de {name}"));
        assert!(sent[0].text.contains("Maths <1>") && sent[0].html.contains("Maths &lt;1&gt;"));
    }
    let r = w.mail.send(&w.agency(None).await, &m).await;
    assert_eq!(r.unwrap_err().reason().code, "email.not_connected");
}

/// Two agencies' emails, each in the look it published; an agency that chose nothing sends the text alone.
#[tokio::test]
async fn each_agencys_emails_have_its_own_look() {
    let Some(w) = world().await else { return };
    let png = |n: u8| [b"\x89PNG\r\n\x1a\n".as_slice(), &[n]].concat();
    let mut m = conformance::sample(Environment::Production, "k1");
    m.address = Some("ana@example.test".into());
    m.template = "message.report.write_now".into();
    m.params["title"] = "Maths".into();
    m.locale = Some("fr".into());
    let mut agencies = vec![];
    for (key, name, colour, n) in [
        ("look-a", "Agence A", "#0f5e5a", 1),
        ("look-b", "Agence B", "#9c3a1a", 2),
    ] {
        let a = w.mailing(key, name, "a@agency.example.test").await;
        m.idempotency_key = format!("k1-{n}");
        w.mail.send(&a, &m).await.unwrap();
        let sha = w.k.put_picture(&a, png(n)).await.unwrap().sha256;
        for (setting, value) in [
            (
                "brand.palette",
                json!({ "set": { "ref.color.primary.600": colour } }),
            ),
            (
                "brand.pictures",
                json!({ "logo": { "full": { "light": sha } } }),
            ),
            ("brand.message_footer", json!(format!("{name}, Paris"))),
        ] {
            w.k.set_tenant_setting(&a, setting, value).await.unwrap();
        }
        m.idempotency_key = format!("k2-{n}");
        w.mail.send(&a, &m).await.unwrap();
        m.idempotency_key = format!("k3-{n}");
        // Some mailboxes show no WebP: the name stands there.
        let webp = b"RIFF\0\0\0\0WEBP".to_vec();
        let sha = w.k.put_picture(&a, webp).await.unwrap().sha256;
        let logo = json!({ "logo": { "full": { "light": sha } } });
        w.k.set_tenant_setting(&a, "brand.pictures", logo)
            .await
            .unwrap();
        w.mail.send(&a, &m).await.unwrap();
        agencies.push((key, name, colour, n));
    }
    for (key, name, colour, n) in agencies {
        let sent = w.email.messages(key);
        assert_eq!(sent[0].logo, None, "a look nobody chose");
        assert!(!sent[0].html.contains("<table"), "a look nobody chose");
        let logo = sent[1].logo.as_ref().map(|l| (l.mime, l.bytes.clone()));
        assert_eq!(logo, Some(("image/png", png(n))), "NOT THE AGENCY'S LOGO");
        assert!(
            sent[1].html.contains(&format!("solid {colour};")),
            "NOT THE AGENCY'S COLOUR"
        );
        assert!(
            sent[1].html.contains(&format!("{name}, Paris")),
            "NOT THE AGENCY'S LINE"
        );
        assert_eq!(
            sent[2].logo, None,
            "A WEBP some mailboxes show as a broken picture"
        );
        assert!(sent[2].html.contains(&format!("<strong>{name}</strong>")));
    }
}

/// What an email shows for each thing an agency can choose, one at a time, and that it never waits long for it.
#[tokio::test]
async fn an_email_takes_what_every_mailbox_shows_and_leaves_in_time() {
    let Some(w) = world().await else { return };
    let a = w
        .mailing("one-by-one", "Agence C", "c@agency.example.test")
        .await;
    let mut m = conformance::sample(Environment::Production, "k");
    m.address = Some("ana@example.test".into());
    m.template = "message.report.write_now".into();
    m.params["title"] = "Maths".into();
    m.locale = Some("fr".into());
    let mut n = 0;
    let mut send = async |what: &str| {
        n += 1;
        m.idempotency_key = format!("{what}-{n}");
        let before = w.email.messages("one-by-one");
        w.mail.send(&a, &m).await.unwrap();
        let now = w.email.messages("one-by-one");
        let mut new = now.into_iter().filter(|g| !before.contains(g));
        new.next()
    };
    let mut kept = vec![];
    for bytes in [
        b"\xff\xd8\xff\xe0 light".to_vec(),
        b"\x89PNG\r\n\x1a\n dark".to_vec(),
        b"RIFF\0\0\0\0WEBP".to_vec(),
    ] {
        let p = w.k.put_picture(&a, bytes.clone()).await.unwrap();
        kept.push((p.sha256, bytes));
    }
    let [(light, jpeg), (dark, _), (webp, _)] = &kept[..] else {
        panic!()
    };
    let set = async |key: &str, v| w.k.set_tenant_setting(&a, key, v).await.unwrap();
    let plain = send("plain").await.unwrap();
    assert!(!plain.html.contains("<table"));

    set(
        "brand.pictures",
        json!({ "logo": { "full": { "dark": dark, "light": light }, "mark": { "light": dark } } }),
    )
    .await;
    let logo = send("jpeg")
        .await
        .unwrap()
        .logo
        .expect("NO LOGO for a JPEG");
    assert_eq!(
        (logo.mime, &logo.bytes),
        ("image/jpeg", jpeg),
        "NOT THE LIGHT LOGO"
    );
    set(
        "brand.pictures",
        json!({ "logo": { "full": { "light": webp } } }),
    )
    .await;
    let got = send("webp").await.expect("NO NAME for a WebP");
    assert!(
        got.logo.is_none() && got.html.contains("<strong>Agence C</strong>"),
        "NO NAME for a WebP"
    );
    set(
        "brand.pictures",
        json!({ "logo": { "full": { "dark": dark } } }),
    )
    .await;
    assert!(send("dark").await.is_none(), "A DARK LOGO on a light page");
    set("brand.pictures", json!({})).await;

    // Colours a newer pack's look made unreadable.
    set(
        "brand.palette",
        json!({ "set": { "ref.color.primary.600": "#9c3a1a" } }),
    )
    .await;
    let sql = "UPDATE config_values SET value = '{\"set\":{\"ref.color.primary.600\":\"#ffffff\"}}' WHERE key = 'brand.palette'";
    w.db.exec(sql).await;
    assert!(
        send("faint").await.is_none(),
        "AN UNREADABLE PALETTE in an email"
    );
    set("brand.palette", json!({})).await;

    // The database hangs on the logo: the message leaves without a look.
    set("brand.message_footer", json!("Agence C, Paris")).await;
    set(
        "brand.pictures",
        json!({ "logo": { "full": { "light": light } } }),
    )
    .await;
    let held = w.db.hold("LOCK TABLE files IN ACCESS EXCLUSIVE MODE").await;
    let sent = tokio::time::timeout(Duration::from_secs(8), send("slow")).await;
    assert!(
        sent.expect("A MESSAGE WAITS for a logo").is_none(),
        "leaves as the plain one"
    );
    held.release().await;
    drop(w.db);
}

/// Twilio, SendGrid and SMTP are not on offer yet; what they declare (kinds and secret keys) is what the core pack knows.
#[tokio::test]
async fn the_core_pack_takes_the_declarations_not_yet_on_offer() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let k = db
        .kernel(Arc::new(SystemClock))
        .with_manifest(manifest::tutoring())
        .with_providers(vec![
            DECLARED,
            adapter_sms_twilio::DECLARATION,
            adapter_email_sendgrid::DECLARATION,
            adapter_email_smtp::DECLARATION,
            adapter_email_hubspot::DECLARATION,
        ]);
    assert!(k.is_ok(), "{:?}", k.err());
}
