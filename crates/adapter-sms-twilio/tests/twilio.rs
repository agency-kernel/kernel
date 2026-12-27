//! The Twilio adapter against a fake Twilio on this machine: what is asked, and what each answer becomes. Nothing here
//! reaches Twilio.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use adapter_channels::sms::{Failure, Line, Mobile, Service, Sms};
use adapter_sms_twilio::{ACCOUNT, DECLARATION, SENDER, Twilio};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::{Router, extract::State, response::IntoResponse};
use kernel_api::connections::SettingValue;
use kernel_api::secrets::SecretValue;

const SID: &str = "AC00000000000000000000000000000000";
const MESSAGE: &str = "SM11111111111111111111111111111111";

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
    let elsewhere = [("location", "/elsewhere")];
    (StatusCode::from_u16(status).unwrap(), elsewhere, body)
}

async fn fake(status: u16, body: &str) -> (Fake, Twilio) {
    let f = Fake::default();
    *f.answer.lock().unwrap() = (status, body.to_string());
    let app = Router::new().fallback(answer).with_state(f.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (f, Twilio::on_loopback(port).unwrap())
}

async fn send_from(t: &Twilio, account: &str, sender: &str) -> Result<String, Failure> {
    let settings = BTreeMap::from([
        (ACCOUNT.to_string(), SettingValue::Text(account.into())),
        (SENDER.to_string(), SettingValue::Text(sender.into())),
    ]);
    let key = SecretValue::new("token");
    let line = Line {
        settings: &settings,
        key: &key,
    };
    let sms = Sms {
        key: "k1".into(),
        to: Mobile::parse("06 39 98 00 12", "33", &["+336".into()]).unwrap(),
        text: "Séance à 17:00 & 18:00 = 2 €\nTo=+33639980099".into(),
    };
    t.send(line, &sms).await
}

async fn send(t: &Twilio) -> Result<String, Failure> {
    send_from(t, SID, "+33639980001").await
}

#[tokio::test]
async fn one_request_with_the_accounts_own_token() {
    let (f, t) = fake(201, &format!(r#"{{"sid":"{MESSAGE}"}}"#)).await;
    assert_eq!(send(&t).await, Ok(MESSAGE.to_string()));
    let service = "MG22222222222222222222222222222222";
    send_from(&t, SID, service).await.unwrap();
    let calls = f.calls.lock().unwrap();
    let (path, auth, body) = &calls[0];
    assert_eq!(*path, format!("/2010-04-01/Accounts/{SID}/Messages.json"));
    // `<SID>:token`
    let basic = "Basic QUMwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDp0b2tlbg==";
    assert_eq!(auth, basic);
    // The text cannot add a field of its own.
    let want = "To=%2B33639980012&From=%2B33639980001&Body=S%C3%A9ance+%C3%A0+17%3A00+%26+18%3A00+%3D+2+%E2%82%AC\
                %0ATo%3D%2B33639980099";
    assert_eq!(body, want, "A TEXT CHANGED THE REQUEST");
    assert!(
        calls[1]
            .2
            .contains(&format!("&MessagingServiceSid={service}&"))
    );
    assert_eq!(calls.len(), 2);
}

#[tokio::test]
async fn an_account_id_that_is_none_is_never_put_in_an_address() {
    let (f, t) = fake(201, "{}").await;
    for account in [
        "",
        "AC",
        "../../elsewhere",
        "AC0000000000000000000000000000000/",
        MESSAGE,
    ] {
        let r = send_from(&t, account, "+33639980001").await;
        assert!(
            f.calls.lock().unwrap().is_empty(),
            "A TOKEN WENT TO {account:?}"
        );
        assert_eq!(r, Err(Failure::KeyRefused));
    }
}

/// One case per answer.
#[tokio::test]
async fn each_answer() {
    let refused = |code: u32| format!(r#"{{"code":{code},"message":"+33639980012 is ..."}}"#);
    // Each code by itself, on a status that says nothing more.
    let codes = [
        (
            Failure::AddressRefused,
            vec![21211, 21214, 21217, 21408, 21610, 21612, 21614],
        ),
        (
            Failure::SenderRefused,
            vec![21212, 21603, 21606, 21659, 21660, 21701, 21703, 21705],
        ),
        (Failure::KeyRefused, vec![20003, 20005]),
        // The sender's queue is full, or too many requests: the message waits, it is not dropped.
        (Failure::Busy, vec![20429, 21611]),
    ];
    let codes = codes
        .into_iter()
        .flat_map(|(want, codes)| codes.into_iter().map(move |c| (400, refused(c), want)));
    let answers = [
        (400, refused(21617), Failure::MessageRefused),
        // It does not say what for: cut, too long, a proxy's page.
        (400, r#"{"code":21617,"#.into(), Failure::Busy),
        (400, "x".repeat(70_000), Failure::Busy),
        (413, "<html>".into(), Failure::Busy),
        // Its other fields do not matter.
        (
            400,
            r#"{"code":21617,"sid":5}"#.into(),
            Failure::MessageRefused,
        ),
        // The account is not there: the connection says so, and no message is dropped for it.
        (404, String::new(), Failure::KeyRefused),
        (404, refused(20404), Failure::KeyRefused),
        (401, String::new(), Failure::KeyRefused),
        (403, String::new(), Failure::KeyRefused),
        (429, "<html>".into(), Failure::Busy),
        (425, String::new(), Failure::Busy),
        // It may have left: never sent again.
        (500, String::new(), Failure::NoAnswer),
        (503, "<html>".into(), Failure::NoAnswer),
        (408, String::new(), Failure::NoAnswer),
        // Whatever its code says.
        (503, refused(20429), Failure::NoAnswer),
        (408, refused(21611), Failure::NoAnswer),
        (302, refused(21211), Failure::NoAnswer),
        (201, "{}".into(), Failure::NoAnswer),
        (201, r#"{"sid":"a b"}"#.into(), Failure::NoAnswer),
        // Not followed: the token stays with Twilio.
        (302, String::new(), Failure::NoAnswer),
    ];
    for (status, body, want) in codes.chain(answers) {
        let (f, t) = fake(status, &body).await;
        let said = send(&t).await;
        let calls = f.calls.lock().unwrap().len();
        assert_eq!(calls, 1, "A REQUEST WENT ON AFTER {status}");
        assert_eq!(said, Err(want), "WRONG MEANING OF {status} {body}");
    }
}

#[tokio::test]
async fn no_server_is_not_reached_and_a_cut_connection_is_no_answer() {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let t = Twilio::on_loopback(port).unwrap();
    let cut = tokio::spawn(async move {
        let (s, _) = l.accept().await.unwrap();
        // The request is on its way when the connection ends.
        tokio::time::sleep(Duration::from_millis(50)).await;
        drop(s);
    });
    assert_eq!(
        send(&t).await,
        Err(Failure::NoAnswer),
        "A CUT REQUEST WOULD BE SENT AGAIN"
    );
    cut.await.unwrap();
    assert_eq!(send(&t).await, Err(Failure::NotReached));
}

#[tokio::test]
async fn it_never_claims_to_know_what_became_of_a_message() {
    let (_, t) = fake(200, "{}").await;
    let key = SecretValue::new("token");
    let line = Line {
        settings: &BTreeMap::new(),
        key: &key,
    };
    assert_eq!(t.find(line, "k1").await, Err(Failure::CannotTell));
    assert_eq!(DECLARATION.hosts, ["api.twilio.com"]);
}
