# Findings: lane K-DS (kds/bundle-8)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-b8-1 | The made-up people list read a full name as one word and found nobody, while the server finds each word: a test pressed a name just before the list emptied, and was red about one time in six | A made-up answer searches as the server does | `test/unit/directory.test.ts` "A FULL NAME FINDS NOBODY"; mutation `kds-b8-words` | 012 | enforced |
| kds-b8-4 | A filter with a default whose choices could not be read said "Any" while that default filtered the list | What filters the list is named, whatever could not be read | `test/e2e/served-filters.spec.ts` "SERVED: WHAT FILTERS THE LIST IS NAMED"; mutations `kds-b8-any-web`, `kds-b8-any-native` | 039 | enforced |
