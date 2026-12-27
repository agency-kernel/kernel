# Findings: krpt/report-by-status (a report follows the state of its session)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| rpr-11 | A session the pupil did not come to asked its tutor for the lesson's ratings and a score: a form could be chosen by what the section copied when it opened, never by the state the session is in now | A `requires_when` entry takes `only_if`, a condition over the record and its fixed links, read at the write and by the row's flag alike; one that cannot be told asks. The flag tells it apart from the locks and guards: a lock on a record the caller does not see leaves the rest to the write, and had left a second tutor a hand-in that was then refused | `an_absent_pupils_report_asks_only_what_the_agency_lists`, `an_entry_asks_in_its_state_or_when_it_cannot_be_told`, `a_command_asking_by_a_related_hidden_field_is_refused_and_off`, `a_command_asking_by_an_internal_field_reads_it`, `a_cascade_run_asking_by_a_hidden_field_of_its_target_is_refused`; mutations `requires-only-if*`, `report-absent-not-scored` | 004 | enforced |
