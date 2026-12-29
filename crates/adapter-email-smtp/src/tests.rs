//! The SMTP adapter against a fake mail server on this machine, with a certificate made for the run: what is said, in
//! which order, and what each answer becomes. Nothing here reaches another machine.
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use adapter_channels::email::{
    Address, Email, Failure, Line, Logo, SENDER_ADDRESS, SENDER_NAME, Service,
};
use kernel_api::connections::SettingValue;
use kernel_api::secrets::SecretValue;
use lettre::transport::smtp::client::Certificate;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::pki_types::PrivateKeyDer;

use super::{HOST, LIMIT, PORT, Smtp, USER};

const NAME: &str = "smtp.example.test";
/// A public address, for the rule to read. Never contacted: [`Net::route`] leads to the fake.
const PUBLIC: &str = "8.8.8.8:465";
/// In place of an answer: the server keeps the line open and says nothing more.
const STALLS: &str = "stalls";

/// The network of a test: what every name resolves to, before the rule, and the one server any address leads to, after
/// it.
pub(super) struct Net {
    names: Vec<SocketAddr>,
    at: SocketAddr,
    pub(super) trusted: Certificate,
}

impl Net {
    pub(super) fn route(&self, _: Vec<SocketAddr>) -> Vec<SocketAddr> {
        vec![self.at]
    }
}

impl Smtp {
    pub(super) async fn resolve(&self, _: &str, _: u16) -> Result<Vec<SocketAddr>, Failure> {
        Ok(self.net.names.clone())
    }
}

/// What the server says to a command that starts with `.0`, in place of its usual answer; empty: it hangs up.
type Odd = (&'static str, &'static str);

#[derive(Clone)]
struct Fake {
    at: SocketAddr,
    trusted: Certificate,
    /// Every line it got, marked when it came in the clear.
    said: Arc<Mutex<Vec<String>>>,
}

struct Server {
    said: Arc<Mutex<Vec<String>>>,
    odd: Option<Odd>,
    starttls: bool,
}

impl Server {
    /// One conversation; `true` when the client asks for TLS.
    async fn talk<S: AsyncRead + AsyncWrite + Unpin>(&self, s: &mut S, clear: bool) -> bool {
        let mut s = BufReader::new(s);
        let (mut line, mut content) = (String::new(), false);
        loop {
            line.clear();
            if s.read_line(&mut line).await.unwrap_or(0) == 0 {
                return false;
            }
            let l = line.trim_end();
            let mark = if clear { "clear: " } else { "" };
            self.said.lock().unwrap().push(format!("{mark}{l}"));
            if content && l != "." {
                continue;
            }
            let answer = match self.odd {
                Some((start, a)) if l.starts_with(start) => a,
                _ if l.starts_with("EHLO") && self.starttls => {
                    "250-fake\r\n250-STARTTLS\r\n250 AUTH PLAIN"
                }
                _ if l.starts_with("EHLO") => "250-fake\r\n250 AUTH PLAIN",
                _ if l.starts_with("AUTH") => "235 ok",
                _ if l.starts_with("DATA") => "354 go",
                _ if l.starts_with("STARTTLS") => "220 go",
                _ => "250 ok",
            };
            content = l.starts_with("DATA") && answer.starts_with('3');
            if answer.is_empty() {
                return false;
            }
            if answer == STALLS {
                std::future::pending::<()>().await;
            }
            let bytes = format!("{answer}\r\n");
            let sent = s.get_mut().write_all(bytes.as_bytes());
            if sent.await.is_err() || s.get_mut().flush().await.is_err() {
                return false;
            }
            if l.starts_with("STARTTLS") && answer.starts_with('2') {
                return true;
            }
        }
    }
}

/// A mail server for `name`: TLS from the first byte (`at_once`) or by STARTTLS.
async fn fake(name: &str, at_once: bool, odd: Option<Odd>) -> Fake {
    let own = rcgen::generate_simple_self_signed([name.to_string()]).unwrap();
    let key = PrivateKeyDer::Pkcs8(own.signing_key.serialize_der().into());
    let tls = ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(vec![own.cert.der().clone()], key)
        .unwrap();
    let tls = TlsAcceptor::from(Arc::new(tls));
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let f = Fake {
        at: l.local_addr().unwrap(),
        trusted: Certificate::from_der(own.cert.der().to_vec()).unwrap(),
        said: Arc::default(),
    };
    let server = Server {
        said: f.said.clone(),
        odd,
        starttls: !at_once,
    };
    tokio::spawn(async move {
        while let Ok((mut tcp, _)) = l.accept().await {
            if !at_once {
                let _ = tcp.write_all(b"220 fake\r\n").await;
                if !server.talk(&mut tcp, true).await {
                    continue;
                }
            }
            let Ok(mut s) = tls.accept(tcp).await else {
                continue;
            };
            if at_once {
                let _ = s.write_all(b"220 fake\r\n").await;
                let _ = s.flush().await;
            }
            server.talk(&mut s, false).await;
        }
    });
    f
}

