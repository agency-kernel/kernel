# Lessons of the person's status

Same columns as [lessons.md](../lessons.md). Lane K-PPL, k-person-status.

| # | Finding | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| person-status-1 | Someone who came back kept the exit date and reason of their last leaving, and a form sent them back with the new status | What a change of state makes untrue is emptied by the write that changes it (blueprint `clears`), whatever was sent for it | `leaving_gives_what_is_asked_and_coming_back_empties_it`; mutations `kppl-leave-back*`, `kppl-leave-sent` | 033 | enforced |
| person-status-2 | A form rule on the exit reason, a hidden field, read the status: whoever does not see the reason was refused any change of status | A condition on a field some do not see is a record rule with a `when`, asked of the rows it is about; what a change empties is not read by it | `a_rule_asked_of_an_emptied_field_reads_nothing_hidden`, `a_parent_adds_no_second_record_of_a_kind_and_none_closed`; mutations `kppl-leave-seen`, `-was`, `-other` | 004 | enforced |
