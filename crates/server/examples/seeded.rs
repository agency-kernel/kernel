//! Seeded dev server for browser tests: creates a throw-away database (`KERNEL_TEST_DB`), seeds test tenants from
//! a JSON spec (org tree, memberships, records, then real requests: commands, test clock, timers; see
//! `tests/seed/mod.rs`), writes tokens and ids to a JSON file, and serves the API on `LISTEN`.
//!
//! `cargo run -p server --features testkit --example seeded -- <spec.json>... <out.json>`
//! Several specs seed side by side (their tenant keys must differ). The planning cut's scenarios:
//! `crates/server/tests/seed/cut.json`; session reports: `crates/server/tests/seed/reports.json`.
use serde_json::Value as J;
use server::app;

#[path = "../tests/seed/mod.rs"]
mod seed;

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (specs, out_path) = match &args[1..] {
        [specs @ .., out] if !specs.is_empty() => (specs, out),
        _ => panic!("usage: seeded <spec.json>... <out.json>"),
    };
    let (db, s) = seed::world().await.expect("set KERNEL_TEST_DB");
    let mut out = serde_json::Map::new();
    for path in specs {
        let spec: J =
            serde_json::from_str(&std::fs::read_to_string(path).expect("spec")).expect("spec json");
        for (key, t) in seed::seed(&db, &s, &spec).await {
            assert!(!out.contains_key(&key), "tenant key {key} seeded twice");
            out.insert(key, t.json());
        }
    }
    std::fs::write(
        out_path,
        serde_json::to_string_pretty(&J::Object(out)).unwrap(),
    )
    .expect("out");
    let addr = std::env::var("LISTEN").unwrap_or_else(|_| "127.0.0.1:8090".into());
    let l = tokio::net::TcpListener::bind(&addr).await.expect("bind");
    eprintln!("listening on {addr}");
    axum::serve(l, app(s)).await.expect("serve");
    drop(db);
}
