# Findings: kses/pair-extend (f-pair-extend)

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Tests in `crates/server/tests/pair_extend.rs`; mutations in `tests/mutations.d/kses.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| pext-1 | Extending a series is all or nothing, so one taken slot in a term kept a pair from being extended at all | Extending a pair leaves out only the dates whose slot is taken and reports each with its clash; it keeps no key for them, so the next extension plans them once free. Any other refusal is still the whole extension's | `only_a_clash_on_the_same_slot_blocks_a_date`, `what_is_not_a_clash_is_told`; mutation `pair-extend-other-refusal` | 018 | enforced |
| pext-2 | An extension that writes only sessions would add them to a pair ended meanwhile | The pair is written in the same unit of work, with the version read, checked first on its own: an ended pair (read-only) and whoever may not change it are refused before anything is said of its sessions. An extension never shortens, and refuses where the caller sees no series | `a_refused_extension_changes_nothing`, `a_split_series_and_two_requests_at_once_plan_each_date_once` | 018 | enforced |
| pext-3 | Several pairs run while the caller waits | A request takes at most `series.extend_max_pairs` pairs (each agency's, never above the platform's), each its own unit of work and its own outcome | `several_pairs_extend_each_on_its_own` | 018 | enforced |
| pext-4 | The generator cuts its list at the series maximum without a word: a long extension answered 200, moved the pair's end and left weeks unplanned (review of this branch) | An extension that would pass the maximum is refused with the maximum; one that stops at the period's end says so in its answer | `what_is_not_a_clash_is_told`; mutations `pair-extend-refuses-past-max`, `pair-extend-tells-period-end` | 018 | enforced |