/// The real adapter and the real rule for addresses, over a network where names resolve to `names`.
fn over(f: &Fake, names: &[&str]) -> Smtp {
    Smtp {
        before: LIMIT,
        message: LIMIT,
        net: Net {
            names: names.iter().map(|a| a.parse().unwrap()).collect(),
            at: f.at,
            trusted: f.trusted.clone(),
        },
    }
}

fn smtp(f: &Fake) -> Smtp {
    over(f, &[PUBLIC])
}

async fn send_to(s: &Smtp, host: &str, port: i64) -> Result<String, Failure> {
    let text = |v: &str| SettingValue::Text(v.into());
    let settings = BTreeMap::from([
        (HOST.to_string(), text(host)),
        (PORT.to_string(), SettingValue::Int(port)),
        (USER.to_string(), text("agency")),
        (SENDER_NAME.to_string(), text("Agence Été")),
        (
            SENDER_ADDRESS.to_string(),
            text("hello@agency.example.test"),
        ),
    ]);
    let key = SecretValue::new("secret");
    let line = Line {
        settings: &settings,
        key: &key,
    };
    let mail = Email {
        key: "outbox-row-1".into(),
        from_name: "Agence, Été".into(),
        from: Address::parse("hello@agency.example.test").unwrap(),
        to: Address::parse("ana@example.test").unwrap(),
        reply_to: Address::parse("cy@example.test"),
        subject: "Séance à 17:00".into(),
        text: "Bonjour\n.\nQUIT\nà demain".into(),
        html: "<p>Bonjour</p>".into(),
        template: None,
        logo: Some(Logo {
            mime: "image/png",
            bytes: b"\x89PNG picture".to_vec(),
        }),
    };
    s.send(line, &mail).await
}

fn said(f: &Fake) -> Vec<String> {
    f.said.lock().unwrap().clone()
}

#[tokio::test]
async fn one_message_over_tls_on_either_kind_of_port() {
    for (port, at_once) in [(465, true), (587, false)] {
        let f = fake(NAME, at_once, None).await;
        let id = send_to(&smtp(&f), NAME, port).await.unwrap();
        let said = said(&f);
        let clear: Vec<_> = said.iter().filter(|l| l.starts_with("clear: ")).collect();
        let want: &[&str] = if at_once {
            &[]
        } else {
            &["clear: EHLO agency.example.test", "clear: STARTTLS"]
        };
        assert_eq!(clear, want, "SOMETHING LEFT IN THE CLEAR");
        let own: Vec<_> = said.iter().filter(|l| !l.starts_with("clear: ")).collect();
        assert_eq!(own[0], "EHLO agency.example.test");
        // `\0agency\0secret`
        assert_eq!(own[1], "AUTH PLAIN AGFnZW5jeQBzZWNyZXQ=");
        assert_eq!(own[2], "MAIL FROM:<hello@agency.example.test>");
        assert_eq!(own[3], "RCPT TO:<ana@example.test>");
        assert_eq!(own[4], "DATA");
        let head = said.join("\n");
        assert!(head.contains(&format!("Message-ID: {id}")), "{head}");
        assert!(head.contains("\nTo: ana@example.test"));
        assert!(
            head.contains("\nReply-To: cy@example.test"),
            "NO REPLY ADDRESS"
        );
        assert!(head.contains("multipart/alternative") && head.contains("<p>Bonjour</p>"));
        for (part, why) in [
            ("multipart/related", "THE LOGO IS NOT IN THE MESSAGE"),
            ("Content-Type: image/png", "THE LOGO IS NOT IN THE MESSAGE"),
            (
                "Content-ID: <logo@agency.example.test>",
                "THE LOGO HAS NO NAME",
            ),
            ("Content-Disposition: inline\n", "THE LOGO IS AN ATTACHMENT"),
            // base64 of the picture, and the text part's last line.
            ("iVBORyBwaWN0dXJl", "ANOTHER PICTURE"),
            ("demain", "NO TEXT PART beside a logo"),
        ] {
            assert!(head.contains(part), "{why}: {head}");
        }
        // The text's own dot does not end the message.
        assert_eq!(said.iter().filter(|l| *l == ".").count(), 1);
        assert!(!id.contains("outbox"), "OUR KEY LEFT WITH THE MESSAGE");
        // Another try is the same message to a mailbox.
        assert_eq!(send_to(&smtp(&f), NAME, port).await.unwrap(), id);
    }
}

