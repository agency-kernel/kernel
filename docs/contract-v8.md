# Contract v8

- **Status:** frozen with planning step 4 (declared conflict rules), on top of [contract v7](contract-v7.md)
  (main's newest: the record history).
- **Frozen files:** `contracts/v8/surface.txt`; `http.json` and `http-modules.json` are v7's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: no existing route, envelope or code changed.

### Blueprint `conflicts` (manifest)

`Blueprint` gains an optional `conflicts` (`ConflictDecl`): `starts` and `ends` (timestamp fields), `over` (uuid
fields, each its own occupancy), `ignore_states` (lifecycle states that take no slot) and `refused` (a declared 409).
Checked at load. The kernel refuses a create, update or command whose row overlaps another live row of the same
entity sharing a value in one of the `over` fields; adjacent ranges do not overlap.

### Reason code

| Code | Status | Params | When |
|---|---|---|---|
| `occurrence.conflict` | 409 | `conflicts`, `hidden` | the room, the provider or the beneficiary of the session is already booked at an overlapping time |

`conflicts` lists the conflicting records the caller may see (`id`, `on`: the fields shared, `starts_at`,
`ends_at`); `hidden` counts the others, which are never named. A dry run gives the same answer.

## Who must follow

Pack authors who want double-booking refused declare `conflicts` on the entity. Clients that show refusals render
`occurrence.conflict` with its visible list and its hidden count. Nothing else has to change.
