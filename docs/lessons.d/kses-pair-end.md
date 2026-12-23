# Findings: kses/pair-end-cascade (planning T7)

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Tests in `crates/server/tests/planning.rs`; mutations in `tests/mutations.d/kses.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| pec-1 | Ending a pair left its sessions planned, its place taken and both people's follow-up manager set. A cascade as the caller could not do it: a manager ends pairs but changes no session, a remote coordinator changes no person, and the ledger may be at another site | A command's cascade may run as a declared principal (`run_as`), judged by that principal's policies only, in the same unit of work; it takes fixed inputs, a `when` over the related record, and may clear fields. It never widens what the caller may do alone, and is skipped where the target's module is off | `ending_a_pair_finishes_the_job_once`, `a_pair_ends_without_the_matching_module`, `a_handed_over_cascade_is_checked_at_load` | 004, 008, 018 | enforced |
| pec-2 | A pair made without a proposal reserves no place, so giving one back on every end handed out a place another live pair held | A release is bounded by the commitment less the pairs still live, computed on the locked row | `an_ended_pair_frees_no_place_another_pair_holds` | 022 | enforced |
| pec-3 | One message per cancelled session would send a family dozens for one decision | The events of cascaded writes name the command they follow (`event.cascade`), so a pack announces the command once | `ending_a_pair_finishes_the_job_once` | 008 | enforced |
| pec-4 | A cascade's `when` could read a field the mask hides: the visible field it clears, or leaves, then told every reader of the record whether the hidden one was set (review). Listing the `record.x` selections would still have missed `record['x']` | A cascade's condition reads no internal field of its target, by name or by using the record whole; a field walker that guards a mask counts a whole use as every field | `a_handed_over_cascade_is_checked_at_load` | 004 | enforced |
