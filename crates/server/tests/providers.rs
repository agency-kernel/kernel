//! The list of the providers an agency may connect (`server::providers`): complete, taken by the core pack, and only
//! simulators.
#![cfg(feature = "testkit")]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::connections::ProviderDecl;
use server::providers::{OFFERED, declared, testers};

/// Written, and not on offer yet. Putting one on offer takes the owner's yes and moves its line to `OFFERED`.
const WAITING: &[ProviderDecl] = &[
    adapter_ai_http::anthropic::DECLARATION,
    adapter_ai_http::gemini::DECLARATION,
    adapter_ai_http::groq::DECLARATION,
    adapter_ai_http::openai::DECLARATION,
    adapter_crm_hubspot::DECLARATION,
    adapter_email_hubspot::DECLARATION,
    adapter_email_sendgrid::DECLARATION,
    adapter_email_smtp::DECLARATION,
    adapter_push_http::DECLARATION,
    adapter_sms_twilio::DECLARATION,
];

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
fn only_simulators_are_on_offer() {
    let ids: Vec<&str> = declared().iter().map(|d| d.id).collect();
    let simulators = [
        "ai-simulator",
        "calendar-simulator",
        "content-simulator",
        "crm-simulator",
        "email-simulator",
        "push-simulator",
        "sms-simulator",
        "training-simulator",
    ];
    assert_eq!(ids, simulators, "ON OFFER WITHOUT THE OWNER'S YES");
    for d in declared() {
        assert!(
            d.hosts.is_empty(),
            "A SIMULATOR THAT CALLS A HOST: {}",
            d.id
        );
    }
}

#[test]
fn every_provider_serves_the_kind_it_declares() {
    for o in OFFERED {
        let d = o.serves.declaration();
        assert_eq!(d.kind, o.serves.kind(), "ANOTHER KIND: {}", d.id);
        assert_eq!(
            (o.tester)().provider(),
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
    let mut listed = declared();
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
        let makes = ["simulator::Simulator", "simulator::shared", "::DECLARATION"];
        let made = makes.iter().any(|m| s.contains(m));
        assert_eq!(
            made,
            f.ends_with("providers.rs"),
            "A PROVIDER MADE IN {f:?}"
        );
    }
}

/// What start-up does with the list, and with the providers that wait.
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
        .with_providers(declared())
        .and_then(|k| k.with_testers(testers()));
    assert!(k.is_ok(), "{:?}", k.err());
    let mut all = declared();
    all.extend(WAITING.iter().cloned());
    let k = pack().with_providers(all);
    assert!(k.is_ok(), "{:?}", k.err());
    drop(k);
    db.drop_db().await;
}
