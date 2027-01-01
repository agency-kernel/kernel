Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| oldb-1 | The inbox built its address with `q.size ?`, which Safari before 17 does not know: it lost its whole query there, so the bell counted read messages and "older messages" read the first page again. The live query and the settings dry run had had the same fault, each mended alone | An address's query is written out (`String(q)`), never asked for its `size` | `audience-list.test.ts`, "no source asks a query for its size" over the sources of the web, phone and console apps; mutations `oldb-inbox`, `oldb-scan` | 018 | enforced |
