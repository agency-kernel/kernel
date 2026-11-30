# Contract v31

- **Status:** frozen by `tools/contract/bump.py` from [contract v30](contract-v30.md) (main's newest), on branch
  `feat/occurrence-fields` (lane KD3: D12, G51, G56, G60), landing after G16. Numbers follow landing order; on a
  conflict in `contracts/`, run `tools/contract/bump.py --redo`.
- **Frozen files:** `contracts/v31/surface.txt`; `http.json` and `http-modules.json` are v30's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: new route inputs, six reason codes, new fields; nothing removed. The answers of the module routes are
unchanged (the new fields show on the generic records edge).

- `POST /v1/occurrences` takes `meeting_type` (information, welcome, collective; a meeting's only), `audience`
  (tutors, guardians), `max_participants` (1 to 100), `theme_id`, `event_type_id`, `activity_id` (references to the
  agency's reference items of
  kind theme, event type and activity: another kind is refused `occurrence.reference_kind`, an archived item
  `occurrence.reference_archived` (422) when
  the field is set or changed, another agency's item
  answers 404 like an unknown one), `budget_other`
  (cents),
  `staff_fte` (full-time equivalents in hundredths), `staff_unit_cost` (cents), `organisers` (party ids, each a
  participation with role `organiser`), `engagement_id` and `delivery_mode` (in_person, remote).
- `POST /v1/occurrences/{id}/edit` takes the same details but `meeting_type` (scope `this` only; a JSON null clears
  one), from a caller who may create sessions only (403 otherwise, whatever the id). Details alone are written to any
  occurrence, a one-off included, without changing its slot, under the edit's past rule (`series.edit_past`).
- `POST /v1/series` takes `engagement_id` and `delivery_mode`; every occurrence of the series takes both.
- Occurrence records (generic edge) carry the new fields, the labels `theme_label`, `event_type_label` and
  `activity_label`, a computed `budget_total` (cents: `budget_other` +
  `staff_fte` × `staff_unit_cost` ÷ 100, rounded down; null when no budget is given) and, on lists, `head_count` (its
  participations). Series records carry `engagement_id` and `delivery_mode`.
- Reasons: `occurrence.organiser_not_a_member` (422): an organiser who is not a member of the agency the
  creator sees (an unknown id alike); `occurrence.organiser_required` (422, `field: organisers`): a field event or a
  collective meeting created
  without an organiser; `occurrence.meeting_type_not_meeting` (422): a meeting type on another kind;
  `occurrence.delivery_mode_mismatch` (422, `field`, `pair_mode`): a delivery mode other than the pair's.
- `meeting_type` on an occurrence, and `engagement_id` and `delivery_mode` on a series, are locked once created
  (`field.locked`). An `engagement_id` another agency owns answers 404, like an unknown one.
- Blueprint expressions: a computed read-model column may divide an int by a positive int literal (`/`, truncating).

## Who must follow

- The UI: the five creation drawers post to `POST /v1/occurrences` with a fixed `kind` (and `meeting_type` for the
  meetings) and the inputs above; offer the details on the edit with scope `this`; show the three new reasons.
- Pack authors: `/` in computed columns takes a positive int literal only (a load error otherwise).
