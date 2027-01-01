# Findings: kses/closed-school (k-session-planning-rights, part 3: a school that is not open)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| shs-1 | A suspended or closed school was read-only itself, yet sessions, series, extensions and moves were still planned there | A state that ends the work somewhere is asked on every path that plans new work there; what is there stays, and may be called off | server `a_school_that_is_not_open_takes_no_new_session`; mutations `shut-school-create`, `shut-school-series`, `shut-school-move`, `shut-school-longer`, `shut-school-series-longer`, `shut-school-last-day`, `shut-school-any-day` | 047 | enforced |
| shs-2 | The check reads a school's state as a system principal, so its refusal could tell a stranger that the school exists | A refusal from a state the caller may not read comes after their own right to the act (`dry_run` first) | server `a_shut_school_is_told_only_to_who_plans_there`, `a_shut_school_is_not_told_to_a_reader`, `nothing_runs_on_at_a_school_that_is_not_open`; mutations `shut-school-told`, `shut-school-reader`, `shut-school-pair-told`, `shut-school-last-told` | 004 | enforced |
| shs-3 | A tutor's commitment dates ran their series on through a path that skipped the check of the others | What every caller must hold is asked in the function they share, not beside each call | server `nothing_runs_on_at_a_school_that_is_not_open`; mutation `shut-school-commitment` | 047 | enforced |
