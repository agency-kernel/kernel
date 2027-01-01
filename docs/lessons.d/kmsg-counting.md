# Findings: kmsg/counting (N in a row, or N of the last M)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| mcount-1 | An alert could count over days only: not in the order things are planned, nor say that it told of the same ones already | "Too often" is a declared counting: what counts, what is skipped, which order, and rules of which the first reached is told, once until it went below | `tests::counted`, `a_run_goes_over_what_is_skipped_and_ends_at_the_rest`; mutations `kmsg-count-*` | 008 | enforced |
| mcount-2 | A count that reads a whole table, or another record's rows, at each write | A counting reads one record's rows by an index in the order they stand in, at most 60 on each side of now | `a_count_that_could_never_be_reached_is_refused`; mutations `kmsg-count-index`, `kmsg-count-own-pair` | 003 | enforced |
