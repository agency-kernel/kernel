//! The gate in front of people's own calendars (ADR 049): what leaves, for whom, and what a failure says. Its settings
//! and connection on the real kernel: `crates/server/tests/calendar_gate.rs`.
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use ConnectionState::{Failing, Off, On, Testing};
use adapter_calendar::simulator::{ID, Simulator};
use adapter_calendar::{Account, Event, Failure, Gate, Reply, Service};
use kernel_api::calendar::{Calendar, CalendarEntry};
use kernel_api::connections::{Connection, ConnectionState, Connections, Outcome, ProviderDecl};
use kernel_api::secrets::{SecretValue, Secrets};
use kernel_api::{
    ActorId, ConfigKey, DateTime, PortError, PortResult, RequestCtx, Settings, TenantId, Uuid,
    targets,
};

/// Agencies whose key is their id, and whose connection reads as `first`, then as `then`.
struct Ports {
    first: (ConnectionState, i64),
    then: (ConnectionState, i64),
    reads: AtomicUsize,
    shows: &'static [&'static str],
    provider: &'static str,
    key: bool,
    reported: Mutex<Vec<(String, i64, Outcome)>>,
}

fn ports(shows: &'static [&'static str]) -> Ports {
    Ports {
        first: (On, 1),
        then: (On, 1),
        reads: AtomicUsize::new(0),
        shows,
        provider: ID,
        key: true,
        reported: Mutex::default(),
    }
}

