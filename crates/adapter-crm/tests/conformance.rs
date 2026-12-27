//! The suite every CRM passes: the simulator does, and a CRM that breaks a rule is caught.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use adapter_crm::simulator::Simulator;
use adapter_crm::{Account, Failure, Reply, Service, conformance};
use kernel_api::Uuid;
use kernel_api::connections::ProviderDecl;
use kernel_api::secrets::SecretValue;

#[tokio::test]
async fn the_simulator_conforms() {
    let crm = Simulator::default();
    let broken = conformance::check(&crm, &BTreeMap::new(), |key| crm.people(key)).await;
    assert_eq!(broken, Vec::<String>::new());
}

/// It drops what it is told to empty or to remove.
struct Forgets(Simulator);

impl Service for Forgets {
    fn declaration(&self) -> ProviderDecl {
        self.0.declaration()
    }
    fn put<'a>(
        &'a self,
        account: Account<'a>,
        person: Uuid,
        fields: &'a BTreeMap<String, Option<String>>,
    ) -> Reply<'a> {
        let set = fields.iter().filter(|(_, v)| v.is_some());
        let set: BTreeMap<_, _> = set.map(|(n, v)| (n.clone(), v.clone())).collect();
        Box::pin(async move { self.0.put(account, person, &set).await })
    }
    fn remove<'a>(&'a self, _: Account<'a>, _: Uuid) -> Reply<'a> {
        Box::pin(async { Ok(()) })
    }
}

#[tokio::test]
async fn a_crm_that_empties_and_removes_nothing_is_caught() {
    let crm = Forgets(Simulator::default());
    let broken = conformance::check(&crm, &BTreeMap::new(), |key| crm.0.people(key)).await;
    for rule in ["without a value is emptied", "a person taken out is gone"] {
        assert!(broken.iter().any(|b| b.contains(rule)), "{broken:?}");
    }
}

/// What a broken CRM does wrong.
#[derive(Clone, Copy, PartialEq)]
enum Fault {
    /// The same person sent, or removed, a second time is refused.
    Twice,
    /// Every account is one.
    OneAccount,
    /// A field that is not sent is lost.
    Replaces,
}

struct Broken(Simulator, Fault, Mutex<BTreeSet<String>>);

impl Broken {
    fn again(&self, call: String) -> bool {
        self.1 == Fault::Twice && !self.2.lock().unwrap().insert(call)
    }

    async fn on(&self, account: Account<'_>, person: Uuid, fields: Option<Fields<'_>>) {
        let one = SecretValue::new("key-a");
        let key = match self.1 {
            Fault::OneAccount => &one,
            _ => account.key,
        };
        let account = || Account {
            settings: account.settings,
            key,
        };
        if fields.is_none() || self.1 == Fault::Replaces {
            self.0.remove(account(), person).await.unwrap();
        }
        if let Some(fields) = fields {
            self.0.put(account(), person, fields).await.unwrap();
        }
    }
}

type Fields<'a> = &'a BTreeMap<String, Option<String>>;

impl Service for Broken {
    fn declaration(&self) -> ProviderDecl {
        self.0.declaration()
    }
    fn put<'a>(&'a self, account: Account<'a>, person: Uuid, fields: Fields<'a>) -> Reply<'a> {
        Box::pin(async move {
            let call = format!("{} {person} {fields:?}", account.key.expose());
            if self.again(call) {
                return Err(Failure::PersonRefused);
            }
            self.on(account, person, Some(fields)).await;
            Ok(())
        })
    }
    fn remove<'a>(&'a self, account: Account<'a>, person: Uuid) -> Reply<'a> {
        Box::pin(async move {
            if self.again(format!("{} {person}", account.key.expose())) {
                return Err(Failure::PersonRefused);
            }
            self.on(account, person, None).await;
            Ok(())
        })
    }
}

#[tokio::test]
async fn each_fault_is_caught_by_its_own_rule() {
    for (fault, rules) in [
        (Fault::Twice, vec!["put failed", "remove failed"]),
        (
            Fault::OneAccount,
            vec!["each person is their own", "each account is its own"],
        ),
        (Fault::Replaces, vec!["one not sent is left alone"]),
    ] {
        let crm = Broken(Simulator::default(), fault, Mutex::default());
        let broken = conformance::check(&crm, &BTreeMap::new(), |key| crm.0.people(key)).await;
        for rule in rules {
            assert!(
                broken.iter().any(|b| b.contains(rule)),
                "A BROKEN CRM PASSES: {rule} {broken:?}"
            );
        }
    }
}
