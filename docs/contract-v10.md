# Contract v10

- **Status:** frozen with bulk commands (planning step 6), on top of [contract v9](contract-v9.md) (main's newest).
- **Frozen files:** `contracts/v10/surface.txt`; `http.json` and `http-modules.json` are v9's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: no existing route, envelope, type field or code changed.

- `kernel_api`: `BulkItem` (record id, inputs, fields), `BulkResult` (item position, record id, `refused:
  Option<Reason>`), `BulkJob` (id, entity, command, job state, total, results so far).
- `kernel::automations`: `JobKind::Bulk`; `JobOutcome::Continued` (a chunk of a bulk job committed, the rest runs
  at its next claim) and `RunReport::continued`.
- Routes (generic edge section): `POST /v1/bulk/{entity}/{command}` (202, the job) and
  `GET /v1/bulk/{entity}/jobs/{id}` (the job's state, `total`, `processed`, per-item `results`, each `ok` or
  `refused`; 404 to anyone but the sender). See docs/automations.md "Bulk commands".
- Reason code `bulk.item_count` (422, `max`).

## Who must follow

- Code that matches every `JobOutcome` or `JobKind` variant (exhaustive `match`) adds the new ones.
- Clients may call the bulk routes; nothing they already call changes.
