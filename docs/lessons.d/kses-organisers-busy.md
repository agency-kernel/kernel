# Findings: kses/session-organisers-busy (k-session-states, part 1)

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Tests in `crates/server/tests/conflicts.rs`; mutations in `tests/mutations.d/kses.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| busy-1 | The overlap rule read the session's own fields, so an organiser (a participation) could run two events at once, or an event and a session of theirs | An overlap rule names the roster that also puts people in the slot, and is checked from both sides: when the session is written and when a roster row is created. The roster's person, role and record are fixed at create (checked at load) | `an_organiser_is_in_one_place_at_a_time`, `an_organiser_busy_at_another_site_is_only_counted`, `a_conflict_roster_is_checked_at_load` | 018 | enforced |
| busy-2 | A roster row and a move of its session each read what the other had not written yet | A roster row locks its session, then its person, before it looks; a write of the session locks its people the same way | `an_organiser_is_kept_in_one_place_by_concurrent_writers` | 018 | enforced |
| busy-3 | A lifecycle step runs the overlap rule too: a clash older than a new rule would have kept a session from starting | A rule added to live data judges the writes that put someone in a slot, never a step of the clock | `an_older_clash_never_keeps_a_session_from_starting` | 018 | enforced |
