# Findings: kid/tutor-pupil (k-tutor-creates-pupil, part 1: a right given to one person)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kid-tp-1 | "Only a tutor given that right on their own record" had no way to be said: rights were per role (a list) or per site (a setting), and nothing read the caller's own record into the policies. | A right given to one person is a staff-set field on their own record of the kind that carries the role, read per request into that role's entity only; a closed record gives none, and nobody sets it on their own record, staff included. | `a_tutor_adds_pupils_only_with_their_own_right`, `a_tutor_adds_a_pupil_at_their_own_sites_once_listed`, `a_person_right_is_a_bool_staff_set_on_a_kind_that_carries_its_roles`, `nobody_links_a_record_with_a_right_to_themself`, kernel `tests::person_rights`; mutations kid-person-right-required, -kind, -set, -live, -own, -roles, -not-own-update, -not-own-wired, -not-own-link, -not-own-kind, -roles-empty | 004 | fixed |
