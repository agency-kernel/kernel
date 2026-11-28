//! S5 measurements. Run: `cargo run --release --features bench --bin bench` (after ./build-plugins.sh). Writes results.json.

use s5_wasm::data::{Data, Principal};
use s5_wasm::fixtures::{beneficiary, bytes, candidates, event, load_install, manifest};
use s5_wasm::{Beneficiary, Candidate, Host, HostConfig};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[path = "../../plugins/score/src/formula.rs"]
mod formula;

fn stats(mut v: Vec<Duration>) -> Value {
    v.sort();
    let us = |d: Duration| (d.as_secs_f64() * 1e6 * 10.0).round() / 10.0;
    let q = |p: f64| v[((v.len() as f64 - 1.0) * p).round() as usize];
    let mean = v.iter().sum::<Duration>() / v.len() as u32;
    json!({ "n": v.len(), "p50_us": us(q(0.5)), "p95_us": us(q(0.95)), "p99_us": us(q(0.99)), "mean_us": us(mean) })
}

fn host(cfg: HostConfig) -> Host {
    let h = Host::new(cfg, Arc::new(Data::seed(1000))).unwrap();
    for n in ["score-1.0.0", "reminders-1.0.0", "probe-1.0.0"] {
        load_install(&h, n, &["t-a", "t-b"]).unwrap();
    }
    h
}

fn native(b: Beneficiary, cands: &[Candidate]) -> Vec<f32> {
    cands
        .iter()
        .map(|c| {
            formula::score(
                formula::V1, b.level, b.subjects, b.preferred_gender, b.lat, b.lon,
                c.level, c.subjects, c.gender, c.lat, c.lon, c.load, c.rating,
            )
        })
        .collect()
}

