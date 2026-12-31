//! A training platform that calls nothing: for demonstrations and tests. It keeps people in memory, one account per
//! key. The message that says someone completed comes from the simulated provider of the signed entry.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};

use kernel_api::connections::{Connection, ConnectionTester, Outcome, ProviderDecl, Tested, Trial};
use kernel_api::secrets::OpenedSecrets;
use kernel_api::training::Trainee;
use kernel_api::{ConfigKey, Reason, Uuid};

use crate::service::{Account, Failure, Groups, Reply, Service};

pub const ID: &str = "training-simulator";
pub const KEY: ConfigKey = ConfigKey("training.simulator_key");
/// The account the platform does not accept, to show what a refused key looks like.
pub const REFUSED_KEY: &str = "refused";

pub const DECLARATION: ProviderDecl = ProviderDecl {
    kind: crate::KIND,
    id: ID,
    settings: &[],
    secrets: &[KEY.0],
    hosts: &[],
    templates: None,
};

/// One person of an account.
#[derive(Clone, PartialEq, Eq)]
pub struct Enrolled {
    pub email: String,
    pub groups: BTreeSet<String>,
}

#[derive(Default)]
struct State {
    accounts: BTreeMap<String, BTreeMap<Uuid, Enrolled>>,
    fails: Option<Failure>,
}

/// Clones share the accounts. No `Debug`: it holds personal values.
#[derive(Default, Clone)]
pub struct Simulator(Arc<Mutex<State>>);

impl Simulator {
    /// What the account of `key` holds.
    pub fn people(&self, key: &str) -> BTreeMap<Uuid, Enrolled> {
        let s = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        s.accounts.get(key).cloned().unwrap_or_default()
    }

    /// The next call fails like this.
    pub fn fail_next(&self, failure: Failure) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).fails = Some(failure);
    }

    fn change(
        &self,
        account: &Account<'_>,
        f: impl FnOnce(&mut BTreeMap<Uuid, Enrolled>),
    ) -> Reply<'static> {
        let mut s = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(failure) = s.fails.take() {
            return Box::pin(async move { Err(failure) });
        }
        f(s.accounts
            .entry(account.key.expose().to_string())
            .or_default());
        Box::pin(async { Ok(()) })
    }
}

impl Service for Simulator {
    fn declaration(&self) -> ProviderDecl {
        DECLARATION
    }

    fn enrol<'a>(
        &'a self,
        account: Account<'a>,
        person: &'a Trainee,
        groups: Groups<'a>,
    ) -> Reply<'a> {
        self.change(&account, |people| {
            let held = people.entry(person.key).or_insert_with(|| Enrolled {
                email: String::new(),
                groups: BTreeSet::new(),
            });
            held.email = person.email.clone();
            held.groups.retain(|g| !groups.leaves.contains(g));
            held.groups.extend(groups.joins.iter().cloned());
        })
    }

    fn withdraw<'a>(&'a self, account: Account<'a>, person: Uuid) -> Reply<'a> {
        self.change(&account, |people| {
            people.remove(&person);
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
        let known = secrets
            .get(KEY.0)
            .is_some_and(|k| k.expose() != REFUSED_KEY);
        let outcome = if known {
            Outcome::Succeeded
        } else {
            Outcome::Failed(Reason::new("connection.key_refused"))
        };
        Box::pin(async { outcome })
    }
}
