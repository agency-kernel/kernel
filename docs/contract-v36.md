# Contract v36

- **Status:** frozen by `tools/contract/bump.py` from [contract v35](contract-v35.md), on branch
  `kd4/membership-labels` (G73, lane KD4b). Numbers follow landing order; on a conflict in `contracts/`, run
  `tools/contract/bump.py --redo`.
- **Frozen files:** `contracts/v36/surface.txt`; `http.json` and `http-modules.json` are v35's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: a read-model declaration, `lookups`, and two list columns on memberships; nothing removed or narrowed.

- `read_model.lookups` (`LookupDecl`: `name`, `entity`, `by`, optional `on`, `label`): the `display` of the first
  record of `entity` (in id order) whose `by` holds this record's `on` (its id by default), read on list rows at read
  time under the reader's own view of `entity`; null when the reader sees no such record, and for a tenant with the
  target's module off. Nothing is stored, so `by` need not be unique. A lookup sorts (`list.sort`), never filters or
  searches (`list.not_filterable`). Checked at load: the target has an access map and a display with no timestamp
  or json field; `by` (target) and `on` (this record) are uuid fields, neither internal.
- Memberships list rows gain `person_label` (the individual linked to the membership's user id: `individual.actor_id`)
  and `org_unit_label` (the unit's name), both sortable. A single record read carries no lookups.

## Who must follow

- Admin lists of memberships (G73): show `person_label` and `org_unit_label`; a null means the reader may not see
  that person's directory entry (or the unit), so show the id or a dash, never fetch it another way. Sort with
  `sort=person_label` or `sort=org_unit_label`.
- Translations: `field.membership.person_label`, `field.membership.org_unit_label` (English and French given).
