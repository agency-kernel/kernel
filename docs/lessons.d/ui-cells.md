# Findings: feat/ui-cells

Same columns as [lessons.md](../lessons.md). UI conception Phase 1 (`spikes/s4-ui`): table cells.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ce-1 | — | A table column may add a registry icon before its value and a muted second line from another field of the row (`icon`, `secondary`, both optional). The value keeps its format and tone; an unknown icon draws nothing; a column with neither renders exactly as before | `test/unit/cells.test.ts`; `test/e2e/cells.spec.ts` (web and native) | 012 | enforced |
| ce-2 | — | Open for F0-a's walk: `secondary` is a field reference (checked against the query's fields like `field`) and `icon` an icon name (checked with `isKnown`); until then an unknown field shows `—` | — | 012 | open |
