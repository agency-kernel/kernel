# Findings: kid/access-end (k-access-end, access can be taken away)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kid-ae-1 | Memberships had no end: a role was taken away only by deleting the row, which loses the history, and every read (principal, reach, guardians, pair eligibility) counted every row. | A right that can end has its end on the row, and every read that grants it filters by it in one shared place (`live!`, `live_memberships`), at the kernel clock; reads that limit a right keep every row and fail closed. | `an_ended_role_closes_the_next_request_with_the_same_token`, `an_ended_guardian_is_not_reached`, `a_tutor_whose_role_ended_is_not_eligible_for_a_pair`; mutations `kid-live-*` | 004 | fixed |
| kid-ae-2 | Two admins ending each other at once would each see the other still live and leave the agency with none. | A "keep at least one" check takes a per-tenant lock before it reads, in a read-committed transaction, so the second writer sees the first's commit. Only a lasting admin (no end set) counts as the one kept: a stand-in whose role ends tomorrow would leave the agency with none. | `two_admins_ending_each_other_keep_one`, `an_admin_set_to_end_does_not_keep_the_agency`; mutations `kid-end-last-admin`, `kid-end-lasting-admin` | 004 | fixed |
