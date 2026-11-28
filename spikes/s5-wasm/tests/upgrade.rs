//! Registry and upgrades: the digest covers code + manifest, a published id@version never changes, ids belong to
//! one publisher, each tenant runs the digest it consented to, kill switches survive upgrades.

use s5_wasm::data::{Data, Principal};
use s5_wasm::fixtures::{beneficiary, bytes, candidates, event, load_install, manifest};
use s5_wasm::reason::Reason;
use s5_wasm::{Host, HostConfig};
use std::sync::Arc;

fn host() -> Arc<Host> {
    Arc::new(Host::new(HostConfig::default(), Arc::new(Data::seed(10))).unwrap())
}

fn coord(t: &str) -> Principal {
    Principal::new(t, &format!("{t}-coord"), &["coordinator"])
}

#[test]
fn version_pinned_per_tenant() {
    let h = host();
    let (m1, m2) = (manifest("score-1.0.0"), manifest("score-2.0.0"));
    let (b1, b2) = (bytes(&m1), bytes(&m2));
    let d1 = h.load("acme", m1, &b1).unwrap();
    h.install("t-a", &d1).unwrap();
    h.install("t-b", &d1).unwrap();
    let (pa, pb) = (coord("t-a"), coord("t-b"));
    let c = candidates(1000, 7);
    let s_a1 = h.score("t-a", &pa, "acme.score", beneficiary(), &c).unwrap().value;

    // Installing a digest that is not loaded is refused; loading 2.0.0 changes nobody's behaviour.
    let e = h.install("t-b", "0000").unwrap_err();
    assert_eq!(e.reason, Reason::VersionNotLoaded);
    let d2 = h.load("acme", m2, &b2).unwrap();
    assert_ne!(d1, d2);
    assert_eq!(h.score("t-b", &pb, "acme.score", beneficiary(), &c).unwrap().value, s_a1);

    // B upgrades while A keeps calling in another thread; A's results never change.
    let (h2, c2, s2, pa2) = (h.clone(), c.clone(), s_a1.clone(), pa.clone());
    let a_thread = std::thread::spawn(move || {
        for _ in 0..200 {
            assert_eq!(h2.score("t-a", &pa2, "acme.score", beneficiary(), &c2).unwrap().value, s2);
        }
    });
    h.install("t-b", &d2).unwrap();
    let s_b2 = h.score("t-b", &pb, "acme.score", beneficiary(), &c).unwrap().value;
    assert_ne!(s_b2, s_a1, "2.0.0 has different weights");
    a_thread.join().unwrap();
    assert_eq!(h.installed("t-a", "acme.score").unwrap().version, "1.0.0");
    assert_eq!(h.installed("t-b", "acme.score").unwrap().version, "2.0.0");

    // Rollback for B is one install call.
    h.install("t-b", &d1).unwrap();
    assert_eq!(h.score("t-b", &pb, "acme.score", beneficiary(), &c).unwrap().value, s_a1);
}

#[test]
fn republish_same_version_with_wider_manifest_refused() {
    // Review finding 1: same bytes, more scopes, same id@version used to widen every pinned tenant.
    let h = host();
    let d = load_install(&h, "probe-1.0.0", &["t-a"]).unwrap();
    let mut wider = manifest("probe-1.0.0");
    wider.scopes.push("emit:events".into());
    wider.limits.fuel = s5_wasm::manifest::MAX_FUEL;
    let b = bytes(&wider);
    let e = h.load("evil", wider.clone(), &b).unwrap_err();
    assert_eq!(e.reason, Reason::VersionExists);
    // The pinned tenant is unchanged: emit is still denied.
    let p = coord("t-a");
    let e = h.on_event("t-a", &p, "evil.probe", &event("attack.undeclared_emit", "")).unwrap_err();
    assert_eq!(e.reason, Reason::ScopeDenied);

    // Published as a new version it gets a new digest; the tenant only gets the scopes by installing it.
    wider.version = "1.0.1".into();
    let d_wide = h.load("evil", wider, &b).unwrap();
    assert_ne!(d, d_wide);
    let e = h.on_event("t-a", &p, "evil.probe", &event("attack.undeclared_emit", "")).unwrap_err();
    assert_eq!(e.reason, Reason::ScopeDenied, "no widening without a new install");
    h.install("t-a", &d_wide).unwrap();
    assert!(h.on_event("t-a", &p, "evil.probe", &event("attack.undeclared_emit", "")).is_ok());

    // Same manifest and bytes again: idempotent, same digest.
    let m = manifest("probe-1.0.0");
    let b = bytes(&m);
    assert_eq!(h.load("evil", m, &b).unwrap(), d);
}

