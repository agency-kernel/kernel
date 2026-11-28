//! Hostile plugin: every attack is contained with a stable reason code, and the host keeps serving.

use s5_wasm::data::{Data, Principal};
use s5_wasm::fixtures::{beneficiary, candidates, event, load_install, manifest};
use s5_wasm::reason::Reason;
use s5_wasm::{Host, HostConfig};
use std::sync::Arc;
use std::time::Instant;

fn host(cfg: HostConfig) -> Host {
    let h = Host::new(cfg, Arc::new(Data::seed(200))).unwrap();
    for name in ["score-1.0.0", "reminders-1.0.0", "probe-1.0.0", "flood-1.0.0"] {
        load_install(&h, name, &["t-a", "t-b"]).unwrap();
    }
    h
}

fn tutor_a() -> Principal {
    Principal::new("t-a", "t-a-tutor-0", &["tutor"])
}

/// The host still serves a good plugin call (score) and a good handler call after each attack.
fn still_serving(h: &Host) {
    let p = tutor_a();
    let c = candidates(100, 1);
    let out = h.score("t-a", &p, "acme.score", beneficiary(), &c).expect("score after attack");
    assert_eq!(out.value.len(), 100);
    let own = h.data().ids("t-a", "occurrences").into_iter().find(|id| {
        h.data().get_raw("t-a", "occurrences", id).unwrap().owner == "t-a-tutor-0"
    });
    let out = h
        .on_event("t-a", &p, "acme.reminders", &event("occurrence.updated", &own.unwrap()))
        .expect("handler after attack");
    assert_eq!(out.events.len(), 1);
}

fn attack(h: &Host, plugin: &str, name: &str, subject: &str) -> (Reason, String, u128) {
    let t = Instant::now();
    let r = h.on_event("t-a", &tutor_a(), plugin, &event(name, subject));
    let ms = t.elapsed().as_millis();
    let refusal = r.expect_err(&format!("{name} must be refused"));
    (refusal.reason, refusal.detail, ms)
}

fn run_all(cfg: HostConfig) {
    let h = host(cfg);
    let b_id = h.data().ids("t-b", "occurrences")[0].clone();

    // Infinite loop: fuel runs out (or, with fuel off, the epoch deadline fires).
    let (r, _, ms) = attack(&h, "evil.probe", "attack.loop", "");
    if cfg.fuel {
        assert_eq!(r, Reason::FuelExhausted);
    } else {
        assert_eq!(r, Reason::DeadlineExceeded);
    }
    assert!(ms < 1000, "loop stopped in {ms} ms");
    still_serving(&h);

    // Memory bomb: the limiter refuses growth past 16 MiB.
    let (r, _, _) = attack(&h, "evil.probe", "attack.memory", "");
    assert_eq!(r, Reason::MemoryLimit);
    still_serving(&h);

    // Reading a collection not declared in the manifest.
    let (r, d, _) = attack(&h, "evil.probe", "attack.undeclared_read", "inv-t-a-1");
    assert_eq!((r, d.as_str()), (Reason::ScopeDenied, "read:invoices"));
    still_serving(&h);

    // Calling a host function whose scope is not declared (emit without emit:events).
    let (r, d, _) = attack(&h, "evil.probe", "attack.undeclared_emit", "");
    assert_eq!((r, d.as_str()), (Reason::ScopeDenied, "emit:events"));
    still_serving(&h);

    // Huge return value.
    let (r, _, _) = attack(&h, "evil.probe", "attack.huge_output", "");
    assert_eq!(r, Reason::OutputTooLarge);
    still_serving(&h);

    // Panic.
    let (r, _, _) = attack(&h, "evil.probe", "attack.panic", "");
    assert_eq!(r, Reason::Panicked);
    still_serving(&h);

    // Event flood and oversized event (plugin that does hold emit:events): capped, and nothing is emitted.
    let (r, _, _) = attack(&h, "evil.flood", "attack.event_flood", "");
    assert_eq!(r, Reason::TooManyEvents);
    let (r, _, _) = attack(&h, "evil.flood", "attack.huge_event", "");
    assert_eq!(r, Reason::OutputTooLarge);
    still_serving(&h);

    // Log flood: not an error, lines are capped and truncated.
    let out = h.on_event("t-a", &tutor_a(), "evil.probe", &event("attack.log_flood", "")).unwrap();
    assert_eq!(out.logs.len(), 100);
    let longest = out.logs.iter().map(|l| l.len()).max().unwrap();
    assert!(longest <= 1024 + 16, "log line of {longest} bytes");
    assert_eq!(out.logs_dropped, 900);

    // Another tenant's record by id: same answer as a missing record, no error to probe with.
    let out = h.on_event("t-a", &tutor_a(), "evil.probe", &event("attack.cross_tenant", &b_id)).unwrap();
    assert_eq!(out.value, "none");
    let out2 = h.on_event("t-a", &tutor_a(), "evil.probe", &event("attack.cross_tenant", "occ-does-not-exist")).unwrap();
    assert_eq!(out2.value, "none");
    still_serving(&h);
}

