# Contract v26

- **Status:** frozen by `tools/contract/bump.py` from [contract v25](contract-v25.md) (main's newest), on branch
  `fix/people-actor-link`. Numbers follow landing order; on a conflict in `contracts/`, run
  `tools/contract/bump.py --redo`.
- **Frozen files:** `contracts/v26/surface.txt`; `http.json` and `http-modules.json` are v25's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: one reason code and two relation keys; nothing removed or narrowed.

- Reasons (422): `learner.person_not_eligible`, no params: the person a learner record links (`person_id`) holds no
  learner membership at the record's site, or is an id nobody holds. A person whose learner membership there the
  writer may not see (a manager) refuses the write with the existing `access.forbidden` (403), as for a pair's
  provider (lesson pal-2).
- Relations (`RelationDecl`): optional `where` (a target text field equal to a literal) and `also` (a target field
  equal to one of the record's own fields) narrow the records a relation reads, for every reader of it (rules and
  guards, row flags, field masks); not on a cascade's relation. Absent keys change nothing.
- Record rules with `on_set` run when the write changes one of their fields, not when a write sends a field's
  stored value back unchanged (a create still runs every rule).
- The tutoring pack's learner record gains `person_id` (nullable uuid, the user id sessions, series and pairs name),
  in the create and update field lists. It is not unique, and existing records read it as null until staff link them.

## Who must follow

- Clients that create or edit learner records: may send `person_id` (or null to unlink) and should show
  `learner.person_not_eligible` on the field. Nothing changes for a client that never sends it.
- Translations: `reason.learner.person_not_eligible` and `field.learner.person` (English given).
