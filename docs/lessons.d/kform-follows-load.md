# Findings: kform/follows-load

Same columns as [lessons.md](../lessons.md). Lane K-FORM.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kform-follows-load-1 | Three walls of a load check (an internal field in a condition or a kind, an entity with no access rules) had no test; removing its 72 conditions in turn, 45 were noticed by no test: the cases tried whole declarations, so one refusal hid the next (review) | A check that refuses for many reasons has one case per reason, each changing one thing in an accepted declaration; before the push every refusal is removed in turn and the test must fail | `each_refusal_of_a_follow_stands_alone`; mutations `kform-follow-load-*` | - | enforced |
