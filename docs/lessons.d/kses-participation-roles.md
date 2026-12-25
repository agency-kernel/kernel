# Lessons of kses/participation-role-labels (k-participation-role-labels)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| role-1 | The roles on a session were a plain text field, so lists, cards, filters and details printed their codes | A field that holds one of a few words lists them as options: the load then asks for their words in both languages. Look for every value in use first: tests and series held a fourth role, observer | `every_role_on_a_session_has_its_words`; mutation `participation-roles-have-words` | - | enforced |
