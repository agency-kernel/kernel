# Findings: uifix/theme-size-schemes

Same columns as [lessons.md](../lessons.md). G-THEME-31: per-scheme theme values inside a size class.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-tss-1 | A theme could set values per scheme (`schemes`) or per size class (`sizes`), not both at once, so a phone could not have its own dark ground: a size value applied to every scheme and the demo walkthrough failed its theme column on the 8 phone screens | A size class's values may hold `schemes: { <scheme>: {...} }`, applied after that size's own values for its owner (pack, then agency), at that size and scheme only, and validated exactly like scheme values (declared scheme, known tokens, icon set, placement, contrast per scheme and size, body size floor); `schemes` is the one non-token key there and never reaches a compiled theme | `spikes/s4-ui/test/unit/theme-size-schemes.test.ts`; `test/e2e/theme-sizes.spec.ts` (G-THEME-31 cases: phone dark, phone light, wide dark); `tests/mutations.d/ui-theme-size-schemes.yaml` (5 entries); `kgppl-size-values-apply` re-pointed | - | enforced |