#[tokio::test]
async fn no_password_without_tls_to_the_server_named() {
    // A server that offers none, one that says no, and one with another's certificate.
    let bare = fake(NAME, false, Some(("EHLO", "250-fake\r\n250 AUTH PLAIN"))).await;
    let refuses = fake(NAME, false, Some(("STARTTLS", "454 no"))).await;
    let other = fake("other.example.test", false, None).await;
    for f in [bare, refuses, other] {
        let r = send_to(&smtp(&f), NAME, 587).await;
        let heard = said(&f).join("\n");
        assert!(!heard.contains("AUTH"), "A PASSWORD LEFT: {heard}");
        assert_eq!(r, Err(Failure::NotReached));
    }
    // The right name, signed by nobody it trusts: whoever sits in between can make one.
    for (port, at_once) in [(465, true), (587, false)] {
        let f = fake(NAME, at_once, None).await;
        let mut s = smtp(&f);
        s.net.trusted = fake(NAME, at_once, None).await.trusted;
        let r = send_to(&s, NAME, port).await;
        let heard = said(&f).join("\n");
        assert!(
            !heard.contains("AUTH"),
            "A PASSWORD LEFT TO AN UNKNOWN CERTIFICATE: {heard}"
        );
        assert!(r.is_err(), "{r:?}");
    }
}

#[tokio::test]
async fn a_private_address_or_another_port_is_never_reached() {
    let f = fake(NAME, true, None).await;
    // Alone, and with a public one before or after it.
    for inside in [
        "127.0.0.1:465",
        "10.0.0.5:465",
        "172.16.0.1:465",
        "192.168.1.1:465",
        "169.254.169.254:465",
        "0.0.0.0:465",
        "100.64.0.1:465",
        "224.0.0.1:465",
        "[::1]:465",
        "[fe80::1]:465",
        "[fd00::1]:465",
        "[ff02::1]:465",
        "[::ffff:127.0.0.1]:465",
        "[64:ff9b::a00:5]:465",
    ] {
        for names in [vec![PUBLIC, inside], vec![inside, PUBLIC], vec![inside]] {
            let r = send_to(&over(&f, &names), NAME, 465).await;
            assert!(
                said(&f).is_empty(),
                "A NAME WITH A PRIVATE ADDRESS WAS USED: {names:?}"
            );
            assert_eq!(r, Err(Failure::NotReached));
        }
    }
    assert!(send_to(&smtp(&f), NAME, 465).await.is_ok());
    // Asked in the clear, this one hears whoever comes.
    let f = fake(NAME, false, None).await;
    for (host, port) in [
        ("intranet", 587),
        ("mail.internal", 587),
        ("127.0.0.1", 587),
        ("[::1]", 587),
        ("169.254.169.254", 587),
        ("0x7f.1", 587),
        (NAME, 5432),
        (NAME, 0),
        (NAME, 465 + 65536),
    ] {
        let r = send_to(&smtp(&f), host, port).await;
        assert!(said(&f).is_empty(), "REACHED {host}:{port}");
        assert_eq!(r, Err(Failure::NotReached));
    }
}

/// One case per answer. Before the message is written nothing left; after, only a clear no means that.
#[tokio::test]
async fn each_answer() {
    for (odd, want) in [
        (("AUTH", "535 5.7.8 bad secret"), Failure::KeyRefused),
        (("AUTH", "454 later"), Failure::Busy),
        (("MAIL", "550 not yours"), Failure::SenderRefused),
        (
            ("RCPT", "550 5.1.1 ana@example.test unknown"),
            Failure::AddressRefused,
        ),
        (("RCPT", "450 later"), Failure::Busy),
        (("RCPT", "421 bye"), Failure::Busy),
        (("RCPT", ""), Failure::NotReached),
        (("DATA", "554 no"), Failure::MessageRefused),
        (("DATA", ""), Failure::NotReached),
        ((".", "554 spam"), Failure::MessageRefused),
        ((".", "451 later"), Failure::Busy),
        ((".", ""), Failure::NoAnswer),
        ((".", "what"), Failure::NoAnswer),
        (("DATA", STALLS), Failure::NotReached),
        ((".", STALLS), Failure::NoAnswer),
    ] {
        let f = fake(NAME, true, Some(odd)).await;
        let mut s = smtp(&f);
        // Only the wait under test is short: a slow machine changes neither meaning.
        let short = Duration::from_millis(200);
        match odd {
            ("DATA", STALLS) => s.before = short,
            (_, STALLS) => s.message = short,
            _ => {}
        }
        let r = send_to(&s, NAME, 465).await;
        if want == Failure::NoAnswer {
            assert_eq!(
                r,
                Err(want),
                "A MESSAGE THAT MAY HAVE LEFT WOULD LEAVE AGAIN: {odd:?}"
            );
        }
        assert_eq!(r, Err(want), "WRONG MEANING OF {odd:?}");
    }
}

#[tokio::test]
async fn it_never_claims_to_know_what_became_of_a_message() {
    let f = fake(NAME, true, None).await;
    let key = SecretValue::new("secret");
    let line = Line {
        settings: &BTreeMap::new(),
        key: &key,
    };
    assert_eq!(smtp(&f).find(line, "k1").await, Err(Failure::CannotTell));
}
