# Findings: ksrc/search-related

Same columns as [lessons.md](../lessons.md). Lane K-SRC, factory "lists".

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ksrc-sr-1 | An event could be found by its tutor and its first pupil only, never by another participant or a guest: those names are on rows of their own. | A search reads child rows, and a name looked up on them, under the reader's own view of both: it finds nothing the child's own list would not show, or a pupil learns who else comes. | server `event_guests`: `an_event_is_found_by_whoever_takes_part`; mutations `related-search-view`, `related-search-taking-part`, `related-search-own-list` | 039 | enforced |