#[test]
fn republish_same_version_with_other_bytes_refused_and_tenants_kept() {
    // Review finding 1: other bytes under an existing version used to replace the entry and take tenants down.
    let h = host();
    load_install(&h, "score-1.0.0", &["t-a"]).unwrap();
    let other = bytes(&manifest("score-2.0.0"));
    let e = h.load("acme", manifest("score-1.0.0"), &other).unwrap_err();
    assert_eq!(e.reason, Reason::VersionExists);
    assert!(h.score("t-a", &coord("t-a"), "acme.score", beneficiary(), &candidates(3, 1)).is_ok());
}

#[test]
fn ids_belong_to_one_publisher() {
    let h = host();
    load_install(&h, "score-1.0.0", &["t-a"]).unwrap();
    // Another publisher ships "acme.score" 3.0.0 (or 1.0.0): refused.
    let mut m = manifest("score-2.0.0");
    m.version = "3.0.0".into();
    let b = bytes(&m);
    let e = h.load("evil", m, &b).unwrap_err();
    assert_eq!(e.reason, Reason::PublisherMismatch);
    let m = manifest("score-1.0.0");
    let b = bytes(&m);
    assert_eq!(h.load("evil", m, &b).unwrap_err().reason, Reason::PublisherMismatch);
}

#[test]
fn kill_switch_survives_upgrade_and_rollback() {
    // Review finding 5: install() used to set enabled = true, undoing a tenant's kill switch.
    let h = host();
    let d1 = load_install(&h, "score-1.0.0", &["t-a", "t-b"]).unwrap();
    let m2 = manifest("score-2.0.0");
    let b2 = bytes(&m2);
    let d2 = h.load("acme", m2, &b2).unwrap();
    let pa = coord("t-a");
    let c = candidates(3, 1);
    h.set_enabled("t-a", "acme.score", false);
    for d in [&d2, &d1, &d1] {
        h.install("t-a", d).unwrap();
        assert_eq!(h.score("t-a", &pa, "acme.score", beneficiary(), &c).unwrap_err().reason, Reason::Disabled);
    }
    h.set_enabled("t-a", "acme.score", true);
    assert!(h.score("t-a", &pa, "acme.score", beneficiary(), &c).is_ok());
}

#[test]
fn global_kill_and_unload() {
    let h = host();
    let d1 = load_install(&h, "score-1.0.0", &["t-a", "t-b"]).unwrap();
    let c = candidates(3, 1);
    // Global kill of one digest stops every tenant pinned to it.
    h.set_killed(&d1, true);
    for t in ["t-a", "t-b"] {
        let e = h.score(t, &coord(t), "acme.score", beneficiary(), &c).unwrap_err();
        assert_eq!(e.reason, Reason::Killed);
    }
    // Tenants move to 2.0.0 (not killed); 1.0.0 can then be unloaded, not before.
    let m2 = manifest("score-2.0.0");
    let b2 = bytes(&m2);
    let d2 = h.load("acme", m2, &b2).unwrap();
    h.install("t-a", &d2).unwrap();
    assert!(h.score("t-a", &coord("t-a"), "acme.score", beneficiary(), &c).is_ok());
    assert_eq!(h.unload(&d1).unwrap_err().reason, Reason::InUse);
    h.install("t-b", &d2).unwrap();
    h.unload(&d1).unwrap();
    assert_eq!(h.install("t-a", &d1).unwrap_err().reason, Reason::VersionNotLoaded);
    // The unloaded version stays reserved: other content cannot take 1.0.0.
    let e = h.load("acme", manifest("score-1.0.0"), &b2).unwrap_err();
    assert_eq!(e.reason, Reason::VersionExists);
    h.set_killed(&d1, false);
}
