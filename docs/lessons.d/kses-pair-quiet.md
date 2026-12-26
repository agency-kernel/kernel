# Findings: kses/pair-quiet (k-pair-lifecycle, part 3: a remote pair with no session goes inactive by itself)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| quiet-1 | "No session for a while" cannot be told from the pair alone, and a pair just resumed looks as quiet as before | What acts on silence counts every sign of life: a session of the two people in any state but cancelled, one planned however far ahead, a start still to come, and a change by staff, which starts the count again; and it counts no day on which none is due: not between two school years, nor from before the current one began | `a_pair_with_no_session_for_the_days_set_is_paused`, `between_two_school_years_no_pair_is_paused`, `a_year_that_has_just_begun_pauses_no_pair`; mutations `pair-quiet-*` | 018 | enforced |
| quiet-2 | A job that undoes what it did would also undo the same act by staff | What a job does is marked on the record, only the marked is undone, and any act by staff clears the mark | `a_pair_paused_by_itself_resumes_with_a_session_and_one_staff_paused_does_not`; mutations `pair-quiet-manual-*` | 018 | enforced |
| quiet-3 | Pausing a pair takes it off the list being read, so the next page skips as many | A sweep reads every page before it changes a row, and ends at an empty page, never at a short one: the platform may cut a page | `every_quiet_pair_of_the_agency_is_paused_and_no_other_agencys`, `a_read_cut_short_leaves_no_pair_out`; mutations `pair-quiet-every-page`, `pair-quiet-cut-page` | 018 | enforced |
| quiet-4 | One record a job could not write ended its run at the same place each day | A job over many records reports the one that fails and goes on | `a_pair_that_fails_stops_no_other`; mutations `pair-quiet-one-fails`, `pair-quiet-failure-said` | 018 | enforced |
