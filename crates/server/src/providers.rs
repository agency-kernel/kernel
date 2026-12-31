//! The one list of the providers an agency may connect (ADR 037), one line each. Start-up, the outbox, the worker's
//! rounds and the routes all read it: a provider that is not here is declared nowhere and built nowhere.
//!
//! Only simulators are in it so far. A real provider's adapter is linked for tests alone (`Cargo.toml`,
//! `tests/providers.rs`) until it is put on offer; then it is a dependency and a line here.
use std::sync::Arc;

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
    /// Its connection check (ADR 037 decision 3). None: a new connection of it stays in `testing`.
    pub tester: Option<fn() -> Arc<dyn ConnectionTester>>,
}

pub const OFFERED: &[Offered] = &[
    Offered {
        serves: Serves::Ai(|| Box::new(adapter_ai::simulator::Simulator)),
        tester: Some(|| Arc::new(adapter_ai::simulator::Simulator)),
    },
    Offered {
        serves: Serves::Calendar(|| Box::new(adapter_calendar::simulator::Simulator::default())),
        tester: Some(|| Arc::new(adapter_calendar::simulator::Simulator::default())),
    },
    Offered {
        serves: Serves::Content(|| Box::new(adapter_content::simulator::Simulator)),
        tester: None,
    },
    Offered {
        serves: Serves::Crm(|| Box::new(adapter_crm::simulator::Simulator::default())),
        tester: Some(|| Arc::new(adapter_crm::simulator::Simulator::default())),
    },
    Offered {
        serves: Serves::Email(|| Box::new(email::simulator::shared())),
        tester: None,
    },
    Offered {
        serves: Serves::Push(|| Box::new(push::simulator::Simulator::shared())),
        tester: None,
    },
    Offered {
        serves: Serves::Sms(|| Box::new(sms::simulator::shared())),
        tester: None,
    },
    Offered {
        serves: Serves::Training(|| Box::new(adapter_training::simulator::Simulator::default())),
        tester: None,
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
    OFFERED
        .iter()
        .filter_map(|o| o.tester)
        .map(|t| t())
        .collect()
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
