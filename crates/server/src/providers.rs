//! The one list of the providers an agency may connect (ADR 037), one line each. Start-up, the outbox, the worker's
//! rounds and the routes all read it: a provider that is not here is declared nowhere and built nowhere.
//!
//! The real ones are used with the agency's own account only: the platform has none, and an agency that connects
//! nothing sends nothing. Each came in with the owner's yes (`tests/providers.rs` holds the approved ones); they are
//! tested on fakes of the providers, never run against one.
use std::sync::{Arc, LazyLock};

use adapter_channels::trial::TestSend;
use adapter_channels::{email, push, sms};
use adapter_email_hubspot::HubSpot;
use adapter_email_sendgrid::SendGrid;
use adapter_email_smtp::Smtp;
use adapter_push_http::Firebase;
use adapter_sms_twilio::Twilio;
use kernel_api::connections::{ConnectionTester, ProviderDecl};

type Make<S> = fn() -> Result<Box<S>, String>;

/// One of each for the process: a dispatcher is made for each round, and the connections and tokens it keeps outlive it.
type One<T> = LazyLock<Result<T, String>>;
static FIREBASE: One<Firebase> = LazyLock::new(Firebase::new);
static HUBSPOT: One<HubSpot> = LazyLock::new(HubSpot::new);
static SENDGRID: One<SendGrid> = LazyLock::new(SendGrid::new);
static TWILIO: One<Twilio> = LazyLock::new(Twilio::new);

fn one<T: Clone>(kept: &One<T>) -> Result<T, String> {
    (**kept).clone()
}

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
    pub tester: fn() -> Result<Arc<dyn ConnectionTester>, String>,
}

pub const OFFERED: &[Offered] = &[
    Offered {
        serves: Serves::Ai(|| Ok(Box::new(adapter_ai::simulator::Simulator))),
        tester: || Ok(Arc::new(adapter_ai::simulator::Simulator)),
    },
    Offered {
        serves: Serves::Calendar(|| {
            Ok(Box::new(adapter_calendar::simulator::Simulator::default()))
        }),
        tester: || Ok(Arc::new(adapter_calendar::simulator::Simulator::default())),
    },
    Offered {
        serves: Serves::Content(|| Ok(Box::new(adapter_content::simulator::Simulator))),
        tester: || Ok(Arc::new(adapter_content::simulator::Simulator)),
    },
    Offered {
        serves: Serves::Crm(|| Ok(Box::new(adapter_crm::simulator::Simulator::default()))),
        tester: || Ok(Arc::new(adapter_crm::simulator::Simulator::default())),
    },
    Offered {
        serves: Serves::Email(|| Ok(Box::new(email::simulator::shared()))),
        tester: || Ok(Arc::new(TestSend::new(email::simulator::shared()))),
    },
    Offered {
        serves: Serves::Push(|| Ok(Box::new(push::simulator::Simulator::shared()))),
        tester: || Ok(Arc::new(push::simulator::Simulator::shared())),
    },
    Offered {
        serves: Serves::Sms(|| Ok(Box::new(sms::simulator::shared()))),
        tester: || Ok(Arc::new(TestSend::new(sms::simulator::shared()))),
    },
    Offered {
        serves: Serves::Training(|| {
            Ok(Box::new(adapter_training::simulator::Simulator::default()))
        }),
        tester: || Ok(Arc::new(adapter_training::simulator::Simulator::default())),
    },
    Offered {
        serves: Serves::Email(|| Ok(Box::new(one(&HUBSPOT)?))),
        tester: || Ok(Arc::new(TestSend::new(one(&HUBSPOT)?))),
    },
    Offered {
        serves: Serves::Email(|| Ok(Box::new(one(&SENDGRID)?))),
        tester: || Ok(Arc::new(TestSend::new(one(&SENDGRID)?))),
    },
    Offered {
        serves: Serves::Email(|| Ok(Box::new(Smtp::default()))),
        tester: || Ok(Arc::new(TestSend::new(Smtp::default()))),
    },
    Offered {
        serves: Serves::Push(|| Ok(Box::new(one(&FIREBASE)?))),
        tester: || Ok(Arc::new(one(&FIREBASE)?)),
    },
    Offered {
        serves: Serves::Sms(|| Ok(Box::new(one(&TWILIO)?))),
        tester: || Ok(Arc::new(TestSend::new(one(&TWILIO)?))),
    },
];

impl Serves {
    /// What the adapter itself declares.
    pub fn declaration(&self) -> Result<ProviderDecl, String> {
        Ok(match self {
            Self::Ai(make) => make()?.declaration(),
            Self::Calendar(make) => make()?.declaration(),
            Self::Content(make) => make()?.declaration(),
            Self::Crm(make) => make()?.declaration(),
            Self::Email(make) => make()?.declaration(),
            Self::Push(make) => make()?.declaration(),
            Self::Sms(make) => make()?.declaration(),
            Self::Training(make) => make()?.declaration(),
        })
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

/// What the kernel lets an agency choose. One that cannot be made here stops start-up, with the reason.
pub fn declared() -> Result<Vec<ProviderDecl>, String> {
    OFFERED.iter().map(|o| o.serves.declaration()).collect()
}

pub fn testers() -> Result<Vec<Arc<dyn ConnectionTester>>, String> {
    OFFERED.iter().map(|o| (o.tester)()).collect()
}

macro_rules! services {
    ($($of:ident: $serves:ident => $service:ty;)+) => {$(
        pub(crate) fn $of() -> Vec<Box<$service>> {
            let made = OFFERED.iter().filter_map(|o| match o.serves {
                // Start-up made each once and would have stopped.
                Serves::$serves(make) => make().ok(),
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
        let ids: Vec<&str> = declared().unwrap().iter().map(|d| d.id).collect();
        let tested: Vec<&str> = testers().unwrap().iter().map(|t| t.provider()).collect();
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