impl Connections for &Ports {
    async fn connection(&self, _: &RequestCtx, kind: &str) -> PortResult<Option<Connection>> {
        let n = self.reads.fetch_add(1, Ordering::SeqCst);
        let (state, version) = if n == 0 { self.first } else { self.then };
        Ok(Some(Connection {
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
    async fn report(&self, _: &RequestCtx, kind: &str, version: i64, o: Outcome) -> PortResult<()> {
        self.reported
            .lock()
            .unwrap()
            .push((kind.into(), version, o));
        Ok(())
    }
}

impl Secrets for &Ports {
    async fn secret_for(&self, ctx: &RequestCtx, _: &str) -> PortResult<Option<SecretValue>> {
        Ok(self.key.then(|| SecretValue::new(ctx.tenant.to_string())))
    }
}

impl Settings for &Ports {
    async fn setting_for(
        &self,
        _: &RequestCtx,
        key: ConfigKey,
        _: &targets::Targets,
    ) -> PortResult<serde_json::Value> {
        assert_eq!(key.0, "calendar_sync.shows");
        Ok(serde_json::json!(self.shows))
    }
    async fn setting_at(
        &self,
        ctx: &RequestCtx,
        key: ConfigKey,
        _: Uuid,
    ) -> PortResult<serde_json::Value> {
        self.setting(ctx, key).await
    }
}

fn agency() -> RequestCtx {
    RequestCtx::user(TenantId(Uuid::new_v4()), ActorId(Uuid::nil()))
}

fn entry() -> CalendarEntry {
    CalendarEntry {
        key: Uuid::new_v4(),
        starts_at: DateTime::from_timestamp(1_800_000_000, 0).unwrap(),
        ends_at: DateTime::from_timestamp(1_800_003_600, 0).unwrap(),
        kind: "Tutorial".into(),
        title: Some("Maths with Ana".into()),
        place: Some("North school".into()),
        link: Some("https://app.example.test/s/1".into()),
        reminder: Some(30),
    }
}

/// What an entry becomes in an agency that shows `shows`.
async fn written(shows: &'static [&'static str]) -> Event {
    let (ports, ctx, person, e) = (ports(shows), agency(), ActorId(Uuid::new_v4()), entry());
    let calendars = Simulator::default();
    let gate = Gate::new(&ports, vec![Box::new(calendars.clone())]);
    gate.put(&ctx, person, &e).await.unwrap();
    let mut events = calendars.events(&ctx.tenant.to_string(), person);
    events.remove(&e.key).expect("written")
}

#[tokio::test]
async fn an_entry_shows_what_the_agency_chose() {
    let e = written(&[]).await;
    assert_eq!(e.summary, "Tutorial", "A TITLE NOBODY CHOSE LEFT");
    assert_eq!(e.place, None, "A PLACE NOBODY CHOSE LEFT");
    assert_eq!(
        (e.starts_at, e.ends_at),
        (entry().starts_at, entry().ends_at)
    );
    assert_eq!((e.link, e.reminder), (entry().link, Some(30)));
    let e = written(&["title"]).await;
    assert_eq!(
        (e.summary.as_str(), e.place),
        ("Tutorial: Maths with Ana", None)
    );
    let e = written(&["place"]).await;
    assert_eq!((e.summary.as_str(), e.place), ("Tutorial", entry().place));
}

#[tokio::test]
async fn an_entry_is_in_one_persons_calendar_of_one_agency() {
    let ports = ports(&[]);
    let calendars = Simulator::default();
    let gate = Gate::new(&ports, vec![Box::new(calendars.clone())]);
    let (a, b) = (agency(), agency());
    let (ana, bo) = (ActorId(Uuid::new_v4()), ActorId(Uuid::new_v4()));
    let mut e = entry();
    let held = |ctx: &RequestCtx, who| calendars.events(&ctx.tenant.to_string(), who);
    gate.put(&a, ana, &e).await.unwrap();
    assert!(held(&a, bo).is_empty(), "SOMEONE ELSE GOT THEIR SESSION");
    assert!(held(&b, ana).is_empty(), "ANOTHER AGENCY'S ACCOUNT GOT IT");
    // Moved: the same entry, at another time.
    e.starts_at += kernel_api::TimeDelta::hours(1);
    gate.put(&a, ana, &e).await.unwrap();
    assert_eq!(held(&a, ana).len(), 1, "ONE SESSION, TWO ENTRIES");
    assert_eq!(held(&a, ana)[&e.key].starts_at, e.starts_at);
    gate.remove(&b, ana, e.key).await.unwrap();
    gate.remove(&a, bo, e.key).await.unwrap();
    assert_eq!(held(&a, ana).len(), 1);
    gate.remove(&a, ana, e.key).await.unwrap();
    gate.remove(&a, ana, e.key).await.expect("gone already");
    assert!(held(&a, ana).is_empty());
}

/// Whether an entry was written, and its removal accepted, with a connection that reads as `first`, then as `then`.
async fn passes(first: (ConnectionState, i64), then: (ConnectionState, i64)) -> bool {
    let (ctx, person, e) = (agency(), ActorId(Uuid::new_v4()), entry());
    let calendars = Simulator::default();
    let ports = |shows| Ports {
        first,
        then,
        ..ports(shows)
    };
    let (one, other) = (ports(&[]), ports(&[]));
    let put = Gate::new(&one, vec![Box::new(calendars.clone())])
        .put(&ctx, person, &e)
        .await;
    let there = !calendars.events(&ctx.tenant.to_string(), person).is_empty();
    assert_eq!(there, put.is_ok());
    let gone = Gate::new(&other, vec![Box::new(calendars.clone())])
        .remove(&ctx, person, e.key)
        .await;
    assert_eq!(gone, put, "A REMOVAL AND A WRITE NEED THE SAME CONNECTION");
    let no = PortError::refused("calendar_sync.not_connected");
    assert!(there || put == Err(no));
    there
}

#[tokio::test]
async fn nothing_leaves_on_a_connection_nobody_proved() {
    assert!(passes((On, 1), (On, 1)).await);
    assert!(passes((Failing, 1), (Failing, 1)).await);
    assert!(
        !passes((Testing, 1), (Testing, 1)).await,
        "WRITTEN BEFORE THE TEST"
    );
    assert!(
        !passes((Off, 1), (Off, 1)).await,
        "WRITTEN WHILE SWITCHED OFF"
    );
    assert!(
        !passes((On, 1), (Testing, 2)).await,
        "WRITTEN WITH A KEY NOBODY TESTED"
    );
    assert!(!passes((On, 1), (Off, 1)).await, "WRITTEN AFTER THE STOP");
}

/// The simulator as another provider's calendars.
struct Other(Simulator);

impl Service for Other {
    fn declaration(&self) -> ProviderDecl {
        ProviderDecl {
            id: "other-calendar",
            ..adapter_calendar::simulator::DECLARATION
        }
    }
    fn put<'a>(&'a self, a: Account<'a>, k: Uuid, e: &'a Event) -> Reply<'a> {
        self.0.put(a, k, e)
    }
    fn remove<'a>(&'a self, a: Account<'a>, k: Uuid) -> Reply<'a> {
        self.0.remove(a, k)
    }
}

#[tokio::test]
async fn an_entry_goes_to_the_provider_the_agency_connected() {
    let (ctx, person, e) = (agency(), ActorId(Uuid::new_v4()), entry());
    let key = ctx.tenant.to_string();
    let (first, other) = (Simulator::default(), Simulator::default());
    let services = || -> Vec<Box<dyn Service>> {
        vec![Box::new(first.clone()), Box::new(Other(other.clone()))]
    };
    let to = Ports {
        provider: "other-calendar",
        ..ports(&[])
    };
    let gate = Gate::new(&to, services());
    gate.put(&ctx, person, &e).await.unwrap();
    assert!(
        first.events(&key, person).is_empty(),
        "WRITTEN AT ANOTHER PROVIDER"
    );
    assert_eq!(other.events(&key, person).len(), 1);
    let mine = ports(&[]);
    let simulated = Gate::new(&mine, services()).stamp(&ctx).await.unwrap();
    assert_ne!(
        gate.stamp(&ctx).await.unwrap(),
        simulated,
        "THE SAME FOR EVERY PROVIDER"
    );

    let no = Err(PortError::refused("calendar_sync.not_connected"));
    let unknown = Ports {
        provider: "nobody",
        ..ports(&[])
    };
    assert_eq!(
        Gate::new(&unknown, services()).put(&ctx, person, &e).await,
        no
    );
    let keyless = Ports {
        key: false,
        ..ports(&[])
    };
    let gate = Gate::new(&keyless, services());
    assert_eq!(
        gate.put(&ctx, person, &e).await,
        no,
        "WRITTEN WITHOUT A KEY"
    );
    assert_eq!(gate.remove(&ctx, person, e.key).await, no);
}

#[tokio::test]
async fn the_stamp_moves_with_what_would_be_written() {
    let stamp = async |version, shows| {
        let ports = Ports {
            first: (On, version),
            ..ports(shows)
        };
        let gate = Gate::new(&ports, vec![Box::new(Simulator::default())]);
        gate.stamp(&agency()).await.unwrap()
    };
    let first = stamp(1, &[]).await;
    assert_eq!(first, stamp(1, &[]).await);
    for (what, other) in [
        ("CONNECTION", stamp(2, &[]).await),
        ("TITLE", stamp(1, &["title"]).await),
        ("PLACE", stamp(1, &["place"]).await),
    ] {
        assert_ne!(first, other, "NOT WRITTEN AGAIN AFTER ANOTHER {what}");
    }
    for state in [Testing, Off] {
        let ports = Ports {
            first: (state, 1),
            ..ports(&[])
        };
        let gate = Gate::new(&ports, vec![Box::new(Simulator::default())]);
        let no = Err(PortError::refused("calendar_sync.not_connected"));
        assert_eq!(gate.stamp(&agency()).await, no, "A STAMP WHILE {state:?}");
    }
}

/// A provider that always fails the same way.
struct Broken(Failure);

impl Service for Broken {
    fn declaration(&self) -> ProviderDecl {
        adapter_calendar::simulator::DECLARATION
    }
    fn put<'a>(&'a self, _: Account<'a>, _: Uuid, _: &'a Event) -> Reply<'a> {
        Box::pin(async { Err(self.0) })
    }
    fn remove<'a>(&'a self, _: Account<'a>, _: Uuid) -> Reply<'a> {
        Box::pin(async { Err(self.0) })
    }
}

