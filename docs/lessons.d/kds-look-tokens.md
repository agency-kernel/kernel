# Findings: lane K-DS (kds/look-tokens, ds-foundations)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-lt-1 | The page's sheet got a fill of its own, was drawn after the side panel and covered its shadow; the tests read the style, not what is drawn | The side panel is drawn over the sheet; a shadow is tested on the pixels it falls on | `spikes/s4-ui/test/e2e/side-shadow.spec.ts` "THE SHADOW IS SEEN" | 012 | enforced |
| kds-lt-2 | The main button and the sheet had no values of their own | A theme gives them; without values the page is as before | `spikes/s4-ui/test/e2e/look.spec.ts` "THE MAIN BUTTON FOLLOWS THE THEME", "THE SHEET FOLLOWS THE THEME" | 012 | enforced |
