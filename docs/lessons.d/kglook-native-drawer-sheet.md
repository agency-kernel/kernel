# Findings: lane KG-LOOK, kglook/native-drawer-sheet

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kglook-5 | kglook/native-drawer-sheet (G44): the native drawer region was an absolutely placed view, which on a device covers only the scroll content it sits in, not the screen, and the Android back button left the page instead of closing the drawer | On iOS and Android a drawer region opens as a sheet: a system modal (page sheet, slide) over the whole screen whose back button and swipe-down go to the drawer's `close` route; a browser keeps the fixed overlay the web renderer draws | `test/unit/native-drawer-sheet.test.ts` (fails on the old drawer), `test/e2e/native-drawer.spec.ts` (browser unchanged) | 012 | enforced |
