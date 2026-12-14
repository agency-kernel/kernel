# Findings: lane KB, kb/theme-tabs

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kb-13 | kb/theme-tabs (G-THEME-27): a tab's 16 px padding, its 3 px indicator and the selected tab's `font.weight.strong` were fixed in the tab rules, and native tabs read the system colours instead of the tab tokens, so a tenant's tab colours reached the web only | Tabs read `tab.{paddingX,weight}` and `tab.active.{indicatorWidth,weight}` (new system tokens `inset.tab.x`, `border.width.heavy`), each defaulting to what the rules read before; native tabs read these and the tab colour tokens through `tabShape` | `test/unit/theme-tabs.test.ts`; mutations `kb-tabs-defaults-unchanged`, `kb-tabs-web-indicator-width`, `kb-tabs-native-indicator-colour` | 012 | enforced |
