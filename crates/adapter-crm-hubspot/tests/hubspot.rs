//! The adapter against a fake HubSpot on this machine: the suite every CRM passes, then what is HubSpot's own. The
//! fake answers as the public documentation says; no request leaves this machine.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use adapter_crm::simulator::People;
use adapter_crm::{Account, Failure, Service, conformance};
use adapter_crm_hubspot::{ERASE, HubSpot, KEY_PROPERTY};
use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use kernel_api::Uuid;
use kernel_api::connections::SettingValue;
use kernel_api::secrets::SecretValue;
use serde_json::{Value as J, json};

const PROPERTY: &str = KEY_PROPERTY;
const CONTACTS: &str = "/crm/v3/objects/contacts";

#[derive(Default)]
struct Held {
    /// By account key, then by HubSpot's own id.
    accounts: BTreeMap<String, BTreeMap<u64, BTreeMap<String, String>>>,
    last_id: u64,
    /// Method, path with its query, and body of each request.
    calls: Vec<(String, String, J)>,
    /// Given instead of the real answer to a request of this method.
    says: Option<(Method, u16, String)>,
    location: Option<String>,
    /// A property the account does not have.
    unknown: Option<&'static str>,
}

#[derive(Clone, Default)]
struct Fake(Arc<Mutex<Held>>);

type Answer = (StatusCode, HeaderMap, String);

fn not_found() -> (u16, J) {
    let said = json!({ "status": "error", "category": "OBJECT_NOT_FOUND", "message": "..." });
    (404, said)
}

impl Held {
    fn answer(&mut self, method: &Method, uri: &Uri, key: &str, body: &J) -> (u16, J) {
        let people = self.accounts.entry(key.to_string()).or_default();
        if uri.path() == "/crm/v3/properties/contacts" {
            let known = ["email", "phone", "city", PROPERTY].map(|name| json!({ "name": name }));
            return (200, json!({ "results": known }));
        }
        let path = uri.path().strip_prefix(CONTACTS).unwrap_or("?");
        let text = |v: &J| v.as_str().unwrap_or_default().to_string();
        match (method, path) {
            (&Method::POST, "/batch/upsert") => {
                let mut results = vec![];
                for one in body["inputs"].as_array().unwrap() {
                    // One name it does not know refuses the whole person.
                    if self
                        .unknown
                        .is_some_and(|n| one["properties"].get(n).is_some())
                    {
                        return (400, json!({ "category": "VALIDATION_ERROR" }));
                    }
                    let (by, value) = (text(&one["idProperty"]), text(&one["id"]));
                    let found = people.iter().find(|(_, p)| p.get(&by) == Some(&value));
                    let id = found.map(|(id, _)| *id).unwrap_or_else(|| {
                        self.last_id += 1;
                        self.last_id
                    });
                    let contact = people.entry(id).or_default();
                    contact.insert(by, value);
                    for (name, v) in one["properties"].as_object().unwrap() {
                        // An empty text empties a property.
                        match v.as_str().unwrap() {
                            "" => contact.remove(name),
                            v => contact.insert(name.clone(), v.to_string()),
                        };
                    }
                    results.push(json!({ "id": id.to_string(), "properties": contact }));
                }
                (200, json!({ "status": "COMPLETE", "results": results }))
            }
            (&Method::POST, "/gdpr-delete") => {
                people.remove(&text(&body["objectId"]).parse().unwrap());
                (204, J::Null)
            }
            (&Method::GET, _) => {
                let wanted = path.trim_start_matches('/');
                let by = format!("idProperty={PROPERTY}&properties={PROPERTY}");
                if uri.query() != Some(by.as_str()) {
                    return not_found();
                }
                let found = people
                    .iter()
                    .find(|(_, p)| p.get(PROPERTY).is_some_and(|v| v == wanted));
                found.map_or_else(not_found, |(id, p)| {
                    (200, json!({ "id": id.to_string(), "properties": p }))
                })
            }
            // HubSpot says the same whether it had the contact or not.
            (&Method::DELETE, _) => {
                people.remove(&path.trim_start_matches('/').parse().unwrap());
                (204, J::Null)
            }
            _ => not_found(),
        }
    }
}

