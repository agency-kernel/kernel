//! The list of the providers an agency may connect (`server::providers`): complete, taken by the core pack, and only
//! simulators and the real providers the owner approved.
#![cfg(feature = "testkit")]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::connections::ProviderDecl;
use server::providers::{OFFERED, declared, testers};

/// Written, and not on offer. The owner said yes to the four AI providers on 22 Dec 2026, but the help chat and the
/// session assistant ask whichever AI is connected, and nobody has decided yet that theirs may be a real one. Nobody has
/// decided on the CRM.
const WAITING: &[ProviderDecl] = &[
    adapter_ai_http::anthropic::DECLARATION,
    adapter_ai_http::gemini::DECLARATION,
    adapter_ai_http::groq::DECLARATION,
    adapter_ai_http::openai::DECLARATION,
    adapter_crm_hubspot::DECLARATION,
];

/// The real providers on offer, with the owner's yes of 22 Dec 2026, each on the agency's own account, and every host each may
/// call. A name is added here with the owner's yes only.
const APPROVED: &[(&str, &[&str])] = &[
    ("firebase", &["oauth2.googleapis.com", "fcm.googleapis.com"]),
    ("hubspot-email", &["api.hubapi.com"]),
    ("sendgrid", &["api.eu.sendgrid.com", "api.sendgrid.com"]),
    // Whichever server the agency names.
    ("smtp", &[]),
    ("twilio", &["api.twilio.com"]),
];

fn on_offer() -> Vec<ProviderDecl> {
    declared().unwrap()
}

fn sources(dir: &Path) -> Vec<PathBuf> {
    let mut all = vec![];
    for f in std::fs::read_dir(dir).unwrap() {
        let f = f.unwrap().path();
        if f.is_dir() {
            all.extend(sources(&f));
        } else if f.extension().is_some_and(|e| e == "rs") {
            all.push(f);
        }
    }
    all
}

#[test]
fn only_simulators_and_approved_providers_are_on_offer() {
    let mut real = vec![];
    for d in on_offer() {
        if d.id.ends_with("-simulator") {
            assert!(
                d.hosts.is_empty(),
                "A SIMULATOR THAT CALLS A HOST: {}",
                d.id
            );
        } else {
            real.push((d.id, d.hosts));
        }
    }
    real.sort();
    assert_eq!(real, APPROVED, "ON OFFER WITHOUT THE OWNER'S YES");
}

#[test]
fn every_provider_serves_the_kind_it_declares() {
    for o in OFFERED {
        let d = o.serves.declaration().unwrap();
        assert_eq!(d.kind, o.serves.kind(), "ANOTHER KIND: {}", d.id);
        assert_eq!(
            (o.tester)().unwrap().provider(),
            d.id,
            "THE CHECK OF ANOTHER PROVIDER"
        );
    }
}

/// An adapter nobody listed could be connected by no agency, and nothing would say so.
#[test]
fn every_adapter_is_in_a_list() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut written = vec![];
    for c in std::fs::read_dir(&crates).unwrap() {
        let c = c.unwrap().path();
        if c.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("adapter-")
        {
            for f in sources(&c.join("src")) {
                let s = std::fs::read_to_string(&f).unwrap();
                if s.contains("pub const DECLARATION: ProviderDecl") {
                    written.push(f);
                }
            }
        }
    }
    let mut listed = on_offer();
    listed.extend(WAITING.iter().cloned());
    let ids: BTreeSet<&str> = listed.iter().map(|d| d.id).collect();
    assert_eq!(ids.len(), listed.len(), "listed twice");
    assert_eq!(
        written.len(),
        listed.len(),
        "AN ADAPTER IN NO LIST: {written:#?}"
    );
}

/// A place that makes a provider by itself is one the list says nothing about.
#[test]
fn no_other_place_makes_a_provider() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for f in sources(&src) {
        // Not a tenant's connection: the simulator of the signed entry (ADR 036).
        if f.ends_with("inbound.rs") {
            continue;
        }
        let s = std::fs::read_to_string(&f).unwrap();
        let makes = [
            "simulator::Simulator",
            "simulator::shared",
            "::DECLARATION",
            "adapter_ai_http",
            "adapter_crm_hubspot",
            "adapter_email_",
            "adapter_push_http",
            "adapter_sms_",
        ];
        let made = makes.iter().any(|m| s.contains(m));
        assert_eq!(
            made,
            f.ends_with("providers.rs"),
            "A PROVIDER MADE IN {f:?}"
        );
    }
}

/// What start-up does with the list, and with those that wait.
#[tokio::test]
async fn the_core_pack_takes_every_listed_provider() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let pack = || {
        db.kernel(Arc::new(SystemClock))
            .with_manifest(manifest::tutoring())
    };
    let k = pack()
        .with_providers(on_offer())
        .and_then(|k| k.with_testers(testers().unwrap()));
    assert!(k.is_ok(), "{:?}", k.err());
    let mut all = on_offer();
    all.extend(WAITING.iter().cloned());
    let k = pack().with_providers(all);
    assert!(k.is_ok(), "{:?}", k.err());
    drop(k);
    db.drop_db().await;
}
