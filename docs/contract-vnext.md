# Contract vnext

- **Status:** built by `tools/contract/bump.py` from contract v37 (main's newest), on branch `feat/reports-part2`
  (KD3b, D13 part 2). The merge queue numbers it when the branch lands (main's newest + 1).
- **Files:** `contracts/vnext/surface.txt` changed; `http.json` and `http-modules.json` are v37's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: one more value a count's `where` list takes, one refusal reason and new fields, labels and a count on the
tutoring pack's report section; nothing removed or narrowed.

- Counts (`CountDecl.where_in`): each listed value is now `Option<String>`. `null` in the list (`where: { score:
  [null] }`) also counts the rows where the field holds no value; it is refused at load on a field that always holds
  one. Listed values beside it are still the field's declared values. A count still counts only the rows its reader
  sees.
- Report sections (G58): `subject_1_id`, `subject_2_id`, `subject_3_id` (references to the agency's reference items
  of kind `subject`, active when set or changed; refused with `report_section.subject_invalid`, 422; another agency's
  item answers like an unknown id), `feeling` (`very_good`, `good`, `mixed`, `difficult`) and `comment`: editable by
  whoever may edit the section (its author and the site's coordinators) while it is a draft, locked with the other
  written fields after. All internal (`access.internal`): a family reading a validated section sees none of them.
- Report sections (G61): `occurrence_kind` (the session's kind, copied when the section opens, internal like the form;
  filterable with `feeling`, through the mask), the label `occurrence_title` (sortable), and the count
  `unscored_count` (its score rows without a score, as its reader sees them). Occurrences gain the display
  `{title}`. Sections opened before this version have no kind or title copy until a repair command fills them (GT12).

## Who must follow

- Reports pages: show scoring progress as `score_count - unscored_count` of `score_count` from list rows; list event
  reports apart with `f.occurrence_kind`. Late stays derived (status `draft` or `returned`, `due_at` before now).
- The in-person form: offer the agency's active `subject` reference items for the three subject slots, and name a
  chosen subject from that same list (there is no subject label: a label over an internal field is refused at load).
  Families never see the form.
- The site name of a section's session comes from the org tree the UI already reads (no site label yet).
- Translations: `field.report_section.*` and `option.report_section.feeling.*` (English given).
