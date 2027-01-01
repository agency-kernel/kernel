# Lessons from kds/search-chips

Same columns as docs/lessons.md; folded in after the merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-sc-1 | A list could not be searched for several people at once: a second name only narrowed the first | The search text holds one search a line and a record any of them finds is listed, as one condition inside the reader's view; the words of all lines count toward the limit | `crates/server/tests/people.rs` `a_search_matches_each_word_in_any_order`, and `memberships_edge.rs` "SEARCH BY A NAME" for a list that searches a looked-up name; mutations `kds-sc-any`, `kds-sc-any-name`, `kds-sc-view` | - | enforced |
| kds-sc-2 | Chips kept beside the search text would have to be added to the address, the kept list, the export and bulk actions one by one | The chips are lines of the one search text, so whatever carries the search carries them | `test/unit/search-chips.test.ts`, `test/e2e/list-remember.spec.ts`; mutation `kds-sc-typed` | 012 | enforced |
| kds-sc-3 | A search kept as a chip was lost when the page was left at once: the address waited for the text to rest | Only typed text waits; what a key press or a click settles is written at once | `test/e2e/list-remember.spec.ts`; mutation `kds-sc-at-once` | 012 | enforced |
