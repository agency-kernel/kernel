//! The gate on made-up ports: which messages leave, and what each answer of a provider becomes.
use std::sync::{Arc, Mutex};

use kernel_api::{TenantId, Uuid, targets};

use super::*;
use crate::conformance::{check, sample};
use crate::wording::Template;
use simulator::{ID, Simulator};

type Read = Option<(ConnectionState, i64)>;

/// A tenant whose connection reads as `first`, then as `then`.
#[derive(Clone)]
struct Ports {
    first: Read,
    then: Read,
    reads: Arc<Mutex<usize>>,
    reports: Arc<Mutex<Vec<Outcome>>>,
}

fn ports(first: Read, then: Read) -> Ports {
    Ports {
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
            provider: ID.into(),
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
        Ok(Some(SecretValue::new("key")))
    }
}

impl Settings for Ports {
    async fn setting_for(
        &self,
        _: &RequestCtx,
        key: ConfigKey,
        _: &targets::Targets,
    ) -> PortResult<kernel_api::Json> {
        Ok(match key.0 {
            "sms.country_code" => "33".into(),
            "sms.allowed_prefixes" => vec!["+336", "+1555"].into(),
            _ => 40.into(),
        })
    }
    async fn setting_at(
        &self,
        ctx: &RequestCtx,
        key: ConfigKey,
        _: Uuid,
    ) -> PortResult<kernel_api::Json> {
        self.setting(ctx, key).await
    }
}

struct Pack;

