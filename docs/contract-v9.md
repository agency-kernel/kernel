# Contract v9

- **Status:** frozen by `tools/contract/bump.py` from [contract v8](contract-v8.md) (main's newest: the declared
  conflict rules), on branch `feat/event-actor` (F18); redone with `--redo` after v8 landed first.
- **Frozen files:** `contracts/v9/surface.txt`; `http.json` and `http-modules.json` are v8's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: one optional field, no route, envelope or reason code changed.

- `JobEvent` (the event a planned automation job carries, `crates/kernel/src/automations/mod.rs`) gains
  `actor: Option<Uuid>`: who made the write a record event comes from (created, changed, state entered, command run),
  captured when the job is planned. Absent for time events, and absent (`skip_serializing_if`) in jobs planned before
  this version, which still deserialize.
- The `automations.yaml` model: a `when` condition may read `event.actor` (documented on `AutomationDecl::when` and in
  [automations.md](automations.md)). The file format string is unchanged.

## Who must follow

- Pack authors who write automation conditions: `event.actor` is available on record triggers only. A condition on a
  time trigger that reads it dead-letters the job with `automation.condition_error`.
- Nobody else: modules and HTTP clients see no change.
