# Findings: person and site list labels on reports and assessments (back office lane KD6, G65)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kd6-labels-1 | vsc_report and assessment name their person by user id (`person_id`), which an individual holds as `actor_id` (not unique, lesson ia-1), so D1's stored reference labels (matched on the target's id) could not show the person's name. A first version added stored "keyed" labels to the kernel; it was dropped for G73's `lookups`, which read the display at list time under the reader's own view: nothing stored, nothing stale, no uniqueness to maintain, no migration. G65 is then two lookups per blueprint (person by `individual.actor_id`, site by `org_unit.id`), sortable | A label of a record named by a non-unique or non-id key is read at list time under the reader's own view of the target (a lookup), not copied | `report_lists_name_the_person_and_site_under_the_readers_view`, `assessment_lists_name_the_pupil_and_site_under_the_readers_view` (each reader reads the name and site exactly where they read the individual and the org unit); mutations `report-labels-reader-view`, `report-labels-view-in-sql` | 004 | enforced |
