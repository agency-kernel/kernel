# Findings: kresp/k-lazy-query-filter-panel

Same columns as [lessons.md](../lessons.md). Lane K-RESP, gap G-PCL-32 (orch #171).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kresp-k-lazy-query-filter-panel-1 | After G-PCL-32 counted a list once for pickers and a folded chart's category names, both statistics pages of a pack were still refused (7 lazy reads, limit 6): their school filter is a filter-panel@1 `ref` field in the folded region, and its query was counted as a folded block's own read, never the same as the chart's list. | A read is counted by what it reads, whichever block declares it: a filter panel's `ref` field, or `chips` over a reference, lists its options as a picker does (query, no args). | `test/unit/lazy-query-once.test.ts` "a filter panel’s ref field or chips over a reference"; mutation `kresp-lq-filter-panel-list`. | — | fixed |
