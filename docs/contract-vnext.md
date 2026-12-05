# Contract vnext

- **Status:** written by `tools/contract/bump.py` on branch `kgrpt/vsc-report-generate` (lane KG-RPT, G54), from
  main's newest version (v50); the merge queue numbers it at landing (`tools/merge-queue/renumber.py`).
- **Frozen files:** `contracts/vnext/surface.txt`; `http.json` and `http-modules.json` are unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: one route, one reason code, one config key. Nothing removed or renamed.

- `POST /v1/period-reports` (`?dry_run=true` previews): body `{ site_id, period_starts_on, period_ends_on }`, nothing
  else. Opens, as the caller, one `vsc_report` in `to_enter` for each person the blueprint holds eligible at the site
  (its `person_site_tutor` relation) who has no report for that site and period start yet. Answer 201
  `{ items: [<report>...], skipped: <n> }` (`dry_run: true` on a preview, nothing stored). A site the caller may not
  see is 404 like an unknown one; the kernel's create checks apply to each report, all or nothing.
- Reason `report_period.too_many` (409, param `max`): the site has more eligible people (or existing reports) than
  `report.period_batch_max` (int, default 200, min 1, max 1000, platform and pack scopes); nothing is opened.
- A person counts as having their report when the caller sees any report of theirs for the site and period start, a
  deleted one included. No unique index: two batches run at the same moment for one site can both open a person's
  report (the manifest has no partial index, and a deleted report must not block one opened again by hand).

## Who must follow

- UI: a site page may offer "open the period's reports" as a route form posting the three declared inputs, with a
  preview; show `skipped` and `report_period.too_many`.
