# Findings: lane K-DS (kds/bundle-4, k-chart-tooltip-bounce)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-ct-1 | At the foot of a page a chart's tooltip made the page higher, the row moved from under the pointer, the tooltip went and the page shrank, about once a second (G-PCL-35) | What shows on hover takes no room in the page: it is placed in the window, over its row where there is none under it | `test/e2e/chart.spec.ts` "THE TOOLTIP DOES NOT GROW THE PAGE", "THE TOOLTIP STAYS IN THE WINDOW", "THE TOOLTIP GOES WITH ITS ROW" | 035 | enforced |
