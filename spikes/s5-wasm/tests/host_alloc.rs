//! Review finding 3: oversized plugin output is refused before the host copies it. A counting allocator measures
//! the host heap during the call (guest linear memory is mmap'd by wasmtime and is not counted here).

use s5_wasm::data::{Data, Principal};
use s5_wasm::fixtures::{event, load_install};
use s5_wasm::reason::Reason;
use s5_wasm::{Host, HostConfig};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;

struct Counting;
thread_local! {
    static CUR: Cell<usize> = const { Cell::new(0) };
    static PEAK: Cell<usize> = const { Cell::new(0) };
}
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let _ = CUR.try_with(|c| {
            c.set(c.get() + l.size());
            let _ = PEAK.try_with(|p| p.set(p.get().max(c.get())));
        });
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        let _ = CUR.try_with(|c| c.set(c.get().saturating_sub(l.size())));
        System.dealloc(p, l)
    }
}
#[global_allocator]
static A: Counting = Counting;

/// Peak host-heap growth on this thread while `f` runs.
fn peak_during<T>(f: impl FnOnce() -> T) -> (T, usize) {
    let base = CUR.with(|c| c.get());
    PEAK.with(|p| p.set(base));
    let r = f();
    (r, PEAK.with(|p| p.get()) - base)
}

#[test]
fn huge_output_refused_before_host_copy() {
    let h = Host::new(HostConfig::default(), Arc::new(Data::seed(10))).unwrap();
    load_install(&h, "probe-1.0.0", &["t-a"]).unwrap();
    let p = Principal::new("t-a", "t-a-tutor-0", &["tutor"]);
    // Warm-up (first-call allocations of the engine are not the plugin's).
    let _ = h.on_event("t-a", &p, "evil.probe", &event("attack.panic", ""));
    for attack in ["attack.huge_output", "attack.huge_event", "attack.long_scope"] {
        let (r, peak) = peak_during(|| h.on_event("t-a", &p, "evil.probe", &event(attack, "")));
        let e = r.unwrap_err();
        assert!(matches!(e.reason, Reason::OutputTooLarge | Reason::ScopeDenied), "{attack}: {e}");
        // The guest built 8 MiB / 4 MiB / 100 KiB strings; the host must stay far below that.
        assert!(peak < 256 << 10, "{attack}: host heap grew by {peak} bytes");
        println!("{attack}: host heap peak +{peak} bytes");
    }
}

#[test]
fn host_byte_budget_counts_every_copy() {
    // The reminders plugin copies a few hundred bytes out per call; the outcome reports them.
    let h = Host::new(HostConfig::default(), Arc::new(Data::seed(10))).unwrap();
    load_install(&h, "reminders-1.0.0", &["t-a"]).unwrap();
    let p = Principal::new("t-a", "t-a-coord", &["coordinator"]);
    let id = h.data().ids("t-a", "occurrences")[0].clone();
    let out = h.on_event("t-a", &p, "acme.reminders", &event("occurrence.updated", &id)).unwrap();
    assert!(out.host_bytes > 0 && out.host_bytes < 1024, "{}", out.host_bytes);
}
