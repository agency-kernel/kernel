# Findings: kgview/lookup-filter (G-PCC-PW1, a list column through a declared 1:1 link, filterable)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgview-4 | A lookup (a column read through a declared link, masked per reader at read time) was to become filterable. A filter on a raw join or an unmasked copy would answer "which unit's hidden profile says Brest" by which rows come back, though the column itself reads null | A filter term on a derived column renders the same masked expression the list shows (the reader's own lookups, as for counts), never a separate join; a hidden target reads null and matches no value, in the rows, the total and the count endpoint | `lookup_filter.rs` `a_profile_the_reader_cannot_see_matches_no_filter` (a manager of one site, rows, total and count); mutation `kgview-lookup-filter-masked` | 004 | enforced (tier 1) |
