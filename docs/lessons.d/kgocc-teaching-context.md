# Findings: kgocc/occurrence-teaching-context

Same columns as [lessons.md](../lessons.md). A session's teaching context (G-PCB-4).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgocc-teaching-context-1 | Review round 1: only one of the new reference checks had a refusal test of its own; a programme or a series' reference could lose its check unnoticed | Each reference of the context is declared (`ref: programme`, `ref: ref_item` with `ref_where: { kind }`) on occurrence and series alike, and each has a refusal asserted on its own message: wrong kind, unknown id and another agency's item all answer 404 `field.ref_not_found`. The programme's name is a read-time lookup (under the reader's view), so the ref is no load-time need of a stored label | `planning_server.rs` `a_session_and_a_series_carry_their_teaching_context`; mutations `teaching-context-occurrence-subject-kind`, `teaching-context-occurrence-programme-ref`, `teaching-context-series-level-kind`, `teaching-context-series-programme-ref` | 004 | enforced |
| kgocc-teaching-context-2 | Review round 1: the module stored a series' context as given and merged it over the generated fields, so an in-process caller could override `site_id` or `series_id` | `Planner::create` refuses a context key outside `CONTEXT` (`field.unknown`, as `check_details` does for occurrences), and the generated fields are written over the context, never under it | same test (in-process call); mutation `teaching-context-series-keys` | — | enforced |
