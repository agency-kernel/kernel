# Findings: kses/session-within-pair-end (k-session-within-pair-end)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| pend-1 | A session of a pair could be planned after the pair's own last day, by staff and by its tutor: only the tutor's person record was read | Under `occurrence.within_commitment`, a session named for a pair, one or in a series, is within the pair's `commitment_ends_on` too, that day included; extending the pair moves the day with its sessions, and a series that follows its tutor's new end stops at the pair's own. Not covered, as for the tutor's dates (foll-5): the `move` command on its own (a rule cannot read a setting), the children a joint session takes along, a pair the caller may not see | `a_session_of_a_pair_stays_within_the_pairs_last_day`, `a_series_that_follows_its_tutor_stops_at_its_pairs_own_end`, `a_planned_session_meets_every_check_and_a_clash_names_only_what_the_tutor_sees`; mutations `pair-end-*` | - | enforced |
| pend-2 | A test counting the transactions of one request was red once in many runs: its set-up took 40 s, and the edge reads a tenant's limits again every 30 s, a transaction per key, which landed in the count (12 became 25) | A test that counts what a request does keeps every value read again on a timer for longer than the test, and does not raise its limit | `a_200_row_list_reads_its_flags_in_a_fixed_number_of_transactions` (25 with `edge.limits_refresh_seconds` at 0) | - | enforced |
