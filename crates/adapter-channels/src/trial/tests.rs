//! The test of a provider that sends to people: who gets its one message, and what the agency is told.
use kernel_api::Json;
use kernel_api::connections::{ConnectionState, SettingValue};
use kernel_api::secrets::SecretValue;
use serde_json::json;

use super::*;
use crate::{email, sms};

const TEXT: &str = "This is a test.";

fn trial(settings: &[(&'static str, Json)]) -> Trial {
    Trial {
        key: "t1".into(),
        subject: "Test of\nyour messages".into(),
        text: TEXT.into(),
        settings: settings.iter().cloned().collect(),
    }
}

fn connection(d: ProviderDecl, sender: &str) -> Connection {
    let settings = [
        (email::SENDER_NAME, "Agence Test"),
        (email::SENDER_ADDRESS, sender),
    ];
    let settings = settings.map(|(k, v)| (k.to_string(), SettingValue::Text(v.to_string())));
    Connection {
        kind: d.kind.into(),
        provider: d.id.into(),
        state: ConnectionState::Testing,
        version: 1,
        settings: settings.into(),
    }
}

fn keys(d: ProviderDecl) -> OpenedSecrets {
    OpenedSecrets::new([(d.secrets[0].to_string(), SecretValue::new("key"))])
}

fn failed(code: &str) -> Outcome {
    Outcome::Failed(Reason::new(code))
}

async fn by_sms(sim: &sms::simulator::Simulator, to: Json) -> Outcome {
    let d = sms::simulator::DECLARATION;
    let t = trial(&[
        (RECIPIENTS.0, to),
        ("sms.country_code", json!("33")),
        ("sms.allowed_prefixes", json!(["+336"])),
    ]);
    let (c, k) = (connection(d, ""), keys(d));
    TestSend::new(sim.clone()).test(&c, &k, Some(&t)).await
}

async fn by_email(sim: &email::simulator::Simulator, sender: &str, templates: Json) -> Outcome {
    let d = email::simulator::DECLARATION;
    let to = json!(["+33639980012", "ana@example.test", "ben@example.test"]);
    let t = trial(&[(RECIPIENTS.0, to), ("email.provider_templates", templates)]);
    let (c, k) = (connection(d, sender), keys(d));
    TestSend::new(sim.clone()).test(&c, &k, Some(&t)).await
}

#[tokio::test]
async fn a_test_sends_one_message_to_the_first_recipient_its_channel_reaches() {
    let phone = sms::simulator::Simulator::default();
    let to = json!([
        "ana@example.test",
        "+33199000012",
        "06 39 98 00 12",
        "+33639980013"
    ]);
    assert_eq!(by_sms(&phone, to).await, Outcome::Succeeded);
    let got = phone.messages("key");
    assert_eq!(got.len(), 1, "A TEST SENT MORE THAN ONE MESSAGE");
    assert_eq!(
        (got[0].to.as_str(), got[0].text.as_str()),
        ("+33639980012", TEXT)
    );

    let mail = email::simulator::Simulator::default();
    let named = json!(["message.sample=42"]);
    let sender = "hello@agency.example.test";
    assert_eq!(by_email(&mail, sender, named).await, Outcome::Succeeded);
    let got = mail.messages("key").remove(0);
    assert_eq!(got.to, "ana@example.test");
    assert_eq!(got.from, ("Agence Test".into(), sender.into()));
    assert_eq!(got.subject, "Test of your messages");
    assert_eq!(got.template.as_deref(), Some("42"));
}

#[tokio::test]
async fn without_someone_to_reach_or_a_sender_nothing_is_sent() {
    let phone = sms::simulator::Simulator::default();
    // A landline and an address: neither is under a prefix the agency allows.
    let to = json!(["+33199000012", "ana@example.test"]);
    assert_eq!(
        by_sms(&phone, to).await,
        failed("connection.no_test_recipient"),
        "A TEST WENT TO A NUMBER THE AGENCY DOES NOT ALLOW"
    );
    assert!(phone.messages("key").is_empty());
    let mail = email::simulator::Simulator::default();
    let refused = failed("connection.sender_refused");
    assert_eq!(by_email(&mail, "nobody", json!([])).await, refused);
    assert!(mail.messages("key").is_empty());
}

#[tokio::test]
async fn each_answer_of_a_provider_says_what_to_correct() {
    let cases = [
        (Failure::KeyRefused, "key_refused"),
        (Failure::SenderRefused, "sender_refused"),
        (Failure::NoTemplate, "no_template"),
        (Failure::AddressRefused, "test_refused"),
        (Failure::MessageRefused, "test_refused"),
        (Failure::Busy, "no_answer"),
        (Failure::NotReached, "no_answer"),
        // It may have arrived, which nobody here knows: not proven.
        (Failure::NoAnswer, "no_answer"),
        (Failure::CannotTell, "no_answer"),
    ];
    for (f, code) in cases {
        let phone = sms::simulator::Simulator::default();
        phone.fail_next(f);
        let said = by_sms(&phone, json!(["+33639980012"])).await;
        let want = failed(&format!("connection.{code}"));
        assert_eq!(said, want, "A FAILED TEST SAYS THE WRONG THING");
    }
}
