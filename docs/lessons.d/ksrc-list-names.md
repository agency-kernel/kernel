# Findings: ksrc/list-names

Same columns as [lessons.md](../lessons.md). Lane K-SRC, k-list-search-2.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ksrc-ln-2 | Searching a list by two looked-up names read a person for every row and word: 4 to 6 s over 40,000 sessions, for a tutor of ten too. | A search over a looked-up name asks its table once for the matching ids. Measure a new search on a year of rows and for a reader of few of them before listing it. | mutations `names-asked-once-view`, `names-asked-once-first`, `names-asked-once-named` | 039 | review |
