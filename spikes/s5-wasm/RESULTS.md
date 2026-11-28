# S5 results: WASM plugin sandbox

Status: **passed** (26 Nov 2026), revised after an independent review (see [Review fixes](#review-fixes)).
Decision records: [ADR 009](../../docs/decisions/009-wasm-plugins.md),
[ADR 022](../../docs/decisions/022-matching-proposals.md). Raw numbers: [results.json](results.json).

## Setup

- `wasmtime =51.0.0` (component model, Cranelift), guests with `wit-bindgen =0.63.0` on `wasm32-unknown-unknown`,
  wrapped by `wasm-tools 1.263.0`. Rust 1.98. `cedar-policy =4.15.0` for the query port's point decisions.
- One WIT package (`wit/plugin.wit`). Four worlds: `scorer` (exports `matching`, **no imports**), `event-handler`
  (imports `host`: `query-record`, `emit-event`, `log`, `set-output`), `clock-reader` (`host` +
  `wasi:clocks/wall-clock`), `rogue` (imports an interface no host offers).
- The `host` functions are written by hand against guest memory (`WasmStr`, `WasmList`): each one checks the deadline,
  the scope and every length **on the guest's memory before the host copies a byte**, and charges the copy to a
  per-call host-byte budget. Handler results go through `host.set-output` for the same reason: in wasmtime 51 a string
  returned by an export is copied (and the guest's copy freed) before the host could look at its length.
- Per call: new `Store` with fuel budget, epoch deadline (1 ms ticker thread), memory limiter, call deadline,
  host-byte budget and call state (tenant, acting principal, manifest); instance from a pre-linked `InstancePre`;
  store dropped after the call.
- Registry: a plugin's digest is SHA-256 over the canonical manifest **and** the component bytes; entries are keyed by
  digest, an `id@version` is immutable once published, an id belongs to its first publisher, a tenant install consents
  to one digest.
- Data: 2 tenants, opaque ids unique across tenants, coordinator / tutor / no-role principals, a coordinator-only field.
- Machine: the remote test runner, 12 threads (Intel i7-1355U, a laptop CPU), shared with other jobs. Numbers are
  indicative, not a server benchmark.

## Containment (`cargo test --release --features bench`: 22 tests; 21 without the feature)

| Attack | Outcome | Reason code | Stopped after |
|---|---|---|---|
| Infinite loop, fuel on (20 M fuel) | refused | `plugin.fuel_exhausted` | 1.1 ms p50, 1.1 ms p95 |
| Infinite loop, fuel off (200 ms deadline) | refused | `plugin.deadline_exceeded` | 213 ms p50 (deadline + ticker slack) |
| Memory bomb (1 MiB chunks, 16 MiB limit) | refused | `plugin.memory_limit` | 4.1 ms p50 |
| Refused grow the plugin survives, then a loop | refused with the loop's code, not memory | `plugin.fuel_exhausted` | |
| Read a collection not in the manifest (`invoices`) | refused, call aborted | `plugin.scope_denied {read:invoices}` | |
| 100 KB collection name | refused before copy, detail clipped | `plugin.scope_denied` | |
| Call a host function without its scope (`emit-event`) | refused, call aborted | `plugin.scope_denied {emit:events}` | |
| Import a host interface nobody offers (`admin`) | refused **at load** | `plugin.import_denied {agency:plugin/admin@0.1.0}` | |
| Import the WASI clock without declaring it | refused at load | `plugin.import_denied {wasi:clocks/wall-clock@0.2.0}` | |
| Same component with the clock declared | runs; time coarsened to whole seconds | | |
| 8 MiB result (1 MiB cap) | refused **before the host copies it**: host heap +13 KB | `plugin.output_too_large` | |
| 100,000 events (cap 100) / one 4 MiB event (cap 64 KiB) | refused, **nothing reaches the outbox**; host heap +13 KB for the 4 MiB event | `plugin.too_many_events` / `plugin.output_too_large` | |
| Slow query port (500 ms backend, 50 ms call timeout) | refused at the deadline, call held < 150 ms | `plugin.deadline_exceeded {... in query port}` | |
| 25 KB error text full of control characters | detail clipped to 256 bytes, controls replaced | `plugin.returned_error` | |
| Panic | refused | `plugin.panicked` | 18 µs p50 |
| Log flood (1,000 × 64 KiB lines) | call succeeds; 100 lines kept, each cut to 1 KiB, 900 counted as dropped | | |
| Another tenant's record by id | `none`, exactly as for an id that does not exist | | |
| Manifest over any platform ceiling (all 8 limit fields), unknown scope, filesystem WASI | refused | `plugin.manifest_invalid` | |
| Re-publish `id@version` with other bytes, or the same bytes and wider scopes | refused; pinned tenants unchanged | `plugin.version_exists` | |
| Another publisher ships an existing id | refused | `plugin.publisher_mismatch` | |

After **every** attack the same host serves a score call and a handler call correctly. A concurrent test runs 100
attacks on 4 threads while 4 other threads make 800 score calls: all good calls succeed, all attacks are refused.
The suite runs with pooling + fuel, on-demand + fuel, and pooling without fuel (deadline only).

Routing checks also return codes: `plugin.hook_not_declared`, `plugin.disabled` (per-tenant kill switch, kept across
upgrade and rollback), `plugin.killed` (global kill of one digest), `plugin.not_installed`, `plugin.tenant_mismatch`,
`plugin.version_not_loaded`, `plugin.in_use` (unload refused while a tenant pins the digest),
`plugin.host_budget_exceeded`.

## Tenant isolation

- 1,800 plugin calls with every tenant-B id, through the honest handler and the hostile probe, for a coordinator,
  a tutor and a no-role user of A: **0 rows of B seen**, 0 events emitted.
- Every tenant-A id for the same three principals: the plugin sees the record **exactly** when Cedar allows it for
  the acting user (900 checks, 0 differences); tutors never receive the coordinator-only field.
- A record with no owner has no `owner` attribute in Cedar (it used to be `User::""`, which a principal with an empty
  user id matched).
- Events carry the tenant and plugin id stamped by the host; only successful calls reach the outbox.

## Upgrade, version pinned per tenant

Tenants A and B on `acme.score@1.0.0`; 2.0.0 loaded next to it changes nothing; B upgrades (one install of the 2.0.0
digest) while A makes 200 calls in another thread: A's scores never change, B's do; rollback of B is one install. A
manifest with wider scopes is only reachable as a new version with a new digest, and a tenant gets those scopes only
by installing that digest. A killed or disabled plugin stays so across upgrade and rollback. A digest can be unloaded
once no tenant pins it; its `id@version` stays reserved.

## Cost

Per-call overhead, fresh store + instantiate + one call + drop, 10,000 calls each:

| Config | Score (1 candidate) p50 / p95 | Handler (Cedar read + emit + output) p50 / p95 |
|---|---|---|
| On-demand allocator, fuel on | 16.1 / 21.1 µs | 34.6 / 43.3 µs |
| **Pooling allocator, fuel on** | **12.0 / 16.2 µs** | **31.5 / 37.3 µs** |
| On-demand, fuel off | 17.2 / 22.0 µs | 35.3 / 42.5 µs |
| Pooling, fuel off | 11.6 / 15.6 µs | 30.9 / 36.8 µs |

- A call on an already-made instance costs about 1 µs (0.5–1.2 µs across runs): nearly all of the 12 µs is
  instantiation. Pooling saves 20–25 %.
- In the handler, about 10 µs is the query port itself (Cedar point decision + lookup, measured natively): the sandbox
  is not the expensive part. Fuel costs well under 1 µs per call and about 4 % on the scoring loop: keep it on.
- Load (compile + import check + pre-link) is 11–13 ms per 30 KB component: done once per digest, cached.

Score function at **10,000 candidates** (ADR 022):

| Variant | p50 | p95 |
|---|---|---|
| WASM, one batched call, pooling + fuel (fresh instance included) | **0.66 ms** | 0.69 ms |
| WASM, batched, fuel off | 0.63 ms | 0.66 ms |
| WASM score + host top-20 selection | 0.71 ms | 0.83 ms |
| WASM, one call per candidate (10,000 calls, one instance) | 5.8 ms | 8.8 ms |
| Same formula in native Rust | 0.08 ms | 0.09 ms |

- 192 fuel per candidate (1.9 M for 10k, under 0.1 % of the 2 G manifest budget), peak guest memory 1.6 MiB.
- 4 threads: 3,300 calls/s, **33 M candidates scored per second**.
- WASM results equal native within 1e-6.
- WASM is ~8× native here. The formula is tiny, so the gap is most likely copying 10,000 records across the
  boundary (canonical ABI lift/lower) rather than the arithmetic; not split out in this spike.

## Verdict

**ADR 009: confirmed, with these rules added.**

1. **Fresh instance per call** from a pre-linked `InstancePre`, **pooling allocator**, **fuel and epoch deadline both
   on**. Fuel gives deterministic, fast stops (1 ms for a 20 M budget); the epoch deadline stops guest code that is
   not metered, with ~10 ms of ticker slack. **Neither can interrupt a host function**: the epoch is only checked in
   guest code. So every host function checks the call deadline on entry, and the query port carries the remaining
   time to the backend (here a port-side deadline; in production Postgres `statement_timeout` set from it, or an async
   port under a timeout), abandoning a slow query with `plugin.deadline_exceeded`.
2. **Imports are the first wall:** a component is refused at load if it imports anything its manifest does not declare,
   and each plugin gets its own linker holding only its world. No WASI by default; a WASI interface is linked only when
   declared, from a short allow-list (the clock, coarsened). Filesystem and network are not on the list.
3. **Scopes are checked on every host call; a denial aborts the call** (trap with the code) instead of returning an
   error the plugin could probe with. Reads go through the same query port as users (tenant from the call, Cedar for
   the acting principal, field rules); invisible and missing look the same.
4. **Every byte that leaves the guest is bounded before it is copied.** Host functions read lengths on guest memory
   and refuse before copying; outputs go through a host function, not an export's return value. All limits (fuel,
   timeout, memory, output, event count, event size, log lines, host bytes per call) have platform ceilings. Plugin
   text in refusals is clipped to 256 bytes and stripped of control characters. One exception: the scorer world has
   no imports, so its returned score list is copied by wasmtime; that copy is bounded by the guest memory cap and
   checked against the candidate count.
5. **A failed call has no effects:** events are buffered in the store and reach the outbox only on success.
6. **Install consents to a digest of code and manifest.** A published `id@version` is immutable, an id belongs to one
   publisher, old digests stay loaded while pinned. Upgrade and rollback are one install; they keep the tenant's
   disabled state. Kill switch per tenant and per digest; unload once nothing pins it. Signing (not built here)
   attaches to the publisher and the digest.
7. Reason codes from this spike join the ADR 024 registry (`plugin.*`).

Cost is not a reason to avoid plugins on synchronous hooks: ~12 µs per call, ~31 µs with a policy-checked read.

**ADR 022 (ranking cost at 10,000 candidates): answered, cost is not a blocker.** A plugin scoring function adds
**0.66 ms p50 / 0.69 ms p95** for 10,000 candidates in one call, fresh instance and limits included. Rules for the
Matching module:

- The scoring hook **must be batched** (one call per candidate set): per-candidate calls cost ~9× more (5.8 ms).
- The plugin receives candidate **features** chosen by the core (never the candidate query, never ids it could look up
  elsewhere); the core picks the top N and writes the reasons. The scorer world has no imports at all.
- Built-in pack scoring rules stay native (0.08 ms); WASM is for agency-specific formulas. If 0.7 ms ever matters,
  try a columnar candidate shape (one `list<f32>` per feature) before anything else.
- The real cost of ranking at 10k will be the candidate query (CEL → SQL + Cedar residual), not the score.

## Review fixes

An independent review of the first version (`53c0374`) asked for changes. No cross-tenant read was found. Each
finding now has a test; the ones expressible against the old API were run on `53c0374` first and **all 9 failed**
there (wider manifest re-published, other bytes re-published, missing ceilings, host copy of an 8 MiB output, kill
switch undone by re-install, unchecked unbatched path, unbounded refusal details, `User::""` owner match, later trap
labelled as memory). The publisher, outbox and slow-port tests need APIs that did not exist before (`load` with a
publisher, `Host::outbox`, `Data::with_latency`).

| # | Finding | Fix | Test |
|---|---|---|---|
| 1 | Pin covered bytes only; re-load could widen or break pinned tenants | digest = manifest + bytes, entries by digest, `plugin.version_exists`, `plugin.publisher_mismatch` | `upgrade.rs`: `republish_*`, `ids_belong_to_one_publisher` |
| 2 | No ceilings on events, event bytes, log lines | ceilings on all 8 limits + per-call `max_host_bytes` | `hostile.rs`: `manifest_cannot_ask_for_more` |
| 3 | Sizes checked after copying into the host | lengths checked on guest memory first; output via `set-output` | `host_alloc.rs` (counting allocator: +13 KB for an 8 MiB output) |
| 4 | Epoch cannot interrupt a blocking host call | call deadline checked in host functions; port takes the remaining time | `hostile.rs`: `slow_query_port_is_cut_at_the_call_deadline` |
| 5 | `install` re-enabled a killed plugin | install keeps the state; global kill per digest; unload | `upgrade.rs`: `kill_switch_*`, `global_kill_and_unload` |
| 6 | `score_unbatched` skipped checks | behind the `bench` feature and through the same checks | `bench_only.rs` |
| 7 | Plugin text unbounded in refusal details | clipped to 256 bytes, controls replaced | `hostile.rs`: `plugin_text_in_refusals_*` |
| 8 | `User::""` owner; memory label on any later trap; event test weak | owner attribute omitted; memory code only on the abort trap; outbox asserted empty | `isolation.rs`, `hostile.rs`: `later_trap_*` |

## Not covered

- Signing and review of packages; async hooks (`wasmtime` async + fuel yielding); a WASI-preview-2 guest built with
  full `std` (it imports many WASI interfaces and would be refused under rule 2, by design).
- Splitting the 10k-candidate time between boundary copy and computation.
- A real database behind the query port: the port deadline is simulated (backend latency + deadline in the port).
- A Rust guest that aborts for another reason right after a refused grow is still labelled `plugin.memory_limit`
  (both end in `unreachable`); a plugin that recovers from the refused grow keeps the code of whatever stops it.
- Plugin blocks (UI tiers, `docs/ui-config.md` §4.6) run on clients, not in this host; their `query`/`command` bridge
  should reuse the same scope check and reason codes.
