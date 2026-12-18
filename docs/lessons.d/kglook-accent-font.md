# Findings: lane KG-LOOK, kglook/bundle-2 (G-THEME-8)

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kglook-7 | kglook/bundle-2 (G-THEME-8): a pack could name a body and a heading family but not a display one, so a dashboard's figures could not take the brand's display face; and the native token build refused any component token of type fontFamily (no NativeWind namespace) | A new font role is a core token aliasing an existing one (`font.family.accent` → heading), read through a component token (`tile.value.family`) on web and native, defaulting to what rendered before | `test/unit/tile-tokens.test.ts` (G-THEME-8 tests; TILE_WAS) | - | enforced |
