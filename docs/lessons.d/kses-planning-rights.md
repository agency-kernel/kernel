# Findings: kses/planning-rights (k-session-planning-rights, part 1: who plans, moves and cancels which session)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| plr-1 | Two ways to limit an act to listed roles existed, one per kind for a create and one per command, and neither knew a session's kind and mode together | One declaration (`access.doers`) says who creates, commands and moves which kind of record, and every path asks it where it asks the policies | server `an_agency_lists_who_plans_moves_and_cancels_each_kind` | 004 | enforced |
| plr-2 | A session gets a new time by the move command, by its own edit and by its series' | A limit on an act is put on the fields the act writes, not only on the command that has its name | server `a_series_follows_the_same_lists` | 004 | enforced |
| plr-3 | The page of what each role may do read the policies alone, and would have said a coordinator plans what their agency took from them | A list that narrows an act is told by every page that says who may act | server `the_page_of_rights_says_which_kinds_a_role_plans` | 004 | enforced |
| plr-4 | A list by kind refused the parts of a group session, another kind than the group's, so moving a group by whoever may move groups was refused | What follows from a write in its cascades is held to the lists of the first record only | server `a_group_session_takes_its_parts_with_it`; mutation `plan-rights-group` | 004 | enforced |
| plr-5 | A question asked of a right to stand for "is staff" (may create sessions) changed meaning when that right was narrowed | Before narrowing a right, find who reads it as something else | server `the_lists_take_nothing_but_the_acts_they_name`; mutations `plan-rights-details`, `plan-rights-any-kind` | 004 | enforced |
