# Findings: kgap/bundle-2

Same columns as [lessons.md](../lessons.md). Lane K-GAP, G-PCA-21 and the next row-0 gaps: renderer (`spikes/s4-ui`).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-bundle-2-1 | Option and state labels came only from the entity, one per tenant, so two lists of the same entity (pupils and adult helpers) could not word the same values differently; relabelling per cell would have missed the cards, the toolbar filters and a filter panel or bar targeting the list | A list's own value wording (`option_labels`) relabels the entity metadata once, where the list and the controls targeting it read it (`relabelMeta`); values and filters never change | `test/unit/option-labels.test.ts`, `test/e2e/option-labels.spec.ts` (web, native, cards; fail with relabelMeta a no-op) | - | enforced |
| kgap-bundle-2-2 | A new free-key map prop (`option_labels`) is refused by the refs fitness test until its key is in `REF_FREE_KEYS` | Every new map of names or labels in a block's props adds its key to `REF_FREE_KEYS` in the same change | `test/unit/refs.test.ts` free-key map test | - | enforced |
