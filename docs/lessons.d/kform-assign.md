# Findings: kform/assign-auto

Same columns as [lessons.md](../lessons.md). Lane K-FORM.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kform-assign-1 | Sharing out a group's pupils reads its parts as the caller; one who sees only some of them would take a pupil of a hidden part for a free one and seat them twice (own review, before the push) | A command that decides from "nobody has it" first checks it sees everything that could have it, or refuses | `a_proposal_is_for_whoever_may_change_the_whole_group`; mutation `kform-assign-hidden-part` | - | enforced |
| kform-assign-2 | The proposal read only live parts, so cancelling a tutor's part made its pupils disappear without a word (pre-review) | An answer that shares people out accounts for everyone: each is placed or named as left, those of an ended part too | `the_pupils_of_a_cancelled_part_are_still_the_groups`; mutation `kform-assign-cancelled-part` | - | enforced |
| kform-assign-3 | A second way to write a roster applied the seats rule to the parts and forgot the group session it puts people back on (pre-review) | A new route over rows another route writes is tested against each refusal of that route, on every record it writes | `a_saved_split_is_held_to_the_rules_of_a_roster`; mutations `kform-assign-seats`, `kform-assign-group-seats` | - | enforced |
| kform-assign-4 | Two conditions that leave out whoever was taken off a roster could be removed with every test green (review of part 1) | A read over rows that end by a status, not by a delete, has a test with an ended row on each of its reads | `whoever_was_taken_off_is_not_shared_out`; mutations `kform-assign-taken-off`, `kform-assign-taken-off-before` | - | enforced |
