# Contract vnext

- **Status:** written by `tools/contract/bump.py` on branch `kgrpt/assessment-moments` (lane KG-RPT, G53), from main's
  newest version (v47); the merge queue numbers it at landing (`tools/merge-queue/renumber.py`).
- **Frozen files:** `contracts/vnext/surface.txt`; `http.json` and `http-modules.json` are unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

One reason code added; the `assessment` record gains a field. Nothing removed or renamed.

- `assessment.school_year` (int, 2000..2100, the calendar year the school year starts in): set at create, fixed
  after. A create without it is refused 422 `assessment.school_year_required`. Rows written before keep none.
- "One row per pupil, type, site and moment" is now per school year (unique index `assessments_once_a_year`), and
  the current-moment and moment-order rules read only the same school year: a pupil's next year opens its own
  start, middle and end.
- `school_year` is in the assessment list's filters and sort: `?f.person_id=..&f.site_id=..&f.school_year=..` lists
  one pupil's moments of one year together, each row with its `_can.edit` (false on an ended moment).

## Who must follow

- Clients creating assessments: send `school_year`.
- UI: the assessment edit page shows the year's moments as a read-only related list filtered on the current row's
  person, site and school year; order them start, middle, end by the moment value (the sort is alphabetical).
