# Findings: kid/family-code (f-family-code, a 6-digit code links a guardian to a person)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kid-fc-1 | A first draft minted a person for a record that had none, as the caller's update: the tutoring pack refused it (`individual.actor_not_member`), because who may be linked is its rule, and a kernel that set the person anyway would have gone around it. | A kernel shortcut never makes a link the pack's own rules decide: it starts from a record the pack already linked, and refuses the rest with its own reason. | `a_family_code_comes_only_from_who_may_edit_the_person` (`identity.family_code_no_person`); mutation `kid-family-no-person` | 006 | guarded |
| kid-fc-2 | rev5 #211: "a new code closes the open one" was a DELETE then an INSERT, locking only the record row. Two issues at once on two records of one person (`individuals.actor_id` is not unique) each closed nothing the other had written, and both codes stayed open. | A rule "at most one per X" holds only if the writes for one X are serialised on X itself (an advisory lock on its key), not on a row that X merely shares, and the database states the rule as a unique index. | `one_person_keeps_one_open_family_code` (30 pairs at once, from two records of one person); mutations kid-family-person-lock, kid-family-one-open-index | 006 | fixed |
