# Findings: krpt/feedback-correct (staff correct a complete feedback)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| rpr-18 | A record closed to its author was closed to everyone, so staff could not correct it | A lock may name the commands it lets through (`except`); every other writer, a plain update included, stays refused, and that command says who may run it and asks why: not its author, nor their guardian, nor the person it is about, whatever other role they hold or whoever they act for | `a_lock_lets_through_the_commands_it_names`, `staff_correct_a_complete_feedback_and_nobody_else`, `a_reader_who_coordinates_another_site_corrects_nothing`; mutations `feedback-correct-*`, `lock-except-*` | 004, 033 | enforced |
