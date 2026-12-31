//! Calendars that call nothing: for demonstrations and tests. They are kept in memory, one for each person of an
//! account.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};

use kernel_api::connections::{Connection, ConnectionTester, Outcome, ProviderDecl, Tested, Trial};
use kernel_api::secrets::OpenedSecrets;
use kernel_api::{ActorId, ConfigKey, Reason, Uuid};

use crate::service::{Account, Event, Failure, Reply, Service};

pub const ID: &str = "calendar-simulator";
pub const KEY: ConfigKey = ConfigKey("calendar_sync.simulator_key");

/// The key whose test fails, to show a refused one.
pub const REFUSED_KEY: &str = "refused";

pub const DECLARATION: ProviderDecl = ProviderDecl {
    kind: crate::KIND,
    id: ID,
    settings: &[],
    secrets: &[KEY.0],
    hosts: &[],
    templates: None,
};

pub type Events = BTreeMap<Uuid, Event>;

#[derive(Default)]
struct Calendars {
    /// By the account's key and the person.
    events: BTreeMap<(String, Uuid), Events>,
    disconnected: BTreeSet<Uuid>,
}

/// Clones share the calendars. No `Debug`: it holds personal values.
#[derive(Default, Clone)]
pub struct Simulator(Arc<Mutex<Calendars>>);

impl Simulator {
    /// What the calendar of `person` holds, in the account of `key`.
    pub fn events(&self, key: &str, person: ActorId) -> Events {
        let all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let of = all.events.get(&(key.to_string(), person.0));
        of.cloned().unwrap_or_default()
    }

    /// As when `person` takes their yes back at the provider.
    pub fn disconnect(&self, person: ActorId) {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.disconnected.insert(person.0);
    }

    fn change(&self, account: &Account<'_>, f: impl FnOnce(&mut Events)) -> Reply<'static> {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let of = (account.key.expose().to_string(), account.person.0);
        if all.disconnected.contains(&of.1) {
            return Box::pin(async { Err(Failure::PersonDisconnected) });
        }
        f(all.events.entry(of).or_default());
        Box::pin(async { Ok(()) })
    }
}

impl Service for Simulator {
    fn declaration(&self) -> ProviderDecl {
        DECLARATION
    }

    fn put<'a>(&'a self, account: Account<'a>, key: Uuid, event: &'a Event) -> Reply<'a> {
        self.change(&account, |events| {
            events.insert(key, event.clone());
        })
    }

    fn remove<'a>(&'a self, account: Account<'a>, key: Uuid) -> Reply<'a> {
        self.change(&account, |events| {
            events.remove(&key);
        })
    }
}

impl ConnectionTester for Simulator {
    fn provider(&self) -> &'static str {
        ID
    }

    fn test<'a>(
        &'a self,
        _: &'a Connection,
        secrets: &'a OpenedSecrets,
        _: Option<&'a Trial>,
    ) -> Tested<'a> {
        let key = secrets.get(KEY.0).map(|k| k.expose());
        let outcome = match key {
            Some(k) if k != REFUSED_KEY => Outcome::Succeeded,
            _ => Outcome::Failed(Reason::new("connection.key_refused")),
        };
        Box::pin(async { outcome })
    }
}
