# Contract v34

- **Status:** frozen by `tools/contract/bump.py` from [contract v33](contract-v33.md), on branch
  `feat/people-counts` (D2, on main). Numbers follow landing order; on a conflict in
  `contracts/`, run `tools/contract/bump.py --redo`.
- **Frozen files:** `contracts/v34/surface.txt`; `http.json` and `http-modules.json` are v33's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: two keys on read-model counts and six counts on the tutoring pack's individual; nothing removed or
narrowed.

- Counts (`CountDecl`): `on` (a uuid field of the record the counted rows' `by` holds; default the id) and `where`
  (a field of the counted entity with declared values, options or lifecycle states, mapped to the values that count).
  A count still counts only the rows its reader sees, and counts nothing for a tenant with the counted entity's module
  off; a platform entity may now count a module's entity (references and relations still may not).
- The individual's list rows gain `pairs_provided` and `pairs_received` (active or paused pairs where the person's
  user is the provider or the beneficiary), `sessions_given` and `sessions_attended` (done sessions),
  `attendance_present` (present or late) and `attendance_recorded` (any recorded attendance), all sortable; the four
  pair and session counts filter too (`eq`, `range`, typed or `f.<count>=n`), counted under the reader's view.
- Counts may be listed in a blueprint's `list.filter`; `packs/<pack>/generated/filter-operators.json` lists them.

## Who must follow

- People pages: show the counts from list rows (a single record read carries no counts); the presence rate is
  `attendance_present / attendance_recorded` (none recorded: no rate). Sort rankings by `sessions_given`.
- "No active pair": `{"field":"pairs_received","op":"eq","value":0}`.
- Translations: `field.individual.*` for the six counts (English given).
