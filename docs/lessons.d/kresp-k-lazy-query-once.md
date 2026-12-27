# Findings: kresp/k-lazy-query-once

Same columns as [lessons.md](../lessons.md). Lane K-RESP, gap G-PCL-32.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kresp-k-lazy-query-once-1 | A folded statistics section held a chart whose category names come from the schools list and a school filter over the same list: the lazy query budget counted the list a second time and refused the picker as a seventh read. Only pickers were counted once per query; folded blocks counted per reference. | The lazy budget counts each distinct declared read once: pickers, inputs and drawer sources by query and args (sorted; none and `{}` alike); a folded block by its query and everything it declares beside it, so a different `filter_from` or layer choice is another read (a key on query and args alone let six narrowed tables pass as one: pre-review); a picker over the list a folded chart names its categories from is not counted again. A chart's counts are another read than a list. The limit and the page-load budget are unchanged. | `test/unit/lazy-query-once.test.ts`; mutations `kresp-lq-chart-reads`, `kresp-lq-same-args-once`, `kresp-lq-block-narrowed` | - | done |
