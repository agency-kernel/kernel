//! The push gate on made-up ports: which pushes leave, what they say, and what each answer of a provider becomes.
use std::sync::{Arc, Mutex};

use kernel_api::messaging::Environment;
use kernel_api::{TenantId, Uuid};

use super::*;
use crate::conformance::{check, sample};
use crate::wording::Template;
use simulator::{ID, Simulator};

type Read = Option<(ConnectionState, i64)>;

/// A tenant whose connection reads as `first`, then as `then`.
#[derive(Clone)]
struct Ports {
    provider: &'static str,
    first: Read,
    then: Read,
    reads: Arc<Mutex<usize>>,
    reports: Arc<Mutex<Vec<Outcome>>>,
}

fn ports(first: Read, then: Read) -> Ports {
    Ports {
        provider: ID,
        first,
        then,
        reads: Arc::default(),
        reports: Arc::default(),
    }
}

impl Connections for Ports {
    async fn connection(&self, _: &RequestCtx, kind: &str) -> PortResult<Option<Connection>> {
        let mut n = self.reads.lock().unwrap();
        *n += 1;
        let read = if *n % 2 == 1 { self.first } else { self.then };
        Ok(read.map(|(state, version)| Connection {
            kind: kind.into(),
            provider: self.provider.into(),
            state,
            version,
            settings: Default::default(),
        }))
    }
    async fn connections(&self, _: &RequestCtx) -> PortResult<Vec<Connection>> {
        Ok(vec![])
    }
    async fn report(&self, _: &RequestCtx, _: &str, _: i64, o: Outcome) -> PortResult<()> {
        self.reports.lock().unwrap().push(o);
        Ok(())
    }
}

impl Secrets for Ports {
    async fn secret_for(&self, _: &RequestCtx, _: &str) -> PortResult<Option<SecretValue>> {
        Ok(None)
    }
}

struct Pack;

impl Texts for Pack {
    fn template(&self, m: &Message) -> Option<Template> {
        let text = match m.locale.as_deref() {
            Some("fr") => "Bonjour {name}",
            _ => "Hello {name}",
        };
        (m.template == "message.sample").then(|| Template {
            text: text.into(),
            subject: String::new(),
            dates: Default::default(),
        })
    }
}

const ON: Read = Some((ConnectionState::On, 1));

fn gate(p: &Ports) -> (Gate<Ports>, Simulator) {
    let sim = Simulator::default();
    let gate = Gate::new(p.clone(), Box::new(Pack), vec![Box::new(sim.clone())]);
    (gate, sim)
}

fn ctx() -> RequestCtx {
    RequestCtx::system(TenantId(Uuid::nil()), kernel_api::Cause::Flow)
}

fn message(token: &str) -> Message {
    let mut m = sample(Environment::Production, "k1");
    m.channel = KIND.into();
    m.address = Some(token.into());
    m.params["name"] = "Ana".into();
    m
}

fn code<T: std::fmt::Debug>(r: PortResult<T>) -> (bool, String) {
    let e = r.expect_err("an error");
    (matches!(e, PortError::Unavailable(_)), e.reason().code)
}

#[tokio::test]
async fn the_gate_conforms() {
    for state in [
        ConnectionState::On,
        ConnectionState::Failing,
        ConnectionState::Testing,
    ] {
        let read = Some((state, 1));
        let (g, _) = gate(&ports(read, read));
        assert_eq!(check(&g).await, Vec::<String>::new());
    }
}

