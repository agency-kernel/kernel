//! The gate on made-up ports: which messages leave, from whom, and what their reader sees. What each answer of a
//! provider becomes is tested with the SMS gate: the code is the same (`provider.rs`).
use kernel_api::connections::{ConnectionState, Outcome};
use kernel_api::messaging::{Environment, RESULT_UNKNOWN};
use kernel_api::{Reason, TenantId, Uuid};

use super::*;
use crate::conformance::{check_to, sample};
use crate::fakes::{ON, Ports, Read, code, ports};
use crate::wording::Template;
use simulator::{Got, ID, Simulator};

struct Pack;

impl Texts for Pack {
    fn template(&self, m: &Message) -> Option<Template> {
        let (text, subject) = match (m.template.as_str(), m.locale.as_deref()) {
            ("message.sample", Some("fr")) => (
                "Bonjour {name},\nà demain.\n\nL'équipe <R&D>",
                "Un message\nde {sender} pour {name}",
            ),
            ("message.sample", _) => ("Hello {name}", "News for {name}, {day}"),
            _ => return None,
        };
        Some(Template {
            text: text.into(),
            subject: subject.into(),
            dates: [("day".to_string(), "%d/%m".to_string())].into(),
        })
    }
}

fn from(mut p: Ports, name: &str, address: &str) -> Ports {
    p.settings = vec![
        (SENDER_NAME, name.to_string()),
        (SENDER_ADDRESS, address.to_string()),
    ];
    p
}

fn agency(read: Read) -> Ports {
    from(
        ports(ID, read, read),
        "Agence Test",
        "hello@agency.example.test",
    )
}

struct Own(Look);

impl Looks for Own {
    fn look<'a>(&'a self, _: &'a RequestCtx) -> LookFuture<'a> {
        Box::pin(async { self.0.clone() })
    }
}

fn gate(p: &Ports) -> (EmailGate<Ports>, Simulator) {
    dressed(p, Look::default())
}

fn dressed(p: &Ports, look: Look) -> (EmailGate<Ports>, Simulator) {
    let sim = Simulator::default();
    let services: Vec<Box<dyn Service<Email>>> = vec![Box::new(sim.clone())];
    let gate = EmailGate::new(p.clone(), Box::new(Pack), Box::new(Own(look)), services);
    (gate, sim)
}

fn ctx() -> RequestCtx {
    RequestCtx::system(TenantId(Uuid::nil()), kernel_api::Cause::Flow)
}

fn message(name: &str) -> Message {
    let mut m = sample(Environment::Production, "k1");
    m.address = Some("ana@example.test".into());
    m.params["name"] = name.into();
    m
}

async fn got(p: &Ports, m: &Message) -> Got {
    let (g, sim) = gate(p);
    g.send(&ctx(), m).await.unwrap();
    sim.messages("key").remove(0)
}

#[tokio::test]
async fn the_gate_conforms() {
    let (g, sim) = gate(&agency(ON));
    let broken = check_to(&g, "email", "ana@example.test").await;
    assert_eq!(broken, Vec::<String>::new());
    assert!(!sim.messages("key").is_empty());
}

#[tokio::test]
async fn the_reader_gets_the_packs_text_from_the_agencys_sender() {
    let mut m = message("Ana");
    m.locale = Some("fr".into());
    let mail = got(&agency(ON), &m).await;
    let who = ("Agence Test".into(), "hello@agency.example.test".into());
    assert_eq!(mail.from, who);
    assert_eq!(mail.to, "ana@example.test");
    assert_eq!(mail.subject, "Un message de Agence Test pour Ana");
    assert_eq!(mail.text, "Bonjour Ana,\nà demain.\n\nL'équipe <R&D>");
    m.locale = None;
    m.params["day"] = "2027-03-01".into();
    assert_eq!(got(&agency(ON), &m).await.subject, "News for Ana, 01/03");
}

