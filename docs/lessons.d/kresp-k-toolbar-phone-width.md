# Findings: kresp/k-toolbar-phone-width

Same columns as [lessons.md](../lessons.md). Lane K-RESP, gap G-PCL-24 from a pack's phone walk.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kresp-k-toolbar-phone-width-1 | A compact list toolbar (search, filters, view toggle, export) kept the full toolbar's 12rem floor on its search box, so on a phone (320 to 390 px) the last icon wrapped to a second row. | A compact toolbar marks itself (`data-compact`) and its search box shrinks first, to a floor it still types in, so the search and its icon buttons keep one row on a phone; a wide toolbar keeps its search box. | `spikes/s4-ui/test/e2e/toolbar-phone.spec.ts` at 320, 360, 390, 414, 768 and 1440 px; mutations kresp-tb-search-shrinks, kresp-tb-marked-compact | - | checked |
