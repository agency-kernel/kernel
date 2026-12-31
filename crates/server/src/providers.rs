//! The one list of the providers an agency may connect (ADR 037), one line each. Start-up, the outbox, the worker's
//! rounds and the routes all read it: a provider that is not here is declared nowhere and built nowhere.
//!
//! Only simulators are in it so far. A real provider's adapter is linked for tests alone (`Cargo.toml`,
//! `tests/providers.rs`) until it is put on offer; then it is a dependency and a line here.
use std::sync::Arc;

use adapter_channels::trial::TestSend;
use adapter_channels::{email, push, sms};
use kernel_api::connections::{ConnectionTester, ProviderDecl};

type Make<S> = fn() -> Box<S>;

/// How a provider is made, by what it serves: one written for another kind does not compile.
#[derive(Clone, Copy)]
pub enum Serves {
    Ai(Make<dyn adapter_ai::Service>),
    Calendar(Make<dyn adapter_calendar::Service>),
    Content(Make<dyn adapter_content::Service>),
    Crm(Make<dyn adapter_crm::Service>),
    Email(Make<dyn email::Service<email::Email>>),
    Push(Make<dyn push::Service>),
    Sms(Make<dyn sms::Service<sms::Sms>>),
    Training(Make<dyn adapter_training::Service>),
}

/// One provider on offer.
pub struct Offered {
    pub serves: Serves,
    /// Its test (ADR 037 decision 3): without one a new connection of it would stay in `testing` for ever.
    pub tester: fn() -> Arc<dyn ConnectionTester>,
}

pub const OFFERED: &[Offered] = &[
    Offered {
        serves: Serves::Ai(|| Box::new(adapter_ai::simulator::Simulator)),
        tester: || Arc::new(adapter_ai::simulator::Simulator),
    },
    Offered {
        serves: Serves::Calendar(|| Box::new(adapter_calendar::simulator::Simulator::default())),
        tester: || Arc::new(adapter_calendar::simulator::Simulator::default()),
    },
    Offered {
        serves: Serves::Content(|| Box::new(adapter_content::simulator::Simulator)),
        tester: || Arc::new(adapter_content::simulator::Simulator),
    },
    Offered {
        serves: Serves::Crm(|| Box::new(adapter_crm::simulator::Simulator::default())),
        tester: || Arc::new(adapter_crm::simulator::Simulator::default()),
    },
    Offered {
        serves: Serves::Email(|| Box::new(email::simulator::shared())),
        tester: || Arc::new(TestSend::new(email::simulator::shared())),
    },
    Offered {
        serves: Serves::Push(|| Box::new(push::simulator::Simulator::shared())),
        tester: || Arc::new(push::simulator::Simulator::shared()),
    },
    Offered {
        serves: Serves::Sms(|| Box::new(sms::simulator::shared())),
        tester: || Arc::new(TestSend::new(sms::simulator::shared())),
    },
    Offered {
        serves: Serves::Training(|| Box::new(adapter_training::simulator::Simulator::default())),
        tester: || Arc::new(adapter_training::simulator::Simulator::default()),
    },
];

impl Serves {
    /// What the adapter itself declares.
    pub fn declaration(&self) -> ProviderDecl {
        match self {
            Self::Ai(make) => make().declaration(),
            Self::Calendar(make) => make().declaration(),
            Self::Content(make) => make().declaration(),
            Self::Crm(make) => make().declaration(),
            Self::Email(make) => make().declaration(),
            Self::Push(make) => make().declaration(),
            Self::Sms(make) => make().declaration(),
            Self::Training(make) => make().declaration(),
        }
    }

    /// The kind it is made for (`packs/core/connections.yaml`): its declaration says the same.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Ai(_) => "ai",
            Self::Calendar(_) => "calendar",
            Self::Content(_) => "content",
            Self::Crm(_) => "crm",
            Self::Email(_) => "email",
            Self::Push(_) => "push",
            Self::Sms(_) => "sms",
            Self::Training(_) => "training",
        }
    }
}

/// What the kernel lets an agency choose.
pub fn declared() -> Vec<ProviderDecl> {
    OFFERED.iter().map(|o| o.serves.declaration()).collect()
}

pub fn testers() -> Vec<Arc<dyn ConnectionTester>> {
    OFFERED.iter().map(|o| (o.tester)()).collect()
}

macro_rules! services {
    ($($of:ident: $serves:ident => $service:ty;)+) => {$(
        pub(crate) fn $of() -> Vec<Box<$service>> {
            let made = OFFERED.iter().filter_map(|o| match o.serves {
                Serves::$serves(make) => Some(make()),
                _ => None,
            });
            made.collect()
        }
    )+};
}

services! {
    ai: Ai => dyn adapter_ai::Service;
    content: Content => dyn adapter_content::Service;
    crm: Crm => dyn adapter_crm::Service;
    emails: Email => dyn email::Service<email::Email>;
    pushes: Push => dyn push::Service;
    texts: Sms => dyn sms::Service<sms::Sms>;
    training: Training => dyn adapter_training::Service;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tester or a service that the list gives nowhere is seen by nobody: the connection then stays in `testing`, or
    /// the outside system is never asked.
    #[test]
    fn whatever_is_on_offer_is_handed_out() {
        let ids: Vec<&str> = declared().iter().map(|d| d.id).collect();
        let tested: Vec<&str> = testers().iter().map(|t| t.provider()).collect();
        assert_eq!(tested, ids, "A PROVIDER THAT NO TEST REACHES");
        let given = [
            ("ai", ai().len()),
            ("content", content().len()),
            ("crm", crm().len()),
            ("email", emails().len()),
            ("push", pushes().len()),
            ("sms", texts().len()),
            ("training", training().len()),
        ];
        for (kind, n) in given {
            let offered = OFFERED.iter().filter(|o| o.serves.kind() == kind).count();
            assert!(offered > 0, "{kind} has no provider on offer");
            assert_eq!(n, offered, "OFFERED AND NEVER USED: {kind}");
        }
    }
}
