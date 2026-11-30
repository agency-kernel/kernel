# Contract v28

- **Status:** frozen by `tools/contract/bump.py` from [contract v27](contract-v27.md) (main's newest), on branch
  `feat/ref-item-programme` (back office lane KD2). Numbers follow landing order; on a conflict in `contracts/`, run
  `tools/contract/bump.py --redo`.
- **Frozen files:** `contracts/v28/surface.txt`; `http.json` and `http-modules.json` are v27's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: two entities and four reason codes; nothing removed or narrowed.

- The tutoring pack gains `ref_item` (D5) on the generic records edge: one taxonomy of the agency's reference lists,
  told apart by `kind` (subject, level, specialty, activity_type, activity, sport, theme, event_type), with `code` (unique per
  kind), `label`, `description`, `cycle`, `parent_id` (another item of the same kind), `min_age`/`max_age`, `modes`
  (multi: in_person, remote), `main`, `sort_order`, the read-model `parent_label` and an active → archived lifecycle (`archive`, `reactivate`).
  The kind is fixed at creation.
- It gains `programme` (D6) on the same edge: `label`, `code` (unique when set), `description`, `delivery` (in_person,
  remote, hybrid), `track`, `sort_order`, `starts_on`, `ends_on`
  and a draft → active ⇄ suspended → closed lifecycle (`activate`, `suspend`, `resume`, `close`; closed is
  read-only).
- Reasons (422): `ref_item.age_range` (minimum age above maximum), `ref_item.parent_kind` (a parent of another kind,
  or the item itself), `ref_item.parent_depth` (items nest one level only), `programme.dates` (ends before it starts).
- Access: every member of the agency reads both; only managers create, change and run their commands.

## Who must follow

- HTTP clients and the UI: show the four new reasons with their labels. Pickers of subjects, levels and the other
  lists read `/v1/records/ref_item` filtered on `kind`; only a manager is offered create, edit and the commands.
