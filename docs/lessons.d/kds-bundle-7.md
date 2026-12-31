# Lessons from kds/bundle-7

Same columns as docs/lessons.md; folded in after the merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-b7-1 | A `not` holding a term on a field a series leaves out kept the rest of it, so the series left out records the control keeps | A term left out inside a `not`, at any depth, takes the whole `not` with it | `test/unit/chart-series-unnarrowed.test.ts`; mutation `kds-b7-not` | 051 | enforced |
| kds-b7-2 | The legend said a series is not narrowed by every filter, the tooltip and the row's name gave its number without it | What limits a number is said wherever the number is | `test/e2e/chart.spec.ts` "G-PCL-34"; mutations `kds-b7-tip`, `kds-b7-row` | 051 | enforced |
| kds-b7-3 | A phone's "More" menu stayed open over the page chosen from it, and Escape did nothing | A menu belongs to the page it was opened on; Escape closes it and goes back to its button | `test/e2e/nav-more.spec.ts`; mutations `kds-b7-escape`, `kds-b7-chosen` | 012 | enforced |
