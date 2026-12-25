# Findings: krpt/programme-roles (a programme limited to some roles)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| krpt-programmes-1 | A programme's name reaches a reader by its own list and by the records that name it (a window's label, a session's lookup): hiding it in the list alone would leave it on the others | A record limited to some roles is limited by its view policy, which every label, search and choice already follows, never by a filter on its own list; the test reads it from each place | `a_programme_limited_to_some_roles_is_hidden_from_the_others`, `a_session_and_a_series_carry_their_teaching_context`; mutations `programme-roles-hide`, `programme-roles-by-name` | 004 | enforced |
| krpt-programmes-2 | The setting that names the roles a programme may be limited to is the agency's own, and its editors are coordinators, whom a programme may leave out | A setting may narrow what a manager can choose, never what a record already limits: only added values are checked against it | `a_programme_is_limited_only_to_the_roles_the_setting_lists`; mutations `programme-limit-roles`, `programme-limit-roles-update`, `values-from-options` | 004 | enforced |