/// ADR 045 decision 5: the agency's name is the title (a template's name is staff wording), the pack's text in the
/// reader's language or the agency's own is the body, and the delivery id goes with them. Without a name, no title:
/// the phone shows the app's.
#[tokio::test]
async fn the_phone_shows_the_agencys_name_and_the_text_in_the_persons_language() {
    let (g, sim) = gate(&ports(ON, ON));
    let mut m = message("tok-1");
    m.locale = Some("fr".into());
    m.sender_name = Some("The agency".into());
    g.send(&ctx(), &m).await.unwrap();
    let got = &sim.sent()[0];
    assert_eq!(
        (got.token.as_str(), got.title.as_str(), got.text.as_str()),
        ("tok-1", "The agency", "Bonjour Ana"),
        "PUSH: THE PHONE SHOWS ANOTHER TITLE OR TEXT"
    );
    assert_eq!(got.delivery, m.delivery.to_string());
    let mut own = message("tok-1");
    own.idempotency_key = "k2".into();
    own.sender_name = None;
    own.text = Some("Hi {name}".into());
    g.send(&ctx(), &own).await.unwrap();
    let got = &sim.sent()[1];
    assert_eq!(
        (got.title.as_str(), got.text.as_str()),
        ("", "Hi {name}"),
        "PUSH: A TITLE CAME FROM SOMEWHERE ELSE"
    );
}

/// A second provider under another id, for the choice by connection.
struct Named(&'static str, Simulator);

impl Service for Named {
    fn declaration(&self) -> kernel_api::connections::ProviderDecl {
        let mut d = simulator::DECLARATION;
        d.id = self.0;
        d
    }
    fn send<'a>(&'a self, line: Line<'a>, push: &'a Push<'a>) -> Reply<'a, String> {
        self.1.send(line, push)
    }
    fn find<'a>(&'a self, line: Line<'a>, key: &'a str) -> Reply<'a, Option<String>> {
        self.1.find(line, key)
    }
}

/// The push goes to the provider the tenant's connection names, never another; an unknown one is not connected.
#[tokio::test]
async fn the_push_goes_to_the_provider_the_connection_names() {
    let (first, second) = (Simulator::default(), Simulator::default());
    let services = |p: &Ports| {
        let s: Vec<Box<dyn Service>> = vec![
            Box::new(Named("first", first.clone())),
            Box::new(Named("second", second.clone())),
        ];
        Gate::new(p.clone(), Box::new(Pack), s)
    };
    let mut p = ports(ON, ON);
    p.provider = "second";
    services(&p).send(&ctx(), &message("tok-1")).await.unwrap();
    assert_eq!(
        (first.sent().len(), second.sent().len()),
        (0, 1),
        "PUSH: ANOTHER SERVICE THAN THE CONNECTION'S GOT THE PUSH"
    );
    p.provider = "unknown";
    let r = services(&p).send(&ctx(), &message("tok-1")).await;
    let r = r.err().map(|e| e.reason().code);
    assert_eq!(
        r.as_deref(),
        Some("push.not_connected"),
        "PUSH: AN UNKNOWN SERVICE WAS USED"
    );
    assert_eq!(first.sent().len() + second.sent().len(), 1);
}

/// "Did it leave?" says nothing of the connection: a failing one stays failing until a send works.
#[tokio::test]
async fn a_lookup_never_lifts_a_failing_connection() {
    let failing = Some((ConnectionState::Failing, 1));
    let p = ports(failing, failing);
    let (g, sim) = gate(&p);
    sim.fail_next(Failure::NoAnswer);
    let _ = g.send(&ctx(), &message("tok-1")).await;
    p.reports.lock().unwrap().clear();
    assert!(g.lookup(&ctx(), "k1").await.unwrap().is_some());
    let learnt = p.reports.lock().unwrap().clone();
    assert_eq!(learnt, vec![], "PUSH: A LOOKUP LIFTED A FAILING CONNECTION");
}

