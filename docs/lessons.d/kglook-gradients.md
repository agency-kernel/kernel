# Findings: lane KG-LOOK, kglook/bundle-2 (G-THEME-3)

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kglook-8 | kglook/bundle-2 (G-THEME-3): the brand gradient reached only the side panel; a pack could not give its highlight tiles or its logo tile one, so the rehearsal's highlight cards and logo tile stayed flat | A surface that can take a gradient has `<part>.background.{start,end}`, both defaulting to its flat fill, and every text drawn on it lists both stops in its contrast pairs | `test/unit/theme-brand.test.ts` (G-THEME-3 test) | - | enforced |
