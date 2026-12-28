# Findings: krpt/programme-list (programmes found by their description, newest first)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| rpr-31 | A programme was found by its name and code only, and a list had no way to start with the newest | A list whose rows carry a text people remember searches that text too, for whoever may read the row; the moment of creation is the kernel's clock, never a caller's; rows older than such a column take the moment their id was made, for one shared moment would list them oldest first | `programmes_are_found_by_description_and_listed_newest_first`, `programmes_already_there_take_the_moment_their_id_was_made`; mutations `programme-search-description`, `programme-created-from-id` | - | enforced |
