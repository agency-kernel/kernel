# Findings: kt/table-tokens

Same columns as [lessons.md](../lessons.md). Lane KT, UI theme tokens for tables (`spikes/s4-ui`).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kt-3 | Table cells read `space.2` for their padding and header labels `font.size.small` / `font.weight.strong` (and a sortable header's button a fixed 600), so a tenant could not make a table airier or its header lighter without changing every part reading those tokens | Table cells read `table.cell.{paddingX,paddingY}` (a dense table halves the vertical one) and header labels `table.header.{size,weight}` (a sortable header's button inherits them); each defaults to what the rule read before, in every density (an alias follows density: the compileTheme hunk is the same as kt/field-tokens, rule kt-2 there) | `test/unit/table-tokens.test.ts` "table tokens default to what the table rule read before them", "table cell padding follows density", "table cells and header labels read the table tokens in the web renderer"; mutations `kt-table-defaults-unchanged`, `kt-table-padding-follows-density`, `kt-table-reads-tokens`; computed styles of every table cell in the tenant preview compared with main | 012 | enforced |
