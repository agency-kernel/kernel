# Findings: krpt/participation-search (a session's participants searched by name and by session)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| rpr-22 | A participation could be sorted by its person's name and its session's title but not found by them | A list searched by a looked-up name is tested for a reader who keeps the row and not the record it names: the title of a session moved out of their sites is neither shown nor found | `participations_name_their_party_and_session`; mutation `participation-search-title` | 004 | enforced |
