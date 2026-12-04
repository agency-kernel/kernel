# Contract vnext

- **Status:** written by `tools/contract/bump.py` as `contracts/vnext/` on branch `feat/period-holidays` (back office
  lane KD2b: D7 + D8, and G101), from main's v36; the merge queue numbers it and freezes it when the branch lands.
  Migration `NEXT_period_holidays.sql`, numbered the same way.
- **Frozen at landing:** `surface.txt` changes; `http.json` and `http-modules.json` are main's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive except one narrowing: six reason codes, new fields and a command; a series in a period of another branch of
the org tree (a bypass of the period locks, kd2 #11) is now refused.

- `period` joins the generic records edge (G17) beside the scheduling module's `/v1/periods`, which is unchanged.
  New fields: `code`, `description`, `is_current` (school years only, one per org unit), `target` (int), `zone`,
  `scope` (national, regional, local), `recurring`. `kind` is a closed list: school_year, term, holiday (every
  existing period is a school year). An `archived` state, reached by the `archive` command (read-only): the pages' "delete", not named `delete` because fitness H4 forbids exempting a command name that is also the SQL and HTTP verb. `org_unit_id`
  is now a reference: a writer must see the org unit (`field.ref_not_found` otherwise, another agency's unit
  included). The org unit and the kind are fixed at creation.
- `ref_item` (G101): `type_id`, a reference to another item of the kind its own kind takes (an activity names its
  activity type; the pairs are declared in the pack), with the read-model `type_label`; filterable.
- Reasons: `period.current_kind` (422, only a school year is current), `period.current_taken` (409, another school
  year of the org unit is current), `period.current_archived` (422, a current year is unset before it is archived),
  `ref_item.type_kind` (422, a type of a kind this item does not take), `period.in_use` (409, series run in the
  period: its `starts_on` and `time_zone` are fixed and its `ends_on` may only move later). Two concurrent writes
  that each make a school year current: one answers `period.current_taken` (a partial unique index holds the rule).
- A series sits in a period of its own branch of the org tree: the period's org unit is the series' site or one of
  its ancestors. `POST /v1/series` with a period of another branch answers `field.ref_out_of_scope` (422,
  `{field: period_id}`), as does any write that changes a series' period or site out of it. A series' `period_id`
  is now a reference (`field.ref_not_found` for a period the writer cannot see; every member reads periods).
- The scheduling module's `GET /v1/periods` leaves archived periods out.
- Blueprints: an index may be partial and unique (`where` + `refused`: its violation answers that 409 reason); a lock
  may take `later: true` (its date, timestamp or int fields may still move later); a row's `edit` flag leaves such a
  lock out. A `ref` field may take `ref_covers: { target, unit }` (the target's org unit covers this record's unit,
  `field.ref_out_of_scope` otherwise), public type `manifest::RefCovers`.
- Access: managers now create, edit and archive periods everywhere in the agency; coordinators in their scope, as
  before; every member reads them.

## Who must follow

- HTTP clients and the UI: show the six new reasons. The series form offers the periods of the series' site and of
  the org units above it. Unset the current school year before setting another one, or
  archiving it. Holidays are periods of kind `holiday`, filtered by `zone`, `scope`, `recurring` and dates. An
  activity's type picker lists items of kind `activity_type`.
