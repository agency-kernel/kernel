# Findings: kses/bulk-plan (k-session-bulk-plan)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| bplan-1 | Many pairs planned one form at a time; a run kept as one unit of work would lose all of it to one clash | A run over many records gives each its own unit of work and its own outcome, through the single act's own code, so no check is written twice | server `a_run_with_two_clashes_plans_the_others_and_names_the_two`; mutation `bplan-one-clash-stops-all` | - | enforced |
| bplan-5 | One line's start at the end of the calendar ended the whole run in a panic, after earlier lines were planned | Arithmetic on a time a caller sends is checked, and refused by line in a run | server `a_run_is_held_to_the_callers_rights_and_the_agencys_size` | - | enforced |
| bplan-2 | A run sent with half of what a repeat takes would have planned one session a pair, in silence | An input that means nothing without another is refused without it | server `a_run_that_repeats_plans_a_series_a_pair`; mutation `bplan-half-a-repeat` | - | enforced |
| bplan-3 | An ended pair is read-only, which guards its own row and not the sessions that name it | A run over records asks each one's read-only states itself | server `a_run_is_held_to_the_callers_rights_and_the_agencys_size`; mutations `bplan-ended-pair`, `bplan-size` | - | enforced |
