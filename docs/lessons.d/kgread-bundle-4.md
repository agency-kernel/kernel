# Findings: kgread/bundle-4

Same columns as [lessons.md](../lessons.md). Small tier-2 rows, one commit each (lane-common PR size).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgread-bundle-4-1 | A family's sessions page offered one status chip per session state, staff-only states included (in progress, archived...): a filter panel's chips listed every state of the field, with no way for a page to name the ones its audience may see (product audit, 20 Dec) | A chips widget takes `options`, the values it offers in their order, out of the field's own; the compiler refuses `options` on any other kind | `test/unit/filter-panel.test.ts` (chips `options`), `examples.yaml` `chips-options`; mutations `kgread-chips-options-*` | - | enforced |
