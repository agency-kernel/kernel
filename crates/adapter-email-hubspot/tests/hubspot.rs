//! The HubSpot email adapter against a fake HubSpot on this machine: what is asked, and what each answer becomes.
//! Nothing here reaches HubSpot.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use adapter_channels::email::{Address, Email, Failure, Line, SENDER, Service};
use adapter_email_hubspot::{DECLARATION, HubSpot};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::{Router, extract::State, response::IntoResponse};
use kernel_api::connections::{ProviderDecl, SettingDecl, SettingType, TemplateNames};
use kernel_api::secrets::SecretValue;
use serde_json::{Value as J, json};

const REF: &str = "8f3c0f3e-6b7e-4b0e-9f55-0a5f0c1d2e3f";

#[derive(Clone, Default)]
struct Fake {
    /// Path, `authorization`, body.
    calls: Arc<Mutex<Vec<(String, String, String)>>>,
    answer: Arc<Mutex<(u16, String)>>,
}

async fn answer(State(f): State<Fake>, uri: Uri, h: HeaderMap, body: String) -> impl IntoResponse {
    let auth = h.get("authorization").and_then(|v| v.to_str().ok());
    let call = (uri.to_string(), auth.unwrap_or("").to_string(), body);
    f.calls.lock().unwrap().push(call);
    let (status, body) = f.answer.lock().unwrap().clone();
    let headers = [("location", "/elsewhere")];
    (StatusCode::from_u16(status).unwrap(), headers, body)
}