fn main() {
    let coord = Principal::new("t-a", "t-a-coord", &["coordinator"]);
    let mut out = serde_json::Map::new();
    let iters = 10_000;

    // 1. Load (compile + import check + pre-link) per plugin.
    {
        let h = Host::new(HostConfig::default(), Arc::new(Data::seed(10))).unwrap();
        let mut loads = serde_json::Map::new();
        for n in ["score-1.0.0", "reminders-1.0.0", "probe-1.0.0"] {
            let m = manifest(n);
            let b = bytes(&m);
            let t = Instant::now();
            let publisher = s5_wasm::fixtures::publisher_of(&m.id).to_string();
            h.load(&publisher, m, &b).unwrap();
            loads.insert(n.into(), json!({ "ms": t.elapsed().as_secs_f64() * 1e3, "bytes": b.len() }));
        }
        out.insert("load".into(), Value::Object(loads));
    }

    // 2. Per-call overhead: fresh store + instantiate + call + drop, 10k calls, with and without pooling.
    let mut overhead = serde_json::Map::new();
    for (label, cfg) in [
        ("ondemand_fuel", HostConfig { pooling: false, fuel: true }),
        ("pooling_fuel", HostConfig { pooling: true, fuel: true }),
        ("ondemand_nofuel", HostConfig { pooling: false, fuel: false }),
        ("pooling_nofuel", HostConfig { pooling: true, fuel: false }),
    ] {
        let h = host(cfg);
        let one = candidates(1, 3);
        let own = h.data().ids("t-a", "occurrences")[0].clone();
        let ev = event("occurrence.updated", &own);
        for _ in 0..500 {
            h.score("t-a", &coord, "acme.score", beneficiary(), &one).unwrap();
            h.on_event("t-a", &coord, "acme.reminders", &ev).unwrap();
        }
        let mut s = Vec::with_capacity(iters);
        for _ in 0..iters {
            let t = Instant::now();
            h.score("t-a", &coord, "acme.score", beneficiary(), &one).unwrap();
            s.push(t.elapsed());
        }
        let mut e = Vec::with_capacity(iters);
        for _ in 0..iters {
            let t = Instant::now();
            let o = h.on_event("t-a", &coord, "acme.reminders", &ev).unwrap();
            assert_eq!(o.events.len(), 1);
            e.push(t.elapsed());
        }
        overhead.insert(label.into(), json!({ "score_1_candidate": stats(s), "handler_read_emit": stats(e) }));
    }
    {
        // Reference: the call alone on an already-made instance (10k calls of 1 candidate on one instance).
        let h = host(HostConfig::default());
        let c = candidates(iters, 9);
        let t = Instant::now();
        h.score_unbatched("t-a", &coord, "acme.score", beneficiary(), &c).unwrap();
        let per = t.elapsed().as_secs_f64() * 1e6 / iters as f64;
        overhead.insert("call_only_reused_instance_mean_us".into(), json!((per * 100.0).round() / 100.0));
    }
    {
        // Reference: the Cedar point decision + lookup alone (what the handler's host call costs natively).
        let d = Data::seed(1000);
        let ids = d.ids("t-a", "occurrences");
        let t = Instant::now();
        for i in 0..iters {
            std::hint::black_box(d.query("t-a", &coord, "occurrences", &ids[i % ids.len()]));
        }
        let per = t.elapsed().as_secs_f64() * 1e6 / iters as f64;
        overhead.insert("query_port_native_mean_us".into(), json!((per * 100.0).round() / 100.0));
    }
    out.insert("per_call_overhead".into(), Value::Object(overhead));

    // 3. Score function at 10,000 candidates (ADR 022).
    let c10k = candidates(10_000, 42);
    let b = beneficiary();
    let mut scoring = serde_json::Map::new();
    for (label, cfg) in [
        ("pooling_fuel", HostConfig { pooling: true, fuel: true }),
        ("pooling_nofuel", HostConfig { pooling: true, fuel: false }),
    ] {
        let h = host(cfg);
        for _ in 0..20 {
            h.score("t-a", &coord, "acme.score", b, &c10k).unwrap();
        }
        let mut v = Vec::new();
        let (mut fuel, mut peak) = (0, 0);
        for _ in 0..200 {
            let t = Instant::now();
            let o = h.score("t-a", &coord, "acme.score", b, &c10k).unwrap();
            v.push(t.elapsed());
            fuel = o.fuel_used;
            peak = o.peak_memory;
        }
        let mut st = stats(v);
        st["fuel_used"] = json!(fuel);
        st["fuel_per_candidate"] = json!(fuel / 10_000);
        st["peak_memory_bytes"] = json!(peak);
        scoring.insert(format!("wasm_batched_{label}"), st);
    }
    {
        // One call per candidate on one instance: what happens if the hook is not batched.
        let h = host(HostConfig::default());
        let mut v = Vec::new();
        for _ in 0..10 {
            let t = Instant::now();
            h.score_unbatched("t-a", &coord, "acme.score", b, &c10k).unwrap();
            v.push(t.elapsed());
        }
        scoring.insert("wasm_unbatched_10k_calls_one_instance".into(), stats(v));
        let wasm = h.score("t-a", &coord, "acme.score", b, &c10k).unwrap().value;
        let nat = native(b, &c10k);
        let max_diff = wasm.iter().zip(&nat).map(|(x, y)| (x - y).abs()).fold(0f32, f32::max);
        scoring.insert("wasm_vs_native_max_abs_diff".into(), json!(max_diff));
    }
    {
        let mut v = Vec::new();
        for _ in 0..200 {
            let t = Instant::now();
            std::hint::black_box(native(b, std::hint::black_box(&c10k)));
            v.push(t.elapsed());
        }
        scoring.insert("native_rust".into(), stats(v));
    }
    {
        // Score + pick the top 20 on the host (what the Matching module does with the scores).
        let h = host(HostConfig::default());
        let mut v = Vec::new();
        for _ in 0..200 {
            let t = Instant::now();
            let s = h.score("t-a", &coord, "acme.score", b, &c10k).unwrap().value;
            let mut idx: Vec<usize> = (0..s.len()).collect();
            idx.select_nth_unstable_by(20, |&x, &y| s[y].total_cmp(&s[x]));
            idx.truncate(20);
            idx.sort_by(|&x, &y| s[y].total_cmp(&s[x]));
            std::hint::black_box(idx);
            v.push(t.elapsed());
        }
        scoring.insert("wasm_score_plus_top20".into(), stats(v));
    }
    {
        // Parallel: 4 threads, 250 calls each, 10k candidates per call.
        let h = Arc::new(host(HostConfig::default()));
        let t = Instant::now();
        let threads: Vec<_> = (0..4)
            .map(|_| {
                let (h, c, p) = (h.clone(), c10k.clone(), coord.clone());
                std::thread::spawn(move || {
                    for _ in 0..250 {
                        h.score("t-a", &p, "acme.score", b, &c).unwrap();
                    }
                })
            })
            .collect();
        for th in threads {
            th.join().unwrap();
        }
        let secs = t.elapsed().as_secs_f64();
        scoring.insert(
            "parallel_4_threads".into(),
            json!({ "calls": 1000, "secs": secs, "calls_per_sec": 1000.0 / secs,
                    "candidates_per_sec": 1000.0 * 10_000.0 / secs }),
        );
    }
    out.insert("score_10k_candidates".into(), Value::Object(scoring));

    // 4. How fast attacks are stopped.
    let mut stop = serde_json::Map::new();
    for (label, cfg, attack) in [
        ("loop_fuel", HostConfig { pooling: true, fuel: true }, "attack.loop"),
        ("loop_deadline_only", HostConfig { pooling: true, fuel: false }, "attack.loop"),
        ("memory_bomb", HostConfig { pooling: true, fuel: true }, "attack.memory"),
        ("panic", HostConfig { pooling: true, fuel: true }, "attack.panic"),
    ] {
        let h = host(cfg);
        let mut v = Vec::new();
        let mut code = "";
        for _ in 0..20 {
            let t = Instant::now();
            let r = h.on_event("t-a", &coord, "evil.probe", &event(attack, "")).unwrap_err();
            v.push(t.elapsed());
            code = r.reason.code();
        }
        let mut st = stats(v);
        st["reason"] = json!(code);
        stop.insert(label.into(), st);
    }
    out.insert("containment_latency".into(), Value::Object(stop));

    let text = serde_json::to_string_pretty(&Value::Object(out)).unwrap();
    println!("{text}");
    std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/results.json"), text + "\n").unwrap();
}
