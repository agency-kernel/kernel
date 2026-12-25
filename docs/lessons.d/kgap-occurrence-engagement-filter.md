# Findings: kgap/occurrence-engagement-filter

Same columns as [lessons.md](../lessons.md). Lane K-GAP, k-pair-and-member-fields (G-PCW-4).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-occurrence-engagement-filter-1 | A pair's page could not list its sessions: `occurrence.engagement_id` was a reference but not in the list's `filter`, so `f.engagement_id` was refused (`list.not_filterable`). | A reference a page lists by is declared in the entity's `list.filter`; as a reference, its filter matches inside the reader's view, so another agency filtering on the id finds nothing. | `crates/server/tests/pair_extend.rs` `sessions_are_listed_by_their_pair`; mutation `kgap-occurrence-engagement-filter` | - | active |
