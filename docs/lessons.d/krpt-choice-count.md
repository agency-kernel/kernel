# Findings: krpt/choice-count (at most so many choices)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| rpr-14 | A form asked for one to three choices could be sent with all of them: only the values of a list were checked, never their number | A `multiple` field says the most it holds (`max_count`), checked by one function for options and references and by the database; it names no least, as a list is written while it is filled (`requires` asks for one) | `a_list_holds_no_more_than_its_field_says`, `a_counted_list_is_checked_by_the_database`; mutations `count-*` | 035 | enforced |
