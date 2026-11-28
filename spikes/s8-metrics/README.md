# Spike S8: metrics catalogue (ADR 025)

Each KPI is declared once in `catalogue/metrics/<id>.v<n>.yaml`. One compiler emits the app's tile query (kernel
tenant transaction, bound `tenant_id = $1`, RLS, Cedar residual) and the analytics views (`generated/analytics.sql`,
committed). The tests check that both give the same numbers as an independent oracle (the CEL interpreter, row by
row) for every tenant × metric × grain, that scoping holds on both sides, and that each check fails when its
protection is removed.

## Layout

- `catalogue/entities.yaml`: the analytics view of the pack's entities (refs, relations, party fields, closed lists).
  Columns, types and states come from the blueprints through the kernel catalog. `parties` is spike-local (slice 1
  has no Party yet).
- `catalogue/metrics/*.yaml`: the six KPIs. `catalogue/metrics.lock`: fingerprint per `(id, version)`, under the
  scheme its `scheme` line names (`src/fingerprint.rs`: definition, compiled SQL and only the inputs it reads).
- `src/catalogue.rs` (load and validate, reason codes), `src/ir.rs` (CEL to typed IR), `src/sql.rs` (both targets,
  the mutations), `src/oracle.rs` (independent evaluator), `src/db.rs` (app and BI paths), `src/seed.rs`.
- `sql/spike_local.sql` (parties table, protected like every tenant table), `sql/analytics_setup.sql` (owner role,
  schemas, BI mapping table).
- `tests/metrics.rs`: validation, lint, parity, scope, nullable semantics, mutations.

## Run

On the shared runner (holds one job slot; Postgres 17 in a container `ap-metrics-<slot>-pg`, removed at the end):

```sh
./run.sh test     # build, emit --check, all tests with S8_DB set
./run.sh emit     # regenerate generated/analytics.sql and catalogue/metrics.lock
cargo run --bin emit -- --relock   # only for a fingerprint scheme change: checks the old lock, then rewrites it
```

Without `S8_DB` the database tests are skipped (`S8_REQUIRE_DB=1` makes that an error).

Rust, not TypeScript: the app path must reuse the kernel's catalog, its Cedar access engine (typed partial
evaluation) and its SQL lint, which are Rust crates; the oracle uses the same CEL interpreter as the derived status.