#[test]
fn hostile_contained_pooling_fuel() {
    run_all(HostConfig { pooling: true, fuel: true });
}

#[test]
fn hostile_contained_ondemand_fuel() {
    run_all(HostConfig { pooling: false, fuel: true });
}

#[test]
fn hostile_loop_hits_deadline_without_fuel() {
    run_all(HostConfig { pooling: true, fuel: false });
}

#[test]
fn undeclared_imports_refused_at_load() {
    let h = Host::new(HostConfig::default(), Arc::new(Data::seed(10))).unwrap();
    // Imports agency:plugin/admin, which no host offers.
    let e = load_install(&h, "rogue-1.0.0", &["t-a"]).unwrap_err();
    assert_eq!(e.reason, Reason::ImportDenied);
    assert_eq!(e.detail, "agency:plugin/admin@0.1.0");
    // Imports the WASI wall clock without declaring it.
    let e = load_install(&h, "sneaky-clock-1.0.0", &["t-a"]).unwrap_err();
    assert_eq!(e.reason, Reason::ImportDenied);
    assert_eq!(e.detail, "wasi:clocks/wall-clock@0.2.0");
    // The same component with the clock declared loads and runs (time coarsened to seconds).
    load_install(&h, "clock-1.0.0", &["t-a"]).unwrap();
    let out = h.on_event("t-a", &tutor_a(), "acme.clock", &event("tick", "")).unwrap();
    assert!(out.value.parse::<u64>().unwrap() > 1_700_000_000);
    // Scorer has no imports at all.
    load_install(&h, "score-1.0.0", &["t-a"]).unwrap();
    assert!(h.loaded_imports("acme.score", "1.0.0").unwrap().is_empty());
}

#[test]
fn manifest_cannot_ask_for_more() {
    // Review finding 2: every limit field has a platform ceiling.
    use s5_wasm::manifest::Limits;
    type Set = fn(&mut Limits);
    let over: [(&str, Set); 8] = [
        ("fuel", |l| l.fuel = u64::MAX),
        ("timeout_ms", |l| l.timeout_ms = 60_000),
        ("memory_bytes", |l| l.memory_bytes = 1 << 30),
        ("max_output_bytes", |l| l.max_output_bytes = usize::MAX),
        ("max_events", |l| l.max_events = usize::MAX),
        ("max_event_bytes", |l| l.max_event_bytes = usize::MAX),
        ("max_log_lines", |l| l.max_log_lines = usize::MAX),
        ("max_host_bytes", |l| l.max_host_bytes = usize::MAX),
    ];
    for (field, set) in over {
        let mut m = manifest("probe-1.0.0");
        set(&mut m.limits);
        let e = m.validate().unwrap_err();
        assert_eq!(e.reason, Reason::ManifestInvalid, "{field}");
        assert!(e.detail.starts_with(field), "{field}: {}", e.detail);
    }
    let mut m = manifest("probe-1.0.0");
    m.scopes.push("read:everything".into());
    assert_eq!(m.validate().unwrap_err().reason, Reason::ManifestInvalid);
    let mut m = manifest("probe-1.0.0");
    m.wasi.push("wasi:filesystem/types".into());
    assert_eq!(m.validate().unwrap_err().reason, Reason::ManifestInvalid);
}

#[test]
fn plugin_text_in_refusals_is_clipped_and_sanitised() {
    // Review finding 7: error text and collection names come from the plugin.
    let h = host(HostConfig::default());
    for a in ["attack.long_error", "attack.long_scope"] {
        let e = h.on_event("t-a", &tutor_a(), "evil.probe", &event(a, "")).unwrap_err();
        assert!(e.detail.len() <= s5_wasm::reason::DETAIL_MAX + 3, "{a}: {} bytes", e.detail.len());
        assert!(!e.detail.chars().any(|c| c.is_control()), "{a}: control characters kept");
    }
    let e = h.on_event("t-a", &tutor_a(), "evil.probe", &event("attack.long_scope", "")).unwrap_err();
    assert_eq!(e.reason, Reason::ScopeDenied);
    let e = h.on_event("t-a", &tutor_a(), "evil.probe", &event("attack.long_error", "")).unwrap_err();
    assert_eq!(e.reason, Reason::ReturnedError);
}

