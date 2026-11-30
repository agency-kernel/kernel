# Contract v22

- **Status:** frozen by `tools/contract/bump.py` from [contract v21](contract-v21.md) (main's newest), on branch
  `feat/report-field-types`. Numbers follow landing order; on a conflict in `contracts/`, run
  `tools/contract/bump.py --redo`.
- **Frozen files:** `contracts/v22/surface.txt`; `http.json` and `http-modules.json` are v21's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: three field-rule keys, a command key and four reason codes; nothing removed or narrowed.

- Field rules (`FieldRules`): `min` and `max` on an int field; `multiple` on a json field with `options` (a
  multi-select: a list of those options, each once). Absent keys are not serialized, so field metadata of fields
  without them is unchanged.
- Reasons (422): `field.too_small` (`field`, `min`), `field.too_large` (`field`, `max`), `field.repeated_option`
  (`field`, `value`). A multi-select value that is not a list of strings answers the existing `field.wrong_type`, an
  unknown value the existing `field.not_an_option`.
- Commands (`CommandDecl`): `requires`, the fields that must hold a value when the command runs; each empty one
  answers `command.field_required` (409, `command`, `field`), all in one answer, before the guards.
- The tutoring pack's report section gains `subject`, eight ratings (`rating_overall`, `rating_attention`,
  `rating_engagement`, `rating_participation`, `rating_understanding`, `rating_focus`, `rating_motivation`,
  `rating_autonomy`, 1 to 5), `activities` (a multi-select of reading, exercises, discussion, revision, test_prep,
  lesson), `cross_curricular`, `advice_to_pupil`, `message_to_pupil` and `message_to_parent` (text, at most 2000),
  updatable while a draft and locked with the section's text; and `coordinator_observation`, written by staff only
  through the new `observe` command on a handed-in section. `hand_in` requires the ratings, the subject, the summary
  and at least one activity: a hand-in with no summary, which answered `report_section.incomplete`, now answers
  `command.field_required` (one per empty field); an empty score row still answers `report_section.incomplete`.

## Who must follow

- Pack authors: declare a rating's range and a multi-select as field rules; json fields need a schema unless they are
  a multi-select.
- HTTP clients and the UI: field metadata (`rules`) may carry `min`, `max` and `multiple`; render a number input with
  its range and a multi-select for `multiple`; show the four new reasons with their labels (`command.field_required`
  names the field to fill). The report form must offer every field `hand_in` requires, or a section cannot be handed
  in.
