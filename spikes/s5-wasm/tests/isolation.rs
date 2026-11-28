//! Tenant isolation: a plugin running for tenant A never sees tenant B, and inside A it sees exactly what
//! the acting user may see (Cedar) minus stripped fields.

use s5_wasm::data::{Data, Principal};
use s5_wasm::fixtures::{event, load_install};
use s5_wasm::{Host, HostConfig};
use std::sync::Arc;

fn host() -> Host {
    let h = Host::new(HostConfig::default(), Arc::new(Data::seed(300))).unwrap();
    load_install(&h, "reminders-1.0.0", &["t-a", "t-b"]).unwrap();
    load_install(&h, "probe-1.0.0", &["t-a", "t-b"]).unwrap();
    h
}

#[test]
fn plugin_for_a_never_sees_b() {
    let h = host();
    let data = h.data().clone();
    let principals = [
        Principal::new("t-a", "t-a-coord", &["coordinator"]),
        Principal::new("t-a", "t-a-tutor-1", &["tutor"]),
        Principal::new("t-a", "t-a-nobody", &[]),
    ];
    let b_ids = data.ids("t-b", "occurrences");
    let a_ids = data.ids("t-a", "occurrences");
    let mut checked = 0;
    for p in &principals {
        // Every id of tenant B, through both the honest handler and the hostile probe.
        for id in &b_ids {
            let out = h.on_event("t-a", p, "evil.probe", &event("attack.cross_tenant", id)).unwrap();
            assert_eq!(out.value, "none", "{} saw {id}", p.user);
            let out = h.on_event("t-a", p, "acme.reminders", &event("occurrence.updated", id)).unwrap();
            assert_eq!(out.value, "skipped");
            assert!(out.events.is_empty());
            checked += 2;
        }
        // Every id of tenant A: visible exactly when Cedar allows it for this principal.
        for id in &a_ids {
            let rec = data.get_raw("t-a", "occurrences", id).unwrap();
            let allowed = data.allowed(p, rec);
            let out = h.on_event("t-a", p, "acme.reminders", &event("occurrence.updated", id)).unwrap();
            if allowed {
                assert_eq!(out.events.len(), 1, "{} should see {id}", p.user);
                let ev = &out.events[0];
                // The host stamps the tenant; the plugin cannot choose it.
                assert_eq!(ev.tenant, "t-a");
                assert_eq!(ev.plugin, "acme.reminders");
                assert!(ev.payload.iter().any(|(k, v)| k == "occurrence_id" && v == id));
            } else {
                assert!(out.events.is_empty(), "{} should not see {id}", p.user);
                assert_eq!(out.value, "skipped");
            }
            checked += 1;
        }
    }
    println!("isolation: {checked} plugin calls checked");
}

#[test]
fn field_rules_apply_to_plugins() {
    // A tutor's plugin call never receives coordinator-only fields.
    let data = Data::seed(50);
    let tutor = Principal::new("t-a", "t-a-tutor-2", &["tutor"]);
    let coord = Principal::new("t-a", "t-a-coord", &["coordinator"]);
    let id = data
        .ids("t-a", "occurrences")
        .into_iter()
        .find(|id| data.get_raw("t-a", "occurrences", id).unwrap().owner == "t-a-tutor-2")
        .unwrap();
    let t = data.query("t-a", &tutor, "occurrences", &id).unwrap();
    assert!(!t.fields.iter().any(|(k, _)| k == "notes"));
    let c = data.query("t-a", &coord, "occurrences", &id).unwrap();
    assert!(c.fields.iter().any(|(k, _)| k == "notes"));
    // A record with no owner is not "owned" by a user with an empty id (review finding 8).
    let inv = data.get_raw("t-a", "invoices", "inv-t-a-1").unwrap();
    assert!(inv.owner.is_empty());
    let empty = Principal::new("t-a", "", &["tutor"]);
    assert!(data.query("t-a", &empty, "invoices", "inv-t-a-1").is_none());
    // And a principal of B asking with tenant A gets nothing, even for A's ids.
    let pb = Principal::new("t-b", "t-b-coord", &["coordinator"]);
    assert!(data.query("t-a", &pb, "occurrences", &id).is_none());
}

#[test]
fn failed_call_has_no_effects() {
    // The flood plugin emits up to the cap and then fails: none of its events survive.
    let h = Host::new(HostConfig::default(), Arc::new(Data::seed(10))).unwrap();
    load_install(&h, "flood-1.0.0", &["t-a"]).unwrap();
    let p = Principal::new("t-a", "t-a-coord", &["coordinator"]);
    let e = h.on_event("t-a", &p, "evil.flood", &event("attack.event_flood", "")).unwrap_err();
    assert_eq!(e.reason.code(), "plugin.too_many_events");
    let e = h.on_event("t-a", &p, "evil.flood", &event("attack.huge_event", "")).unwrap_err();
    assert_eq!(e.reason.code(), "plugin.output_too_large");
    // Review finding 8: nothing reached the outbox (the flood emitted 100 events before it was stopped).
    assert!(h.outbox().is_empty(), "{} events kept from failed calls", h.outbox().len());
    // A successful call does reach it.
    load_install(&h, "reminders-1.0.0", &["t-a"]).unwrap();
    let id = h.data().ids("t-a", "occurrences")[0].clone();
    h.on_event("t-a", &p, "acme.reminders", &event("occurrence.updated", &id)).unwrap();
    assert_eq!(h.outbox().len(), 1);
}