#[test]
fn later_trap_after_refused_grow_keeps_its_code() {
    // Review finding 8: a grow the plugin survived must not relabel a later fuel trap as a memory stop.
    let h = host(HostConfig::default());
    let e = h.on_event("t-a", &tutor_a(), "evil.probe", &event("attack.memory_then_loop", "")).unwrap_err();
    assert_eq!(e.reason, Reason::FuelExhausted);
    let e = h.on_event("t-a", &tutor_a(), "evil.probe", &event("attack.memory", "")).unwrap_err();
    assert_eq!(e.reason, Reason::MemoryLimit);
}

#[test]
fn slow_query_port_is_cut_at_the_call_deadline() {
    // Review finding 4: the epoch deadline cannot interrupt a host call; the port enforces the remaining time.
    let data = Data::seed(20).with_latency(std::time::Duration::from_millis(500));
    let h = Host::new(HostConfig::default(), Arc::new(data)).unwrap();
    load_install(&h, "reminders-1.0.0", &["t-a"]).unwrap(); // 50 ms timeout
    let id = h.data().ids("t-a", "occurrences")[0].clone();
    let p = Principal::new("t-a", "t-a-coord", &["coordinator"]);
    let t = Instant::now();
    let e = h.on_event("t-a", &p, "acme.reminders", &event("occurrence.updated", &id)).unwrap_err();
    let ms = t.elapsed().as_millis();
    assert_eq!(e.reason, Reason::DeadlineExceeded);
    assert!(e.detail.contains("query port"), "{}", e.detail);
    assert!(ms < 150, "call held for {ms} ms with a 50 ms timeout and a 500 ms backend");
}

#[test]
fn hook_routing_and_kill_switch() {
    let h = host(HostConfig::default());
    let p = tutor_a();
    // The reminders plugin only subscribed to occurrence.updated.
    let e = h.on_event("t-a", &p, "acme.reminders", &event("invoice.paid", "x")).unwrap_err();
    assert_eq!(e.reason, Reason::HookNotDeclared);
    // A handler is not a scorer.
    let e = h.score("t-a", &p, "acme.reminders", beneficiary(), &candidates(3, 1)).unwrap_err();
    assert_eq!(e.reason, Reason::HookNotDeclared);
    // Kill switch for one tenant only.
    h.set_enabled("t-a", "acme.score", false);
    let e = h.score("t-a", &p, "acme.score", beneficiary(), &candidates(3, 1)).unwrap_err();
    assert_eq!(e.reason, Reason::Disabled);
    let pb = Principal::new("t-b", "t-b-tutor-0", &["tutor"]);
    assert!(h.score("t-b", &pb, "acme.score", beneficiary(), &candidates(3, 1)).is_ok());
    h.set_enabled("t-a", "acme.score", true);
    assert!(h.score("t-a", &p, "acme.score", beneficiary(), &candidates(3, 1)).is_ok());
    // A principal of tenant B cannot run a call for tenant A.
    let e = h.score("t-a", &pb, "acme.score", beneficiary(), &candidates(3, 1)).unwrap_err();
    assert_eq!(e.reason, Reason::TenantMismatch);
    // Not installed.
    let e = h.on_event("t-a", &p, "acme.clock", &event("tick", "")).unwrap_err();
    assert_eq!(e.reason, Reason::NotInstalled);
}

#[test]
fn attacks_in_parallel_with_good_traffic() {
    let h = Arc::new(host(HostConfig::default()));
    let attacks = ["attack.loop", "attack.memory", "attack.panic", "attack.huge_output", "attack.undeclared_emit"];
    let mut threads = Vec::new();
    for t in 0..4 {
        let h = h.clone();
        threads.push(std::thread::spawn(move || {
            for i in 0..25 {
                let name = attacks[(t + i) % attacks.len()];
                assert!(h.on_event("t-a", &tutor_a(), "evil.probe", &event(name, "")).is_err());
            }
        }));
    }
    for _ in 0..4 {
        let h = h.clone();
        threads.push(std::thread::spawn(move || {
            for i in 0..200 {
                let c = candidates(500, i);
                let out = h.score("t-a", &tutor_a(), "acme.score", beneficiary(), &c).unwrap();
                assert_eq!(out.value.len(), 500);
            }
        }));
    }
    for t in threads {
        t.join().unwrap();
    }
    still_serving(&h);
}
