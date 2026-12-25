# Findings: kgap/search-words

Same columns as [lessons.md](../lessons.md). Lane K-GAP, k-people-list-fields (G-PCW-22).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-search-words-1 | A list's `q` was matched whole against each search field, so a person's full name («Chloé Laurent», either order) or two words of a title that are not next to each other found nobody. | `q` is read word by word: each word matches one of the search fields (an AND of ORs), inside the reader's view as before; the words are bounded by a filter's declared terms (`records.filter_max_terms`), refused past it. | `crates/server/tests/people.rs` `a_search_matches_each_word_in_any_order` (SEARCH WORDS: …) | - | enforced |
