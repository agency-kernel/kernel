# Findings: kgap/bulk-select

Same columns as [lessons.md](../lessons.md). Lane K-GAP, k-bulk-select (G-PCW-5).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-bulk-select-1 | `bulk-bar@1` read its table's selection from page state (`selection:<table>`), but `table@2` drew no selection column and nothing wrote that state, so a bulk bar never had rows to act on. A block that reads state another block writes was shipped with only one half. | A table a bulk bar targets draws a selection column (rows and a page box, web and native) that writes `selection:<table>`; the bar clears it after a job. A block reading page state lands with the writer of that state and a browser test across both. | `test/unit/bulk-bar.test.ts` (BULK SELECT: A TARGETED TABLE HAS NO COLUMN), `test/e2e/bulk-select.spec.ts` (THE BAR DOES NOT SEE THE PICKED ROWS, THE SELECTION STAYS AFTER THE JOB) | - | enforced |