impl Texts for Pack {
    fn template(&self, m: &Message) -> Option<Template> {
        let text = match (m.variant.as_str(), m.locale.as_deref()) {
            ("for_guardian", _) => "Your child {name}: {at}, {day}",
            (_, Some("fr")) => "Bonjour {name}",
            _ => "Hello {name}",
        };
        let dates = [("day", "%d/%m"), ("name", "%d")];
        (m.template == "message.sample").then(|| Template {
            text: text.into(),
            dates: dates.map(|(k, v)| (k.into(), v.into())).into(),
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

fn message(to: &str) -> Message {
    let mut m = sample(Environment::Production, "k1");
    m.address = Some(to.into());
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

#[tokio::test]
async fn the_agencys_own_text_goes_first_as_it_is() {
    let (g, sim) = gate(&ports(ON, ON));
    let mut m = message("06 39 98 00 12");
    m.text = Some("Hi Ana, {name} & co".into());
    g.send(&ctx(), &m).await.unwrap();
    assert_eq!(
        sim.messages("key")[0].text,
        "Hi Ana, {name} & co",
        "THE AGENCY'S OWN TEXT WAS NOT SENT AS IT IS"
    );
    m.idempotency_key = "k2".into();
    m.text = Some("x".repeat(41));
    assert_eq!(
        code(g.send(&ctx(), &m).await),
        (false, "sms.text_too_long".into()),
        "THE AGENCY'S OWN TEXT PASSED THE LONGEST LENGTH"
    );
}

#[tokio::test]
async fn the_phone_gets_the_packs_text_in_the_persons_language() {
    let (g, sim) = gate(&ports(ON, ON));
    let mut m = message("06 39 98 00 12");
    m.locale = Some("fr".into());
    m.params["name"] = "Zoé O'Neil".into();
    g.send(&ctx(), &m).await.unwrap();
    let got = &sim.messages("key")[0];
    assert_eq!(
        (got.to.as_str(), got.text.as_str()),
        ("+33639980012", "Bonjour Zoé O'Neil"),
        "THE PHONE SHOWS ANOTHER TEXT, OR ONE WRITTEN FOR A WEB PAGE"
    );
}

#[tokio::test]
async fn a_guardian_reads_the_guardians_text_with_its_date_written_out() {
    let (g, sim) = gate(&ports(ON, ON));
    let mut m = message("+33639980012");
    m.variant = "for_guardian".into();
    m.params["at"] = "17:00".into();
    m.params["day"] = "2027-03-02".into();
    g.send(&ctx(), &m).await.unwrap();
    let got = &sim.messages("key")[0].text;
    assert!(
        got.starts_with("Your child Ana"),
        "A GUARDIAN GOT ANOTHER TEXT: {got}"
    );
    assert!(
        got.ends_with(": 17:00, 02/03"),
        "A DATE IS SHOWN RAW: {got}"
    );
}

#[tokio::test]
async fn a_message_that_may_not_leave_never_reaches_the_provider() {
    let (g, sim) = gate(&ports(ON, ON));
    let mut long = message("+33639980012");
    long.params["name"] = "x".repeat(40).into();
    let mut nameless = message("+33639980012");
    nameless.template = "message.other".into();
    let mut empty = message("+33639980012");
    empty.address = None;
    for (m, want) in [
        (message("01 99 00 00 12"), "sms.number_not_allowed"),
        (empty, "sms.number_invalid"),
        (long, "sms.text_too_long"),
        (nameless, "sms.no_text"),
    ] {
        let r = g.send(&ctx(), &m).await;
        assert!(
            sim.messages("key").is_empty(),
            "A REFUSED MESSAGE LEFT: {want}"
        );
        assert_eq!(code(r), (false, want.to_string()));
    }
    let m = message("+33639980012");
    for off in [None, Some((ConnectionState::Off, 1))] {
        let (g, sim) = gate(&ports(off, off));
        let r = code(g.send(&ctx(), &m).await);
        assert!(sim.messages("key").is_empty());
        assert_eq!(
            r,
            (false, "sms.not_connected".into()),
            "A MESSAGE WAITS FOR A CONNECTION THAT IS OFF"
        );
    }
}

#[tokio::test]
async fn a_connection_changed_during_a_send_is_not_used_and_the_message_waits() {
    for (then, left) in [
        ((ConnectionState::Testing, 2), "WITH A REPLACED KEY"),
        ((ConnectionState::Off, 1), "OVER A CONNECTION JUST STOPPED"),
    ] {
        let (g, sim) = gate(&ports(ON, Some(then)));
        let r = g.send(&ctx(), &message("+33639980012")).await;
        assert!(sim.messages("key").is_empty(), "A MESSAGE LEFT {left}");
        assert_eq!(code(r), (true, "sms.connection_changed".into()));
    }
}

/// One case per answer: what the dispatcher does next, and what the connection's state learns.
#[tokio::test]
async fn each_answer_of_a_provider() {
    let failed = |c: &'static str| vec![Outcome::Failed(Reason::new(c))];
    for (answer, retried, want, reports) in [
        (Failure::NumberRefused, false, "sms.refused", vec![]),
        (
            Failure::MessageRefused,
            false,
            "sms.message_refused",
            vec![],
        ),
        (Failure::Busy, true, "sms.unavailable", vec![]),
        (
            Failure::SenderRefused,
            true,
            "sms.sender_refused",
            failed("sms.sender_refused"),
        ),
        (
            Failure::NotReached,
            true,
            "sms.unavailable",
            failed("connection.no_answer"),
        ),
        (
            Failure::KeyRefused,
            true,
            "sms.unavailable",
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
        let r = code(g.send(&ctx(), &message("+33639980012")).await);
        assert_eq!(
            r,
            (retried, want.to_string()),
            "WRONG ANSWER FOR {answer:?}"
        );
        assert_eq!(*p.reports.lock().unwrap(), reports, "{answer:?}");
        // Did it leave? Only an answer that was lost may hide a message.
        let found = g.lookup(&ctx(), "k1").await.unwrap();
        assert_eq!(found.is_some(), answer == Failure::NoAnswer);
        // While the provider cannot be asked, nobody may send again.
        sim.fail_next(Failure::NotReached);
        let asked = g.lookup(&ctx(), "k1").await;
        assert!(asked.is_err(), "A MESSAGE COULD BE SENT TWICE");
        assert_eq!(code(asked), (true, RESULT_UNKNOWN.into()));
    }
}

#[tokio::test]
async fn a_send_that_works_ends_a_failing_connection() {
    let failing = Some((ConnectionState::Failing, 1));
    let p = ports(failing, failing);
    let (g, _) = gate(&p);
    g.send(&ctx(), &message("+33639980012")).await.unwrap();
    assert_eq!(*p.reports.lock().unwrap(), vec![Outcome::Succeeded]);
}
