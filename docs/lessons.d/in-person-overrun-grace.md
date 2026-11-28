# Findings: fix/in-person-overrun-grace (follow-up of planning step 9)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| in-person-grace-1 | Resolving the merge of #30 with main moved the in-person tutorial onto the blueprint's base `derived` (settled at `ends_at`), so its overrun grace was silently lost; the suite stayed green because no test pinned the in-person instants, and the series test that relied on settlement at the end hid it | Each variant's settlement instants are pinned by a test; a merge resolution that changes a variant's behaviour is reported in the PR as a behaviour change, never as test adjustments. Every pack variant declares its own `derived`; the base one is only the fallback | Kernel test `tests::variants::derived::an_in_person_tutorial_is_settled_after_the_grace_and_a_remote_one_at_its_end` (fails on main: in-person derivation planned at `ends_at`, not `closes_at`); manifest test `variants_choose_a_lifecycle_per_kind_and_mode` pins `[starts_at, closes_at]` | 018 | enforced |
