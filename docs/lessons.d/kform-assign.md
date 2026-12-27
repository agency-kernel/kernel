# Findings: kform/assign-auto

Same columns as [lessons.md](../lessons.md). Lane K-FORM.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kform-assign-1 | Sharing out a group's pupils reads its parts as the caller; one who sees only some of them would take a pupil of a hidden part for a free one and seat them twice (own review, before the push) | A command that decides from "nobody has it" first checks it sees everything that could have it, or refuses | `a_proposal_is_for_whoever_may_change_the_whole_group`; mutation `kform-assign-hidden-part` | - | enforced |
| kform-assign-2 | The proposal read only live parts, so cancelling a tutor's part made its pupils disappear without a word (pre-review) | An answer that shares people out accounts for everyone: each is placed or named as left, those of an ended part too | `the_pupils_of_a_cancelled_part_are_still_the_groups`; mutation `kform-assign-cancelled-part` | - | enforced |