#[tokio::test]
async fn the_agencys_own_text_goes_first_and_is_never_markup() {
    let mut m = message("Ana");
    m.params["day"] = "2027-03-01".into();
    m.text = Some("Hi Ana, <b>{name}</b>".into());
    let mail = got(&agency(ON), &m).await;
    assert_eq!(
        mail.text, "Hi Ana, <b>{name}</b>",
        "THE AGENCY'S OWN EMAIL TEXT WAS REPLACED"
    );
    assert!(
        mail.html
            .contains("<p>Hi Ana, &lt;b&gt;{name}&lt;/b&gt;</p>"),
        "AN AGENCY'S TEXT BECAME MARKUP: {}",
        mail.html
    );
    assert_eq!(mail.subject, "News for Ana, 01/03");
}

/// An answer goes to the person the step names; one that is no plain address is left out, and the message still leaves.
#[tokio::test]
async fn an_answer_goes_where_the_message_says() {
    let mut m = message("Ana");
    assert_eq!(
        got(&agency(ON), &m).await.reply_to,
        None,
        "AN ANSWER GOES ELSEWHERE"
    );
    for (reply_to, want) in [
        ("cy@example.test", Some("cy@example.test")),
        ("cy@example.test\r\nBcc: bob@example.test", None),
    ] {
        m.reply_to = Some(reply_to.into());
        let mail = got(&agency(ON), &m).await;
        assert_eq!(mail.reply_to.as_deref(), want, "AN ANSWER GOES ELSEWHERE");
        assert_eq!(mail.to, "ana@example.test");
    }
}

#[tokio::test]
async fn a_value_of_a_record_is_never_markup_or_a_header() {
    let mut m = message("<a href='x'>A</a>\r\nBcc: bob@example.test");
    m.locale = Some("fr".into());
    let mail = got(&agency(ON), &m).await;
    let want = "<!doctype html><html><body><p>Bonjour &lt;a href=&#39;x&#39;&gt;A&lt;/a&gt;  Bcc: bob@example.test,<br>\
                à demain.</p><p>L&#39;équipe &lt;R&amp;D&gt;</p></body></html>";
    assert_eq!(mail.html, want, "A VALUE BECAME MARKUP");
    let two = from(
        agency(ON),
        "Agence\r\nBcc: bob@example.test",
        "hello@agency.example.test",
    );
    let name = got(&two, &m).await.from.0;
    assert_eq!(
        name, "Agence Bcc: bob@example.test",
        "A NAME ADDED A HEADER"
    );
}

/// The text of the pack itself may have several lines; its subject is one.
#[test]
fn a_subject_is_one_line() {
    assert_eq!(
        one_line(" a\r\nb\u{2028}c\td "),
        "a b c d",
        "A SUBJECT HAS A SECOND LINE"
    );
}

#[tokio::test]
async fn a_message_that_may_not_leave_never_reaches_the_provider() {
    let (g, sim) = gate(&agency(ON));
    let mut two = message("Ana");
    two.address = Some("ana@example.test, bob@example.test".into());
    let mut nobody = message("Ana");
    nobody.address = None;
    let mut nameless = message("Ana");
    nameless.template = "message.other".into();
    for (m, want) in [
        (two, "email.address_invalid"),
        (nobody, "email.address_invalid"),
        (nameless, "email.no_text"),
    ] {
        let r = g.send(&ctx(), &m).await;
        assert!(
            sim.messages("key").is_empty(),
            "A REFUSED MESSAGE LEFT: {want}"
        );
        assert_eq!(code(r), (false, want.to_string()));
    }
    for off in [None, Some((ConnectionState::Off, 1))] {
        let (g, sim) = gate(&agency(off));
        let r = code(g.send(&ctx(), &message("Ana")).await);
        assert!(sim.messages("key").is_empty());
        assert_eq!(r, (false, "email.not_connected".into()));
    }
}

/// It stays in the outbox until the agency corrects its connection, which says why it fails.
#[tokio::test]
async fn a_sender_that_is_no_address_stops_the_connection_not_the_message() {
    let p = from(agency(ON), "Agence Test", "agency");
    let (g, sim) = gate(&p);
    let r = g.send(&ctx(), &message("Ana")).await;
    assert!(sim.messages("key").is_empty());
    assert_eq!(code(r), (true, "email.sender_refused".into()));
    let want = vec![Outcome::Failed(Reason::new("connection.sender_refused"))];
    assert_eq!(
        *p.reports.lock().unwrap(),
        want,
        "NOBODY LEARNS WHY EMAIL STOPPED"
    );
}

