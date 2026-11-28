# S5: WASM plugin sandbox (ADR 009)

Throw-away spike. Question: can agency-specific logic run as WASM components inside the core, with declared
scopes and hard per-call limits, cheaply enough to sit on synchronous hooks (matching score, event handlers)?
Results and verdict: [RESULTS.md](RESULTS.md).

## Layout

| Path | What it is |
|---|---|
| `wit/plugin.wit` | The WIT package `agency:plugin@0.1.0`: types, the `host` door, `matching` and `handler` hooks, four worlds |
| `wit/deps/clocks/` | The one WASI interface a plugin may declare (`wasi:clocks/wall-clock@0.2.0`) |
| `manifests/*.json` | Plugin manifests: world, hooks, scopes, WASI, limits (fuel, timeout, memory, output, events, logs) |
| `src/lib.rs` | Host: load (compile, import check, per-world linker), registry (digest of manifest + bytes, immutable versions, publishers), installs, kill switches, calls |
| `src/data.rs` | Query port stand-in: tenant partition (the RLS wall), Cedar point decision (`cedar-policy =4.15.0`), field rules |
| `src/manifest.rs` | Manifest parsing and platform ceilings |
| `src/reason.rs` | Stable reason codes (ADR 024): `plugin.fuel_exhausted`, `plugin.memory_limit`, `plugin.scope_denied`, ... |
| `src/bin/bench.rs` | Measurements, writes `results.json` |
| `plugins/score` | (a) pure matching score function, no imports; feature `v2` builds 2.0.0 with other weights |
| `plugins/handler` | (b) event handler: reads one occurrence through the query port, emits a reminder event |
| `plugins/hostile` | (c) hostile: infinite loop, memory bomb, cross-tenant read, undeclared scope read/emit, huge output, event and log floods, panic |
| `plugins/rogue` | Imports an interface no host offers (`agency:plugin/admin`) |
| `plugins/clock` | Imports the WASI wall clock: loads only when the manifest declares it |
| `tests/` | `hostile.rs` (containment), `isolation.rs` (tenant + Cedar + fields, outbox), `upgrade.rs` (registry, version pinned per tenant, kill switches), `host_alloc.rs` (host copies bounded), `bench_only.rs` |

## Model in one paragraph

A plugin is a component plus a manifest, published by one publisher; its digest is SHA-256 over the canonical
manifest and the bytes, and a published `id@version` never changes. Loading compiles it, refuses any import its
manifest does not declare (`plugin.import_denied`), and pre-links it against a linker that holds only its world's
interfaces. A tenant installs one digest; upgrade and rollback are one install call and keep a disabled state. Every
call gets a fresh `Store`: fuel budget (deterministic CPU), epoch deadline (wall clock, 1 ms ticker), memory limiter,
call deadline, host-byte budget, and per-call state (tenant, acting principal, manifest). Host functions check the
deadline, the scope and every length on guest memory before copying, and trap the plugin on a denial. Reads go through the query port with the call's tenant (never the plugin's choice) and the principal's
Cedar decision, so "not visible" and "does not exist" look the same. Events are stamped with the tenant by the host
and reach the outbox only if the call succeeds. The store is dropped after the call: no state crosses calls or tenants.

## Run

Needs Rust 1.98, `rustup target add wasm32-unknown-unknown`, and `cargo install wasm-tools --version =1.263.0 --locked`.
Plugins target `wasm32-unknown-unknown` (no WASI at all) and are wrapped with `wasm-tools component new`.

```sh
./build-plugins.sh                       # -> plugins-out/*.wasm
cargo test --release --features bench    # containment, isolation, registry, host copies
cargo run --release --features bench --bin bench   # -> results.json
```

Pinned: `wasmtime =51.0.0`, `wit-bindgen =0.63.0`, `cedar-policy =4.15.0`, `wasm-tools 1.263.0`; the rest via `Cargo.lock`.