async fn answer(
    State(fake): State<Fake>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Answer {
    let mut held = fake.0.lock().unwrap();
    let body: J = serde_json::from_slice(&body).unwrap_or(J::Null);
    held.calls
        .push((method.to_string(), uri.to_string(), body.clone()));
    let mut out = HeaderMap::new();
    if let Some(l) = &held.location {
        out.insert("location", l.parse().unwrap());
    }
    if let Some((_, status, said)) = held.says.as_ref().filter(|(m, ..)| *m == method) {
        return (StatusCode::from_u16(*status).unwrap(), out, said.clone());
    }
    let key = headers["authorization"].to_str().unwrap();
    let key = key.strip_prefix("Bearer ").unwrap().to_string();
    let (status, said) = held.answer(&method, &uri, &key, &body);
    let said = if said.is_null() {
        String::new()
    } else {
        said.to_string()
    };
    (StatusCode::from_u16(status).unwrap(), out, said)
}

struct W {
    fake: Fake,
    crm: HubSpot,
    settings: BTreeMap<String, SettingValue>,
}

async fn world() -> W {
    let fake = Fake::default();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let app = Router::new().fallback(answer).with_state(fake.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    W {
        fake,
        crm: HubSpot::on_loopback(port).unwrap(),
        settings: BTreeMap::new(),
    }
}

fn person() -> Uuid {
    Uuid::from_u128(7)
}

impl W {
    async fn put(&self, fields: &[(&str, Option<&str>)]) -> Result<(), Failure> {
        let own = |(n, v): &(&str, Option<&str>)| (n.to_string(), v.map(String::from));
        let fields = fields.iter().map(own).collect();
        let key = SecretValue::new("key-a");
        let account = Account {
            settings: &self.settings,
            key: &key,
        };
        self.crm.put(account, person(), &fields).await
    }

    async fn remove(&self) -> Result<(), Failure> {
        let key = SecretValue::new("key-a");
        let account = Account {
            settings: &self.settings,
            key: &key,
        };
        self.crm.remove(account, person()).await
    }

    fn says(&self, method: Method, status: u16, said: &str) {
        self.fake.0.lock().unwrap().says = Some((method, status, said.into()));
    }

    /// The requests since the last look.
    fn calls(&self) -> Vec<(String, String, J)> {
        std::mem::take(&mut self.fake.0.lock().unwrap().calls)
    }

    /// The contacts of an account, by our key.
    fn people(&self, key: &str) -> People {
        let held = self.fake.0.lock().unwrap();
        let contacts = held.accounts.get(key).into_iter().flat_map(|a| a.values());
        let ours = |c: &BTreeMap<String, String>| {
            let mut c = c.clone();
            let key = c.remove(PROPERTY)?.parse().ok()?;
            Some((key, c))
        };
        contacts.filter_map(ours).collect()
    }
}

#[tokio::test]
async fn it_passes_the_same_suite_as_the_simulator() {
    let mut w = world().await;
    for erase in [false, true] {
        w.settings.insert(ERASE.into(), SettingValue::Bool(erase));
        w.fake.0.lock().unwrap().accounts.clear();
        let broken = conformance::check(&w.crm, &w.settings, |key| w.people(key)).await;
        assert_eq!(
            broken,
            Vec::<String>::new(),
            "HUBSPOT BREAKS A RULE (erase: {erase})"
        );
    }
}

#[tokio::test]
async fn a_person_is_sent_under_our_key_and_with_nothing_else() {
    let w = world().await;
    w.put(&[
        ("Email", Some("a@example.test")),
        ("city", None),
        ("email", None),
    ])
    .await
    .unwrap();
    // The new name and the old one are one property in HubSpot: the value counts.
    let want = json!({ "inputs": [{
        "idProperty": PROPERTY,
        "id": person().to_string(),
        "properties": { "email": "a@example.test", "city": "", PROPERTY: person().to_string() },
    }] });
    let path = format!("{CONTACTS}/batch/upsert");
    assert_eq!(
        w.calls(),
        [("POST".to_string(), path, want)],
        "HUBSPOT WAS SENT SOMETHING ELSE"
    );
}

/// Two people would become one. The same name to empty is an old choice, corrected since: it blocks nobody.
#[tokio::test]
async fn a_value_under_the_name_of_our_key_is_refused_before_a_call() {
    let w = world().await;
    let r = w.put(&[("External_Person_Key", Some("x"))]).await;
    assert_eq!(r, Err(Failure::PersonRefused));
    assert!(w.calls().is_empty());
    let r = w.put(&[(PROPERTY, None), ("city", Some("Lyon"))]).await;
    assert_eq!(r, Ok(()), "AN OLD NAME BLOCKS A PERSON FOR EVER");
    let city = BTreeMap::from([("city".to_string(), "Lyon".to_string())]);
    assert_eq!(w.people("key-a"), People::from([(person(), city)]));
}

/// HubSpot refuses a person whole for one name it does not know, and a misspelt name is emptied ever after.
#[tokio::test]
async fn a_misspelt_name_blocks_nobody_once_it_is_corrected() {
    let w = world().await;
    w.fake.0.lock().unwrap().unknown = Some("telefon");
    let wrong = [("telefon", Some("1")), ("city", Some("Lyon"))];
    assert_eq!(w.put(&wrong).await, Err(Failure::PersonRefused));
    let corrected = [("telefon", None), ("phone", Some("1")), ("city", None)];
    let r = w.put(&corrected).await;
    assert_eq!(r, Ok(()), "AN OLD NAME BLOCKS A PERSON FOR EVER");
    // The name HubSpot has is emptied all the same.
    let last = w.calls().pop().unwrap().2;
    let want = json!({ "phone": "1", "city": "", PROPERTY: person().to_string() });
    assert_eq!(
        last["inputs"][0]["properties"], want,
        "A NAME WAS LEFT FULL"
    );
    // Refused for something else: HubSpot has every name, so nobody goes again.
    let about = r#"{"category":"VALIDATION_ERROR"}"#;
    w.says(Method::POST, 400, about);
    assert_eq!(w.put(&[("city", None)]).await, Err(Failure::PersonRefused));
    assert_eq!(w.calls().len(), 2);
    // Which names are there was not found out: the connection's fault or a slow HubSpot, never this person's.
    w.fake.0.lock().unwrap().says = None;
    for (status, said, want) in [
        (404, "<html>Not found</html>", Failure::Busy),
        (400, about, Failure::Busy),
        (429, about, Failure::Busy),
        (401, about, Failure::KeyRefused),
        (503, "", Failure::NoAnswer),
        (200, "<html>", Failure::NoAnswer),
    ] {
        w.says(Method::GET, status, said);
        let r = w.put(&corrected).await;
        assert_eq!(r, Err(want), "A PERSON BLAMED FOR {status}");
    }
    w.fake.0.lock().unwrap().says = None;
    w.calls();
    // One question, however many old names.
    let many: Vec<String> = (0..60).map(|n| format!("old{n}")).collect();
    let mut fields: Vec<(&str, Option<&str>)> = many.iter().map(|n| (n.as_str(), None)).collect();
    fields.push(("telefon", None));
    assert_eq!(w.put(&fields).await, Ok(()));
    assert_eq!(w.calls().len(), 3, "A QUESTION FOR EACH NAME");
}

#[tokio::test]
async fn a_removal_erases_only_when_the_agency_asks() {
    let mut w = world().await;
    for (erase, method, end) in [(false, "DELETE", "/1"), (true, "POST", "/gdpr-delete")] {
        w.settings.insert(ERASE.into(), SettingValue::Bool(erase));
        w.fake.0.lock().unwrap().last_id = 0;
        w.put(&[("city", Some("Lyon"))]).await.unwrap();
        w.calls();
        w.remove().await.unwrap();
        let calls = w.calls();
        let (m, path, body) = calls.last().unwrap();
        assert_eq!(
            (m.as_str(), path.as_str()),
            (method, format!("{CONTACTS}{end}").as_str())
        );
        let want = if erase {
            json!({ "objectId": "1" })
        } else {
            J::Null
        };
        assert_eq!(*body, want);
        // Nothing left to remove: found out by asking, not by removing again.
        w.remove().await.unwrap();
        assert_eq!(w.calls().len(), 1);
    }
}

#[tokio::test]
async fn a_contact_is_removed_only_when_it_holds_our_key() {
    let w = world().await;
    let other = json!({ "id": "5", "properties": { PROPERTY: Uuid::from_u128(8).to_string() } });
    let none = json!({ "id": "5", "properties": {} });
    let path = json!({ "id": "../5", "properties": { PROPERTY: person().to_string() } });
    for said in [other, none, path] {
        w.says(Method::GET, 200, &said.to_string());
        let r = w.remove().await;
        assert_eq!(
            w.calls().len(),
            1,
            "A CONTACT THAT IS NOT OURS WAS REMOVED: {said}"
        );
        assert_eq!(r, Err(Failure::NoAnswer), "{said}");
    }
}

#[tokio::test]
async fn only_hubspot_can_say_that_a_person_is_gone() {
    let mut w = world().await;
    for said in [
        "",
        "<html>Not found</html>",
        "{}",
        r#"{"category":"OTHER"}"#,
    ] {
        w.says(Method::GET, 404, said);
        assert_eq!(
            w.remove().await,
            Err(Failure::NoAnswer),
            "TAKEN AS REMOVED: {said:?}"
        );
    }
    w.fake.0.lock().unwrap().says = None;
    // Found, and a server in between answers the removal with its own page.
    for (erase, method) in [(false, Method::DELETE), (true, Method::POST)] {
        w.put(&[("city", Some("Lyon"))]).await.unwrap();
        w.settings.insert(ERASE.into(), SettingValue::Bool(erase));
        w.says(method, 200, "<html>Sign in</html>");
        let r = w.remove().await;
        assert_eq!(r, Err(Failure::NoAnswer), "TAKEN AS REMOVED: a page");
        w.fake.0.lock().unwrap().says = None;
    }
    // It was not found out whether the person is there.
    for (status, want) in [
        (401, Failure::KeyRefused),
        (429, Failure::Busy),
        (500, Failure::NoAnswer),
    ] {
        w.says(Method::GET, status, r#"{"category":"X"}"#);
        assert_eq!(w.remove().await, Err(want), "TAKEN AS REMOVED: {status}");
    }
}

#[tokio::test]
async fn each_refusal() {
    let w = world().await;
    let refused =
        r#"{"status":"COMPLETE","results":[],"numErrors":1,"errors":[{"status":"error"}]}"#;
    let about = r#"{"status":"error","message":"...","category":"VALIDATION_ERROR"}"#;
    let two = r#"{"results":[{"id":"1"},{"id":"2"}]}"#;
    let cases = [
        (401, "", Failure::KeyRefused),
        (403, "", Failure::KeyRefused),
        (400, about, Failure::PersonRefused),
        (409, about, Failure::PersonRefused),
        // It does not say what for: cut, a proxy's page.
        (400, &about[..20], Failure::Busy),
        (413, "<html>", Failure::Busy),
        (408, about, Failure::NoAnswer),
        // Whatever it says: the person is not to blame.
        (425, about, Failure::Busy),
        (423, about, Failure::Busy),
        (429, about, Failure::Busy),
        (477, about, Failure::Busy),
        (302, "", Failure::NoAnswer),
        (500, "", Failure::NoAnswer),
        (200, "", Failure::NoAnswer),
        (
            200,
            r#"{"status":"COMPLETE","results":[]}"#,
            Failure::NoAnswer,
        ),
        (200, r#"{"results":[{"id":"nonsense"}]}"#, Failure::NoAnswer),
        (200, two, Failure::NoAnswer),
        // A success as a whole that refuses the one person in it.
        (207, refused, Failure::PersonRefused),
    ];
    w.fake.0.lock().unwrap().location = Some("/elsewhere".into());
    for (status, said, want) in cases {
        w.says(Method::POST, status, said);
        w.calls();
        let r = w.put(&[("city", Some("Lyon"))]).await;
        assert_eq!(r, Err(want), "WRONG MEANING OF {status} {said}");
        assert_eq!(w.calls().len(), 1, "WENT AGAIN OR ELSEWHERE AFTER {status}");
    }
    // Found, and then not removed: it stays to be removed.
    w.fake.0.lock().unwrap().says = None;
    w.put(&[("city", Some("Lyon"))]).await.unwrap();
    for (status, want) in [(403, Failure::KeyRefused), (500, Failure::NoAnswer)] {
        w.says(Method::DELETE, status, "");
        assert_eq!(w.remove().await, Err(want), "{status}");
    }
}

#[tokio::test]
async fn a_key_that_would_end_its_header_is_no_key() {
    let w = world().await;
    let key = SecretValue::new("a\r\nx: y");
    let account = Account {
        settings: &w.settings,
        key: &key,
    };
    assert_eq!(
        w.crm.remove(account, person()).await,
        Err(Failure::KeyRefused)
    );
    assert!(w.calls().is_empty());
}

/// Answers one request with these bytes, and hangs up; nothing: it says nothing and keeps the line.
async fn raw(answer: &'static str) -> HubSpot {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (mut c, _) = l.accept().await.unwrap();
        let mut got = vec![];
        while !String::from_utf8_lossy(&got).contains("inputs") {
            assert_ne!(c.read_buf(&mut got).await.unwrap(), 0);
        }
        if answer.is_empty() {
            std::future::pending::<()>().await;
        }
        c.write_all(answer.as_bytes()).await.unwrap();
    });
    HubSpot::on_loopback(port).unwrap()
}

async fn sent(crm: &HubSpot) -> Result<(), Failure> {
    let (key, settings) = (SecretValue::new("key-a"), BTreeMap::new());
    let account = Account {
        settings: &settings,
        key: &key,
    };
    let fields = BTreeMap::new();
    let put = crm.put(account, person(), &fields);
    let r = tokio::time::timeout(Duration::from_secs(15), put).await;
    r.expect("A ROUND WAITS FOR EVER")
}

#[tokio::test]
async fn a_cut_answer_is_read_for_its_status_only() {
    let cut = "HTTP/1.1 200 OK\r\ncontent-length: 99\r\n\r\n{";
    assert_eq!(sent(&raw(cut).await).await, Err(Failure::NoAnswer));
    let cut = "HTTP/1.1 401 No\r\ncontent-length: 99\r\n\r\n{";
    assert_eq!(sent(&raw(cut).await).await, Err(Failure::KeyRefused));
}

#[tokio::test]
async fn a_crm_that_is_silent_or_not_there_holds_no_round() {
    let silent = raw("").await;
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let full = socket.listen(1).unwrap();
    let at = full.local_addr().unwrap();
    // Its queue is full: the next one gets no answer at all.
    let mut queue = vec![];
    let short = Duration::from_millis(200);
    while let Ok(c) = tokio::time::timeout(short, tokio::net::TcpStream::connect(at)).await {
        queue.push(c.unwrap());
    }
    let absent = HubSpot::on_loopback(at.port()).unwrap();
    let hung = async {
        let r = tokio::time::timeout(Duration::from_secs(8), sent(&absent)).await;
        r.expect("A CRM THAT IS NOT THERE IS KNOWN LATE")
    };
    let (a, b) = tokio::join!(sent(&silent), hung);
    assert_eq!((a, b), (Err(Failure::NoAnswer), Err(Failure::NoAnswer)));
}