#[tokio::test]
async fn a_push_that_may_not_leave_never_reaches_the_provider() {
    let (g, sim) = gate(&ports(ON, ON));
    let mut tokenless = message("tok-1");
    tokenless.address = None;
    let mut nameless = message("tok-1");
    nameless.template = "message.other".into();
    let mut test = message("tok-1");
    test.environment = Environment::Test;
    for (m, want) in [
        (tokenless, "messaging.address_missing"),
        (nameless, "messaging.no_variant"),
        (test, "messaging.live_outside_production"),
    ] {
        let r = g.send(&ctx(), &m).await;
        assert!(sim.sent().is_empty(), "PUSH: A REFUSED PUSH LEFT: {want}");
        assert_eq!(code(r), (false, want.to_string()));
    }
    for off in [None, Some((ConnectionState::Off, 1))] {
        let (g, sim) = gate(&ports(off, off));
        let r = code(g.send(&ctx(), &message("tok-1")).await);
        assert!(sim.sent().is_empty());
        assert_eq!(
            r,
            (false, "push.not_connected".into()),
            "PUSH: A PUSH LEFT WITHOUT A CONNECTION"
        );
    }
}

#[tokio::test]
async fn a_connection_changed_during_a_send_is_not_used_and_the_push_waits() {
    for then in [(ConnectionState::Testing, 2), (ConnectionState::Off, 1)] {
        let (g, sim) = gate(&ports(ON, Some(then)));
        let r = g.send(&ctx(), &message("tok-1")).await;
        assert!(
            sim.sent().is_empty(),
            "PUSH: A PUSH LEFT OVER A CHANGED CONNECTION"
        );
        assert_eq!(code(r), (true, "messaging.provider_unavailable".into()));
    }
}

/// One case per answer: what the dispatcher does next, and what the connection's state learns. A gone device says
/// nothing of the connection (ADR 045 decision 4).
#[tokio::test]
async fn each_answer_of_a_provider() {
    let failed = |c: &'static str| vec![Outcome::Failed(Reason::new(c))];
    for (answer, retried, want, reports) in [
        (Failure::DeviceGone, false, DEVICE_GONE, vec![]),
        (
            Failure::Refused,
            false,
            "messaging.provider_refused",
            vec![],
        ),
        (
            Failure::Busy,
            true,
            "messaging.provider_unavailable",
            vec![],
        ),
        (
            Failure::NotReached,
            true,
            "messaging.provider_unavailable",
            failed("connection.no_answer"),
        ),
        (
            Failure::KeyRefused,
            true,
            "messaging.provider_unavailable",
            failed("connection.key_refused"),
        ),
        (
            Failure::NoAnswer,
            true,
            RESULT_UNKNOWN,
            failed("connection.no_answer"),
        ),
    ] {
        let p = ports(ON, ON);
        let (g, sim) = gate(&p);
        sim.fail_next(answer);
        let r = code(g.send(&ctx(), &message("tok-1")).await);
        assert_eq!(
            r,
            (retried, want.to_string()),
            "PUSH: WRONG ANSWER FOR {answer:?}"
        );
        let learnt = p.reports.lock().unwrap().clone();
        assert_eq!(
            learnt, reports,
            "PUSH: THE CONNECTION LEARNT A WRONG STATE FOR {answer:?}"
        );
        let found = g.lookup(&ctx(), "k1").await.unwrap();
        assert_eq!(found.is_some(), answer == Failure::NoAnswer);
    }
}

/// A token the phone gave up is refused as gone, for good; other tokens still go, once per key.
#[tokio::test]
async fn the_simulator_refuses_a_token_the_phone_gave_up() {
    let (g, sim) = gate(&ports(ON, ON));
    sim.forget("tok-gone");
    for _ in 0..2 {
        let r = g.send(&ctx(), &message("tok-gone")).await;
        let r = r.err().map(|e| e.reason().code);
        assert_eq!(
            r.as_deref(),
            Some(DEVICE_GONE),
            "PUSH: A GONE TOKEN WAS SENT"
        );
    }
    let live = message("tok-live");
    g.send(&ctx(), &live).await.unwrap();
    g.send(&ctx(), &live).await.unwrap();
    assert_eq!(sim.sent().len(), 1);
}
