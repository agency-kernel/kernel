# Findings: lane K-DS (kds/paging-pager, ds-paging-web)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-pp2-1 | With numbers as the web's default no test looked at the simple pager any more, nor at the rows per page a remembering list keeps: either could go unseen | When a default changes, the choice that was the default gets a test of its own; a list that remembers keeps the rows per page with the page | `test/e2e/list-paging.spec.ts` "THE SIMPLE PAGER", "THE CHOSEN SIZE COMES BACK" | - | enforced |