#[tokio::test]
async fn a_lost_answer_is_asked_for() {
    let (g, sim) = gate(&agency(ON));
    sim.fail_next(Failure::NoAnswer);
    let r = g.send(&ctx(), &message("Ana")).await;
    assert_eq!(code(r), (true, RESULT_UNKNOWN.into()));
    assert!(g.lookup(&ctx(), "k1").await.unwrap().is_some());
}

/// Final, and no fault of the connection: the agency is told what to name.
#[tokio::test]
async fn a_message_without_a_template_is_refused_with_its_own_reason() {
    let p = agency(ON);
    let (g, sim) = gate(&p);
    sim.fail_next(Failure::NoTemplate);
    let r = code(g.send(&ctx(), &message("Ana")).await);
    let want = (false, "email.no_template".to_string());
    assert_eq!(r, want, "NOBODY LEARNS THAT A TEMPLATE IS MISSING");
    assert!(p.reports.lock().unwrap().is_empty());
}

/// A provider that writes messages itself gets the agency's template of this message, not of another.
#[tokio::test]
async fn a_message_carries_the_providers_template_the_agency_named_for_it() {
    let mail = got(&agency(ON), &message("Ana")).await;
    let want = Some("22");
    assert_eq!(mail.template.as_deref(), want, "ANOTHER MESSAGE'S TEMPLATE");
}

/// The agency's logo, colour and own line stand around the text, and none of them can carry markup.
#[tokio::test]
async fn an_email_has_the_agencys_look() {
    let logo = Logo {
        mime: "image/png",
        bytes: vec![1, 2, 3],
    };
    let mut look = Look {
        colour: Some("#0f5e5a".into()),
        logo: Some(logo.clone()),
        logo_left_out: false,
        footer: Some("Agence <Test>, Paris".into()),
    };
    let send = async |look: &Look| {
        let named = from(agency(ON), "Agence \"Test\"", "hello@agency.example.test");
        let (g, sim) = dressed(&named, look.clone());
        g.send(&ctx(), &message("Ana")).await.unwrap();
        sim.messages("key").remove(0)
    };
    let mail = send(&look).await;
    assert_eq!(mail.logo, Some(logo), "THE LOGO IS NOT SENT");
    let html = &mail.html;
    let picture = "<img src=\"cid:logo@agency.example.test\" alt=\"Agence &quot;Test&quot;\"";
    assert!(html.contains(picture), "NO LOGO SHOWN: {html}");
    assert!(html.contains("solid #0f5e5a;"), "NOT ITS COLOUR: {html}");
    assert!(html.contains("<p>Hello Ana</p>"), "{html}");
    let foot = html.contains(">Agence &lt;Test&gt;, Paris<");
    assert!(foot, "NOT ITS OWN LINE, or as markup: {html}");
    assert!(
        !html.contains("http"),
        "AN OUTSIDE ADDRESS tells who opened it"
    );
    assert_eq!(
        mail.text, "Hello Ana\n\nAgence <Test>, Paris",
        "NOT IN THE TEXT PART"
    );

    // Without a logo, its name; and a colour is a colour.
    look.logo = None;
    look.colour = Some("#fff\"><script>".into());
    let mail = send(&look).await;
    let name = "<strong>Agence &quot;Test&quot;</strong>";
    assert!(
        mail.html.contains(name),
        "NO NAME for a logo: {}",
        mail.html
    );
    assert!(!mail.html.contains("script"), "A COLOUR BECAME MARKUP");
    look.colour = Some("#fff".into());
    let short = send(&look).await.html;
    assert!(!short.contains("solid"), "A COLOUR NOT EVERY MAILBOX READS");
    let left_out = Look {
        logo_left_out: true,
        ..Look::default()
    };
    let html = send(&left_out).await.html;
    assert!(html.contains(name), "NO NAME for a logo left out: {html}");
    let bare = send(&Look::default()).await;
    let plain = "<!doctype html><html><body><p>Hello Ana</p></body></html>";
    assert_eq!(
        (bare.html.as_str(), bare.text.as_str()),
        (plain, "Hello Ana")
    );
}
