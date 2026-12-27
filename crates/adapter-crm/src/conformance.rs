//! What every CRM's [`Service`] must do (ADR 041), checked the same way for each: the simulator, and a real CRM's
//! adapter against a fake of it. Returns the broken rules, so a test asserts the list is empty and the suite itself
//! can be shown to fail on a broken adapter.
use std::collections::BTreeMap;

use kernel_api::Uuid;
use kernel_api::connections::SettingValue;
use kernel_api::secrets::SecretValue;

use crate::service::{Account, Failure, Service};
use crate::simulator::People;

type Fields<'a> = &'a [(&'a str, Option<&'a str>)];

struct Suite<'a, H> {
    crm: &'a dyn Service,
    settings: &'a BTreeMap<String, SettingValue>,
    held: H,
    broken: Vec<String>,
}

impl<H: Fn(&str) -> People> Suite<'_, H> {
    /// Both take it twice: a repeated call changes nothing more.
    async fn put(&mut self, key: &str, person: Uuid, fields: Fields<'_>) {
        let own = |(n, v): &(&str, Option<&str>)| (n.to_string(), v.map(String::from));
        let fields = fields.iter().map(own).collect();
        let secret = SecretValue::new(key);
        for _ in 0..2 {
            let r = self.crm.put(self.account(&secret), person, &fields).await;
            self.took("put", r);
        }
    }

    async fn remove(&mut self, key: &str, person: Uuid) {
        let secret = SecretValue::new(key);
        for _ in 0..2 {
            let r = self.crm.remove(self.account(&secret), person).await;
            self.took("remove", r);
        }
    }

    fn account<'k>(&self, key: &'k SecretValue) -> Account<'k>
    where
        Self: 'k,
    {
        Account {
            settings: self.settings,
            key,
        }
    }

    fn took(&mut self, call: &str, r: Result<(), Failure>) {
        if let Err(f) = r {
            self.broken.push(format!("{call} failed: {f:?}"));
        }
    }

    /// The account of `key` holds these people with these fields, and nothing else.
    fn holds(&mut self, rule: &str, key: &str, want: &[(Uuid, &[(&str, &str)])]) {
        let own = |(n, v): &(&str, &str)| (n.to_string(), v.to_string());
        let fields = want.iter().map(|(p, f)| (*p, f.iter().map(own).collect()));
        let want: People = fields.collect();
        if (self.held)(key) != want {
            self.broken.push(rule.to_string());
        }
    }
}

/// Every rule the CRM breaks (empty: it conforms). `held`: what the account of a key holds, empty fields left out.
pub async fn check(
    crm: &dyn Service,
    settings: &BTreeMap<String, SettingValue>,
    held: impl Fn(&str) -> People,
) -> Vec<String> {
    let mut s = Suite {
        crm,
        settings,
        held,
        broken: vec![],
    };
    let (ana, ben) = (Uuid::from_u128(1), Uuid::from_u128(2));
    let name = |n| ("first_name", Some(n));
    s.put(
        "key-a",
        ana,
        &[name("Ana"), ("city", Some("Lyon")), ("phone", None)],
    )
    .await;
    let first: &[(&str, &str)] = &[("city", "Lyon"), ("first_name", "Ana")];
    s.holds(
        "a person is created with the fields sent",
        "key-a",
        &[(ana, first)],
    );

    s.put("key-a", ben, &[name("Ben")]).await;
    s.put("key-b", ana, &[name("Other")]).await;
    let bens: &[(&str, &str)] = &[("first_name", "Ben")];
    s.holds(
        "each person is their own",
        "key-a",
        &[(ana, first), (ben, bens)],
    );
    let others: &[(&str, &str)] = &[("first_name", "Other")];
    s.holds("each account is its own", "key-b", &[(ana, others)]);

    s.put(
        "key-a",
        ana,
        &[name("Anna \"A\"\n<b> é"), ("phone", Some("1"))],
    )
    .await;
    let changed: &[(&str, &str)] = &[
        ("city", "Lyon"),
        ("first_name", "Anna \"A\"\n<b> é"),
        ("phone", "1"),
    ];
    let rule = "a field sent is changed, one not sent is left alone";
    s.holds(rule, "key-a", &[(ana, changed), (ben, bens)]);

    s.put("key-a", ana, &[("city", None), ("phone", None)])
        .await;
    let emptied: &[(&str, &str)] = &[("first_name", "Anna \"A\"\n<b> é")];
    s.holds(
        "a field without a value is emptied",
        "key-a",
        &[(ana, emptied), (ben, bens)],
    );

    s.remove("key-a", ana).await;
    s.holds(
        "a person taken out is gone, nobody else is",
        "key-a",
        &[(ben, bens)],
    );
    s.holds("a removal stays in its account", "key-b", &[(ana, others)]);
    s.remove("key-a", Uuid::from_u128(3)).await;

    s.put("key-a", ana, &[("city", Some("Nice"))]).await;
    let again: &[(&str, &str)] = &[("city", "Nice")];
    s.holds(
        "a person who comes back starts anew",
        "key-a",
        &[(ana, again), (ben, bens)],
    );
    s.broken
}
