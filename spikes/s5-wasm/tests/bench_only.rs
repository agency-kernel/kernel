//! Review finding 6: the bench-only unbatched path runs the same hook and scope checks as `score`.
#![cfg(feature = "bench")]

use s5_wasm::data::{Data, Principal};
use s5_wasm::fixtures::{beneficiary, bytes, candidates, manifest};
use s5_wasm::reason::Reason;
use s5_wasm::{Host, HostConfig};
use std::sync::Arc;

#[test]
fn unbatched_checks_hook_and_scope() {
    let h = Host::new(HostConfig::default(), Arc::new(Data::seed(10))).unwrap();
    let p = Principal::new("t-a", "t-a-coord", &["coordinator"]);
    let mut m = manifest("score-1.0.0");
    m.hooks.clear();
    let b = bytes(&m);
    let d = h.load("acme", m, &b).unwrap();
    h.install("t-a", &d).unwrap();
    let e = h.score_unbatched("t-a", &p, "acme.score", beneficiary(), &candidates(3, 1)).unwrap_err();
    assert_eq!(e.reason, Reason::HookNotDeclared);

    let mut m = manifest("score-1.0.0");
    m.version = "1.0.1".into();
    m.scopes.clear();
    let d = h.load("acme", m, &b).unwrap();
    h.install("t-a", &d).unwrap();
    let e = h.score_unbatched("t-a", &p, "acme.score", beneficiary(), &candidates(3, 1)).unwrap_err();
    assert_eq!(e.reason, Reason::ScopeDenied);
}
