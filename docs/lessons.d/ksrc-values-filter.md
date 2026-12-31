# Findings: ksrc/values-filter

Same columns as [lessons.md](../lessons.md). Lane K-SRC, factory "lists".

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ksrc-vf-1 | A page's filter over many values (a company, a club, a stage) loaded a whole list with the page, or had none. | A filter whose choices come from the data reads them when the reader opens it, from the list it filters and under that list's own filter; what is already chosen in it never narrows its choices, and a chosen record is shown by name, never by id. | `test/unit/filter-panel-values.test.ts`, `test/e2e/filter-panel-values.spec.ts`; mutations `values-under-the-lists-filter`, `values-not-narrowed-by-themselves`, `values-name-no-id`, `values-read-on-opening` | 039 | enforced |
| ksrc-vf-2 | The server refuses a third values read of an agency at once (`filters.busy`), and a client that shows it makes a short wait look like a fault. | A read refused only for being busy is asked again a few times, each after a longer wait, then said. | `VALUES: A BUSY SERVER IS ASKED AGAIN`; mutation `values-busy-asked-again` | 039 | enforced |
| ksrc-vf-3 | The choices of a panel left out the page's period, and its tab when the panel stood above the strip: they counted rows the list did not show (review). | What a block says about a list is asked under the state that list reads with (`stateOfTable`, then `tableFilter`), never put together again beside it. | `filter-panel-values.spec.ts` "of the list as its tab, its period and a refresh leave it"; mutations `values-under-the-tab`, `values-under-the-period`, `values-read-again` | 039 | enforced |
