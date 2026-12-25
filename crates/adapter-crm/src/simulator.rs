//! A CRM that calls nothing: for demonstrations and tests. It keeps people in memory, one account per key.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use kernel_api::connections::ProviderDecl;
use kernel_api::{ConfigKey, Uuid};

use crate::service::{Account, Reply, Service};

pub const ID: &str = "crm-simulator";
pub const KEY: ConfigKey = ConfigKey("crm.simulator_key");

pub const DECLARATION: ProviderDecl = ProviderDecl {
    kind: crate::KIND,
    id: ID,
    settings: &[],
    secrets: &[KEY.0],
    hosts: &[],
};

/// The people of one account: their fields by key.
pub type People = BTreeMap<Uuid, BTreeMap<String, String>>;

/// Clones share the accounts. No `Debug`: it holds personal values.
#[derive(Default, Clone)]
pub struct Simulator(Arc<Mutex<BTreeMap<String, People>>>);

impl Simulator {
    /// What the account of `key` holds.
    pub fn people(&self, key: &str) -> People {
        let accounts = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        accounts.get(key).cloned().unwrap_or_default()
    }

    fn change(&self, account: &Account<'_>, f: impl FnOnce(&mut People)) -> Reply<'static> {
        let mut accounts = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        f(accounts
            .entry(account.key.expose().to_string())
            .or_default());
        Box::pin(async { Ok(()) })
    }
}

impl Service for Simulator {
    fn declaration(&self) -> ProviderDecl {
        DECLARATION
    }

    fn put<'a>(
        &'a self,
        account: Account<'a>,
        person: Uuid,
        fields: &'a BTreeMap<String, Option<String>>,
    ) -> Reply<'a> {
        self.change(&account, |people| {
            let held = people.entry(person).or_default();
            for (name, value) in fields {
                match value {
                    Some(v) => held.insert(name.clone(), v.clone()),
                    None => held.remove(name),
                };
            }
        })
    }

    fn remove<'a>(&'a self, account: Account<'a>, person: Uuid) -> Reply<'a> {
        self.change(&account, |people| {
            people.remove(&person);
        })
    }
}