async fn fake(status: u16, body: &str) -> (Fake, HubSpot) {
    let f = Fake::default();
    *f.answer.lock().unwrap() = (status, body.to_string());
    let app = Router::new().fallback(answer).with_state(f.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (f, HubSpot::on_loopback(port).unwrap())
}

fn taken() -> String {
    json!({ "requestedAt": "2027-01-05T10:00:00Z", "statusId": REF, "status": "PENDING" })
        .to_string()
}

fn mail() -> Email {
    Email {
        key: "our-key-1".into(),
        from_name: "Agence \"A\" <x@example.test>, B".into(),
        from: Address::parse("hello@agency.example.test").unwrap(),
        to: Address::parse("ana@example.test").unwrap(),
        reply_to: None,
        subject: "Séance".into(),
        text: "À 17:00\n<b>{{ contact.phone }}".into(),
        html: "<!doctype html>".into(),
        template: Some("4126643121".into()),
        logo: None,
    }
}

async fn send_with(s: &HubSpot, key: &str, m: &Email) -> Result<String, Failure> {
    let (settings, key) = (BTreeMap::new(), SecretValue::new(key));
    let line = Line {
        settings: &settings,
        key: &key,
    };
    s.send(line, m).await
}

#[tokio::test]
async fn one_request_to_one_person_with_the_packs_words_in_the_agencys_template() {
    let (f, s) = fake(200, &taken()).await;
    let mut m = mail();
    assert_eq!(send_with(&s, "pat-1", &m).await, Ok(REF.to_string()));
    m.reply_to = Address::parse("cy@example.test");
    send_with(&s, "pat-1", &m).await.unwrap();
    let calls = f.calls.lock().unwrap();
    let (path, auth, _) = &calls[0];
    assert_eq!(path, "/marketing/v3/transactional/single-email/send");
    assert_eq!(auth, "Bearer pat-1");
    let mut want = json!({
        "emailId": 4_126_643_121_u64,
        "message": {
            "to": "ana@example.test",
            // Nothing of the name can end it or name another sender.
            "from": "Agence A xexample.test B <hello@agency.example.test>",
            "sendId": "our-key-1",
        },
        "customProperties": {
            "subject": "Séance",
            "body": "<p>À 17:00<br>&lt;b&gt;{{ contact.phone }}</p>",
        },
    });
    let sent = |n: usize| serde_json::from_str::<J>(&calls[n].2).unwrap();
    let (body, from) = (&want["customProperties"]["body"], &want["message"]["from"]);
    let first = sent(0);
    assert_eq!(
        first["customProperties"]["body"], *body,
        "A VALUE WENT AS MARKUP"
    );
    assert_eq!(first["message"]["from"], *from, "A NAME ENDED ITS ADDRESS");
    assert_eq!(first, want);
    want["message"]["replyTo"] = json!(["cy@example.test"]);
    assert_eq!(sent(1), want);
}

#[tokio::test]
async fn a_subject_is_no_markup_and_a_name_of_nothing_is_no_name() {
    let (f, s) = fake(200, &taken()).await;
    let mut m = mail();
    m.subject = "Séance & <b>Ana</b>".into();
    m.from_name = " <> ".into();
    send_with(&s, "pat-1", &m).await.unwrap();
    let sent: J = serde_json::from_str(&f.calls.lock().unwrap()[0].2).unwrap();
    assert_eq!(
        sent["customProperties"]["subject"], "Séance & bAna/b",
        "A SUBJECT WENT AS MARKUP"
    );
    assert_eq!(sent["message"]["from"], "hello@agency.example.test");
}

#[tokio::test]
async fn a_message_without_a_template_of_the_agency_does_not_leave() {
    let (f, s) = fake(200, &taken()).await;
    for template in [
        None,
        Some(""),
        Some("abc"),
        Some("-1"),
        Some("+1"),
        Some("99999999999999999999"),
    ] {
        let mut m = mail();
        m.template = template.map(String::from);
        let r = send_with(&s, "pat-1", &m).await;
        assert_eq!(
            r,
            Err(Failure::NoTemplate),
            "A MESSAGE LEFT WITH TEMPLATE {template:?}"
        );
    }
    let r = send_with(&s, "pat-1\r\nx: y", &mail()).await;
    assert_eq!(r, Err(Failure::KeyRefused));
    assert!(f.calls.lock().unwrap().is_empty());
}

/// What an agency is asked, and where its token may go.
#[test]
fn the_declaration() {
    let want = ProviderDecl {
        kind: "email",
        id: "hubspot-email",
        settings: &[
            SENDER[0],
            SENDER[1],
            SettingDecl {
                name: "hubspot_follows",
                ty: SettingType::Confirmed,
                required: true,
                routes_credential: false,
                retest: false,
            },
        ],
        secrets: &["email.hubspot_token"],
        hosts: &["api.hubapi.com"],
        templates: Some(TemplateNames {
            key: "email.provider_templates",
            numbered: true,
        }),
    };
    assert_eq!(DECLARATION, want, "THE DECLARATION CHANGED");
}

/// One case per answer.
#[tokio::test]
async fn each_answer() {
    let status = |s: &str| json!({ "statusId": REF, "status": s }).to_string();
    let result = |r: &str| json!({ "statusId": REF, "status": "COMPLETE", "sendResult": r });
    let about = json!({ "status": "error", "message": "...", "category": "VALIDATION_ERROR" });
    let about = about.to_string();
    let mut cases = vec![
        (400, about.clone(), Failure::MessageRefused),
        (404, about.clone(), Failure::MessageRefused),
        // It does not say what for: cut, a proxy's page, nothing.
        (400, about[..20].into(), Failure::Busy),
        (400, "{}".into(), Failure::Busy),
        (413, "<html>".into(), Failure::Busy),
        (401, String::new(), Failure::KeyRefused),
        (403, String::new(), Failure::KeyRefused),
        (429, "<html>".into(), Failure::Busy),
        // It may have left: never sent again.
        (500, about.clone(), Failure::NoAnswer),
        (200, "<html>".into(), Failure::NoAnswer),
        (200, "{}".into(), Failure::NoAnswer),
        (
            200,
            json!({ "statusId": "a b <c> d e", "status": "PENDING" }).to_string(),
            Failure::NoAnswer,
        ),
        (
            200,
            json!({ "statusId": "1234567", "status": "PENDING" }).to_string(),
            Failure::NoAnswer,
        ),
        (
            200,
            json!({ "statusId": "x".repeat(101), "status": "PENDING" }).to_string(),
            Failure::NoAnswer,
        ),
        (200, status("CANCELED"), Failure::NoAnswer),
        (200, status("something"), Failure::NoAnswer),
        (
            200,
            json!({ "statusId": REF }).to_string(),
            Failure::NoAnswer,
        ),
        // Not followed: the token stays with HubSpot.
        (302, String::new(), Failure::NoAnswer),
    ];
    for (said, want) in [
        ("INVALID_TO_ADDRESS", Failure::AddressRefused),
        ("BLOCKED_DOMAIN", Failure::AddressRefused),
        ("BLOCKED_ADDRESS", Failure::AddressRefused),
        ("PREVIOUSLY_BOUNCED", Failure::AddressRefused),
        ("PREVIOUSLY_UNSUBSCRIBED_MESSAGE", Failure::AddressRefused),
        ("PREVIOUSLY_UNSUBSCRIBED_PORTAL", Failure::AddressRefused),
        ("PREVIOUS_SPAM", Failure::AddressRefused),
        ("INVALID_FROM_ADDRESS", Failure::SenderRefused),
        ("UNCONFIGURED_SENDING_DOMAIN", Failure::SenderRefused),
        ("THROTTLED", Failure::Busy),
        ("PORTAL_OVER_LIMIT", Failure::Busy),
        ("PORTAL_SUSPENDED", Failure::KeyRefused),
        ("PORTAL_EXPIRED", Failure::KeyRefused),
        ("EMAIL_DISABLED", Failure::KeyRefused),
        ("VALIDATION_FAILED", Failure::MessageRefused),
        ("MISSING_CONTENT", Failure::MessageRefused),
        ("MISSING_TEMPLATE_PROPERTIES", Failure::MessageRefused),
        ("IDEMPOTENT_IGNORE", Failure::NoAnswer),
        ("IDEMPOTENT_FAIL", Failure::NoAnswer),
        // It does not say that the message is at fault, so it does not drop it.
        ("SOMETHING_NEW", Failure::NoAnswer),
    ] {
        cases.push((200, result(said).to_string(), want));
    }
    for (status, body, want) in cases {
        let (f, s) = fake(status, &body).await;
        let said = send_with(&s, "pat-1", &mail()).await;
        assert_eq!(
            said,
            Err(want),
            "WRONG MEANING OF THE ANSWER {status} {body}"
        );
        let calls = f.calls.lock().unwrap().len();
        assert_eq!(calls, 1, "A TOKEN WENT ELSEWHERE AFTER {status}");
    }
    for taken in [
        result("SENT").to_string(),
        result("QUEUED").to_string(),
        status("PENDING"),
        status("PROCESSING"),
        status("COMPLETE"),
    ] {
        let (_, s) = fake(200, &taken).await;
        let said = send_with(&s, "pat-1", &mail()).await;
        assert_eq!(said, Ok(REF.to_string()), "TAKEN, BUT NOT COUNTED: {taken}");
    }
    for id in ["12345678".to_string(), "x".repeat(100)] {
        let (_, s) = fake(
            200,
            &json!({ "statusId": id, "status": "PENDING" }).to_string(),
        )
        .await;
        assert_eq!(send_with(&s, "pat-1", &mail()).await, Ok(id));
    }
}

#[tokio::test]
async fn no_server_is_not_reached_and_a_cut_connection_is_no_answer() {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let s = HubSpot::on_loopback(port).unwrap();
    let cut = tokio::spawn(async move {
        let (c, _) = l.accept().await.unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
        drop(c);
    });
    assert_eq!(
        send_with(&s, "pat-1", &mail()).await,
        Err(Failure::NoAnswer)
    );
    cut.await.unwrap();
    assert_eq!(
        send_with(&s, "pat-1", &mail()).await,
        Err(Failure::NotReached)
    );
    let (settings, key) = (BTreeMap::new(), SecretValue::new("pat-1"));
    let line = Line {
        settings: &settings,
        key: &key,
    };
    assert_eq!(s.find(line, "k1").await, Err(Failure::CannotTell));
}
