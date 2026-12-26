# Findings: kses/pair-referent-follows (k-pair-lifecycle, part 1: the pair's referent follows its people)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| follow-1 | The one who follows a pair and the one who follows its people were two entries to keep by hand, and drifted | What a write implies on related records is a declared cascade in the same unit of work: `assign` points a field at the record another relation finds, as a declared principal, only when the followed field changes | `a_pairs_referent_becomes_the_manager_of_its_two_people`, `an_assign_cascade_is_checked_at_load`; mutations `referent-follows-*`, `assign-hidden-when` | 018 | enforced |
