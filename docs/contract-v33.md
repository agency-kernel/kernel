# Contract v33

- **Status:** frozen by `tools/contract/bump.py` from [contract v32](contract-v32.md) (D1's, landing now), on branch
  `kd6/vsc-report` (back office lane KD6, D15), extended on the stacked `kd6/assessment` (D16). Numbers: the next
  free ones (inbox all #22), migration 0015 and v33 after D1's 0014 / v32; on a conflict in `contracts/`, run
  `tools/contract/bump.py --redo`.
- **Frozen files:** `contracts/v33/surface.txt`; `http.json` and `http-modules.json` are v32's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: two entities and six reason codes; nothing removed or narrowed.

- The tutoring pack gains `vsc_report` (D15) on the generic records edge: a person's periodic service-commitment
  report with `person_id`, `site_id` (an org unit), `period_starts_on`, `period_ends_on` (set at create), the
  person's answers `hours` (0 to 744), `activities`, `difficulties`, and `submitted_at`, `validated_at`,
  `returned_reason` (incomplete, inaccurate, other), `returned_at`. Lifecycle to_enter -> submitted -> validated, and
  deleted: `hand_in` (submit: the person's own act; needs `hours` and `activities`), `approve` (validate),
  `send_back` (inputs `reason`, `detail` when the reason is other; back to to_enter) and `discard` (delete: from
  to_enter or submitted). Only to_enter takes updates. `approve` and `discard` also run on the bulk route
  `/v1/bulk/vsc_report/{command}`. The command names stay clear of the UI's own words (fitness H1); their labels
  read Submit, Validate and Delete.
- Reasons: `vsc_report.own_report` (409: approve, send back or discard a report about oneself),
  `vsc_report.period` (422: the period ends before it starts), `vsc_report.person_not_eligible` (422: the person
  holds no tutor membership at the report's site that the writer sees).
- Access: the person reads their own report and writes their answers; `difficulties` is internal (`view_internal`:
  the person and managers; coordinators read it masked and cannot write it); coordinators in their scope and managers
  read, open and validate. Guardians, the system timer and everyone else get 404, as for an unknown id; a deleted report is 404 to the
  person, and staff who may see it read it in state `deleted`.

- The tutoring pack gains `assessment` (D16) on the same edge: a pupil (`person_id`) rated at one `moment`
  (start, middle, end) of an `assessment_type` (learning, social) at a site (`site_id`), on seven points
  (`autonomy`, `motivation`, `organisation`, `understanding`, `participation`, `behaviour`, `confidence`: low,
  medium, high) with `remarks` and `ended_at`. Lifecycle ongoing -> ended (`end_moment`); an ended moment is
  read-only. Type, pupil, site and moment are fixed at create; one row per pupil, type, site and moment. The moment rules
  count per site on purpose: a writer sees every row of the sites they write at, so neither the rules nor the unique
  index answer about a row at a site the writer cannot see (no cross-site oracle).
- Reasons: `assessment.person_not_learner` (422: the pupil holds no learner membership at the site),
  `assessment.moment_open` (409: the pupil has an ongoing moment of this type), `assessment.moment_order` (409: a
  moment before one already ended).
- Access: coordinators in their scope and managers write; the pupil and their guardians read only; tutors, other
  pupils, other sites, other agencies and the system timer get 404, as for an unknown id.

## Who must follow

- HTTP clients and the UI: show the three new reasons with their labels; offer `approve`, `send_back` and `discard`
  to staff only (the row's command flags say which apply), `hand_in` to the person; `end_moment` and assessment
  edits to staff only, the family reads.