/// One person's trouble says nothing of the agency's connection.
#[tokio::test]
async fn a_failure_is_the_agencys_or_the_persons() {
    for (failure, code, reported) in [
        (
            Failure::KeyRefused,
            "calendar_sync.unavailable",
            Some("connection.key_refused"),
        ),
        (
            Failure::NoAnswer,
            "calendar_sync.unavailable",
            Some("connection.no_answer"),
        ),
        (Failure::Busy, "calendar_sync.unavailable", None),
        (
            Failure::PersonDisconnected,
            "calendar_sync.connect_again",
            None,
        ),
        (Failure::EntryRefused, "calendar_sync.refused", None),
    ] {
        for removal in [false, true] {
            let ports = Ports {
                first: (On, 7),
                then: (On, 7),
                ..ports(&[])
            };
            let gate = Gate::new(&ports, vec![Box::new(Broken(failure))]);
            let (ctx, who) = (agency(), ActorId(Uuid::new_v4()));
            let r = if removal {
                gate.remove(&ctx, who, Uuid::new_v4()).await
            } else {
                gate.put(&ctx, who, &entry()).await
            };
            assert!(
                r.is_err(),
                "A FAILED CALL SAYS IT WORKED, removal: {removal}"
            );
            let Err(PortError::Refused(why) | PortError::Unavailable(why)) = &r else {
                panic!("{failure:?}: {r:?}")
            };
            assert_eq!(why.code, code, "{failure:?}");
            let said = ports.reported.lock().unwrap();
            let said: Vec<&str> = said
                .iter()
                .map(|(kind, version, o)| {
                    assert_eq!(
                        (kind.as_str(), *version),
                        ("calendar", 7),
                        "REPORTED ON ANOTHER CONNECTION"
                    );
                    match o {
                        Outcome::Failed(r) => r.code.as_str(),
                        Outcome::Succeeded => "succeeded",
                    }
                })
                .collect();
            assert_eq!(
                said,
                Vec::from_iter(reported),
                "THE CONNECTION OF ALL, {failure:?}, removal: {removal}"
            );
        }
    }
    let ports = Ports {
        first: (Failing, 1),
        then: (Failing, 1),
        ..ports(&[])
    };
    let calendars = Simulator::default();
    let gate = Gate::new(&ports, vec![Box::new(calendars.clone())]);
    let person = ActorId(Uuid::new_v4());
    gate.put(&agency(), person, &entry()).await.unwrap();
    let healed = matches!(
        &ports.reported.lock().unwrap()[..],
        [(_, 1, Outcome::Succeeded)]
    );
    assert!(healed, "A CONNECTION THAT WORKS STAYS FAILING");
    calendars.disconnect(person);
    let r = gate.put(&agency(), person, &entry()).await;
    assert_eq!(r, Err(PortError::refused("calendar_sync.connect_again")));
}

#[test]
fn an_entry_prints_no_value() {
    let e = entry();
    assert_eq!(
        format!("{e:?}"),
        format!("CalendarEntry({})", e.key),
        "A TITLE IN A LOG"
    );
}
