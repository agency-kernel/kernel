//! The SendGrid adapter against a fake SendGrid on this machine: what is asked, and what each answer becomes. Nothing
//! here reaches SendGrid.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use adapter_channels::email::{Address, Email, Failure, Line, Logo, SENDER, Service};
use adapter_email_sendgrid::{DECLARATION, EU, SendGrid};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::{Router, extract::State, response::IntoResponse};
use kernel_api::connections::{ProviderDecl, SettingDecl, SettingType, SettingValue};
use kernel_api::secrets::SecretValue;
use serde_json::{Value as J, json};

const ID: &str = "14c5d75ce93.dfd.64b469";
/// 100 characters.
const LONGEST: &str = "0123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789";

/// The status, the reference and the body it answers.
type Answer = (u16, &'static str, String);

#[derive(Clone, Default)]
struct Fake {
    /// Path, `authorization` and `content-type`, body.
    calls: Arc<Mutex<Vec<(String, String, String)>>>,
    answer: Arc<Mutex<Answer>>,
}

async fn answer(State(f): State<Fake>, uri: Uri, h: HeaderMap, body: String) -> impl IntoResponse {
    let of = |name: &str| h.get(name).and_then(|v| v.to_str().ok()).unwrap_or("");
    let head = format!("{}, {}", of("authorization"), of("content-type"));
    let call = (uri.to_string(), head, body);
    f.calls.lock().unwrap().push(call);
    let (status, id, body) = f.answer.lock().unwrap().clone();
    let headers = [("location", "/elsewhere"), ("x-message-id", id)];
    (StatusCode::from_u16(status).unwrap(), headers, body)
}

async fn fake(status: u16, id: &'static str, body: &str) -> (Fake, SendGrid) {
    let f = Fake::default();
    *f.answer.lock().unwrap() = (status, id, body.to_string());
    let app = Router::new().fallback(answer).with_state(f.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (f, SendGrid::on_loopback(port).unwrap())
}

fn mail(reply_to: Option<&str>) -> Email {
    Email {
        key: "our-key-1".into(),
        from_name: "Agence \"A\"".into(),
        from: Address::parse("hello@agency.example.test").unwrap(),
        to: Address::parse("ana@example.test").unwrap(),
        reply_to: reply_to.and_then(Address::parse),
        subject: "Séance".into(),
        text: "À 17:00 \"},{\"to\":\n<b>".into(),
        html: "<p>À 17:00 &lt;b&gt;</p>".into(),
        template: None,
        logo: None,
    }
}

async fn send_with(s: &SendGrid, eu: bool, key: &str, m: &Email) -> Result<String, Failure> {
    let settings = BTreeMap::from([(EU.to_string(), SettingValue::Bool(eu))]);
    let key = SecretValue::new(key);
    let line = Line {
        settings: &settings,
        key: &key,
    };
    s.send(line, m).await
}

async fn send(s: &SendGrid) -> Result<String, Failure> {
    send_with(s, true, "SG.key", &mail(None)).await
}

#[tokio::test]
async fn one_request_to_one_person_that_follows_nobody() {
    let (f, s) = fake(202, ID, "").await;
    let answered = mail(Some("cy@example.test"));
    let sent = send_with(&s, true, "SG.key", &answered).await;
    assert_eq!(sent, Ok(ID.to_string()));
    let calls = f.calls.lock().unwrap();
    let (path, auth, body) = &calls[0];
    assert_eq!(path, "/api.eu.sendgrid.com/v3/mail/send");
    assert_eq!(auth, "Bearer SG.key, application/json");
    assert!(!body.contains("our-key-1"), "OUR KEY LEFT WITH THE MESSAGE");
    let body: J = serde_json::from_str(body).unwrap();
    let off = json!({ "enable": false });
    assert_eq!(
        body["tracking_settings"],
        json!({
            "click_tracking": { "enable": false, "enable_text": false },
            "open_tracking": off,
            "subscription_tracking": off,
            "ganalytics": off,
        }),
        "A READER IS FOLLOWED"
    );
    let to = json!([{ "to": [{ "email": "ana@example.test" }] }]);
    assert_eq!(body["personalizations"], to, "ANOTHER RECIPIENT");
    let from = json!({ "email": "hello@agency.example.test", "name": "Agence \"A\"" });
    assert_eq!(body["from"], from);
    assert_eq!(
        body["reply_to"],
        json!({ "email": "cy@example.test" }),
        "NO REPLY ADDRESS"
    );
    assert_eq!(body["subject"], "Séance");
    let content = json!([
        { "type": "text/plain", "value": answered.text },
        { "type": "text/html", "value": answered.html },
    ]);
    assert_eq!(body["content"], content);
    assert_eq!(body.get("attachments"), None, "A FILE NOBODY ADDED");
    assert_eq!(calls.len(), 1);
}

/// The logo travels in the message, under the name its HTML shows it by.
#[tokio::test]
async fn the_logo_is_part_of_the_message() {
    let (f, s) = fake(202, ID, "").await;
    let mut m = mail(None);
    m.logo = Some(Logo {
        mime: "image/png",
        bytes: b"\x89PNG\r\n".to_vec(),
    });
    send_with(&s, true, "SG.key", &m).await.unwrap();
    let body: J = serde_json::from_str(&f.calls.lock().unwrap()[0].2).unwrap();
    let logo = json!([{
        "content": "iVBORw0K",
        "type": "image/png",
        "filename": "image.png",
        "disposition": "inline",
        "content_id": "logo@agency.example.test",
    }]);
    assert_eq!(body["attachments"], logo, "A BROKEN PICTURE for the logo");
}

#[tokio::test]
async fn a_key_goes_to_the_agencys_region_and_nowhere_else() {
    let (f, s) = fake(202, ID, "").await;
    send_with(&s, false, "SG.key", &mail(None)).await.unwrap();
    let path = f.calls.lock().unwrap().pop().unwrap().0;
    assert_eq!(path, "/api.sendgrid.com/v3/mail/send");
    for value in [None, Some(SettingValue::Text("eu".into()))] {
        let settings: BTreeMap<_, _> = value.map(|v| (EU.to_string(), v)).into_iter().collect();
        let key = SecretValue::new("SG.key");
        let line = Line {
            settings: &settings,
            key: &key,
        };
        let r = s.send(line, &mail(None)).await;
        assert!(
            f.calls.lock().unwrap().is_empty(),
            "A KEY WENT OUT WITHOUT ITS REGION"
        );
        assert_eq!(r, Err(Failure::KeyRefused));
    }
    // A key that would end its header is no key, and no message left.
    let r = send_with(&s, true, "SG.key\r\nx: y", &mail(None)).await;
    assert_eq!(r, Err(Failure::KeyRefused));
    assert!(f.calls.lock().unwrap().is_empty());
}

/// What the console and the kernel act on: the key is dropped when the region changes, as it goes to another host.
#[test]
fn the_declaration() {
    let want = ProviderDecl {
        kind: "email",
        id: "sendgrid",
        settings: &[
            SettingDecl {
                name: "eu_account",
                ty: SettingType::Bool,
                required: true,
                routes_credential: true,
                retest: true,
            },
            SENDER[0],
            SENDER[1],
        ],
        secrets: &["email.sendgrid_key"],
        hosts: &["api.eu.sendgrid.com", "api.sendgrid.com"],
        templates: None,
    };
    assert_eq!(DECLARATION, want, "THE DECLARATION CHANGED");
}

/// One case per answer.
#[tokio::test]
async fn each_answer() {
    let about = |field: &str| {
        let e = json!({ "message": "ana@example.test is ...", "field": field, "help": null });
        json!({ "errors": [e] }).to_string()
    };
    let none = json!({ "errors": [{ "message": "...", "field": null }] }).to_string();
    let two = json!({ "errors": [{ "field": "subject" }, { "field": "from" }] }).to_string();
    let mixed = json!({ "errors": [{ "field": null }, { "field": "subject" }] }).to_string();
    for id in ["abcde_-8", LONGEST] {
        let (_, s) = fake(200, id, "").await;
        assert_eq!(send(&s).await, Ok(id.into()), "AN ACCEPTED EMAIL IS LOST");
    }
    for (status, id, body, want) in [
        (
            400,
            "",
            about("personalizations.0.to.0.email"),
            Failure::AddressRefused,
        ),
        (400, "", about("from.email"), Failure::SenderRefused),
        (403, "", about("from"), Failure::SenderRefused),
        (400, "", about("content.0.value"), Failure::MessageRefused),
        (400, "", about("fromage"), Failure::MessageRefused),
        (400, "", two, Failure::SenderRefused),
        // Too long to read: what is refused is not known, and nothing left.
        (400, "", "x".repeat(70_000), Failure::Busy),
        (401, "", "x".repeat(70_000), Failure::KeyRefused),
        // No field named: nothing says that this message is at fault.
        (400, "", none.clone(), Failure::Busy),
        (413, "", none.clone(), Failure::Busy),
        // One of two names the message.
        (400, "", mixed, Failure::MessageRefused),
        // No message is at fault for an address that is not there, whatever it names.
        (404, "", none.clone(), Failure::KeyRefused),
        (404, "", about("content.0.value"), Failure::KeyRefused),
        // It does not say what for: a proxy's page, or nothing.
        (400, "", "<html>".into(), Failure::Busy),
        (413, "", String::new(), Failure::Busy),
        (401, "", none.clone(), Failure::KeyRefused),
        (403, "", none, Failure::KeyRefused),
        (429, "", "<html>".into(), Failure::Busy),
        (425, "", String::new(), Failure::Busy),
        // It may have left: never sent again.
        (500, "", String::new(), Failure::NoAnswer),
        (503, "", "<html>".into(), Failure::NoAnswer),
        (504, "", String::new(), Failure::NoAnswer),
        (408, "", String::new(), Failure::NoAnswer),
        (202, "", String::new(), Failure::NoAnswer),
        (202, "a b <c> d e f", String::new(), Failure::NoAnswer),
        (202, "short-7", String::new(), Failure::NoAnswer),
        // Not followed: the key stays with SendGrid.
        (302, "", String::new(), Failure::NoAnswer),
    ] {
        let (f, s) = fake(status, id, &body).await;
        let said = send(&s).await;
        let calls = f.calls.lock().unwrap().len();
        assert_eq!(calls, 1, "AN EMAIL WENT ELSEWHERE AFTER {status}");
        assert_eq!(said, Err(want), "WRONG MEANING OF {status} {body}");
    }
}

#[tokio::test]
async fn no_server_is_not_reached_and_a_cut_connection_is_no_answer() {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let s = SendGrid::on_loopback(port).unwrap();
    let cut = tokio::spawn(async move {
        let (c, _) = l.accept().await.unwrap();
        // The request is on its way when the connection ends.
        tokio::time::sleep(Duration::from_millis(50)).await;
        drop(c);
    });
    assert_eq!(
        send(&s).await,
        Err(Failure::NoAnswer),
        "AN EMAIL CUT ON ITS WAY WOULD BE SENT AGAIN"
    );
    cut.await.unwrap();
    assert_eq!(send(&s).await, Err(Failure::NotReached));
    let settings = BTreeMap::new();
    let key = SecretValue::new("SG.key");
    let line = Line {
        settings: &settings,
        key: &key,
    };
    assert_eq!(s.find(line, "k1").await, Err(Failure::CannotTell));
}
