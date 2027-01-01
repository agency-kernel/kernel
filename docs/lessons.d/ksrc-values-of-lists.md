# Findings: ksrc/values-of-lists

Same columns as [lessons.md](../lessons.md). Lane K-SRC, factory "lists".

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ksrc-vl-1 | The server listed the values of a field that holds several records, and the page refused to draw them. | A widget sends the operator its field is served: `contains_any` where a row holds several values, `in` where it holds one. | `test/unit/filter-panel-values.test.ts`; mutations `values-of-a-list-any-of-them`, `values-of-a-list-of-choices` | 039 | enforced |
