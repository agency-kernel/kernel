# Findings: kconn/erase-block

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row k-account-delete.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| erase-4 | A person has two ids, and which one a field holds is written nowhere: the first grammar asked each pack to say it, and a wrong answer would have left the person there in silence | A declaration does not ask for what its author cannot check; the platform looks for both ids | `an_erase_that_leaves_a_field_undecided_is_refused_at_load` | 048 | enforced |
| erase-5 | A case of a table of refusals passed for another reason: it looked for `clear: id`, and the next rule's message began with the same words, so the rule it named could be removed | A refusal's test looks for the words only that refusal says | `an_erase_that_leaves_a_field_undecided_is_refused_at_load`, mutation `erase-state-kept` | 048 | enforced |
| erase-6 | The block emptied a pair's notes with either party: erasing a tutor would have taken what the family of a pupil still reads | Before a field goes, ask who else needs it: the way of each person is written apart | review | 048 | rule |
| erase-7 | A column of an index can be written `name DESC`, and a comparison with the field's name missed it | Compare an index column without its order | mutation `erase-unique-sorted` | 048 | enforced |
