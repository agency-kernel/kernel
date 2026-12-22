# Findings: kresp/g-uik-2

Same columns as [lessons.md](../lessons.md). Lane K-RESP, G-UIK-2 (UI parity audit 22 Dec).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kresp-g-uik-2-1 | People and pairs details open in the client as a row expanded in place (key-value cards with icon-tile headers); the renderer only had the drawer | Row details are config on the list (`row_detail`: cards with an icon, a title and 1-4 columns) and read only the fields the list's query returned, so they add no read path and show nothing the list could not; the toggle carries aria-expanded and aria-controls | e2e row-detail.spec.ts at 375, 768 and 1440 px (under its row, no extra request, keyboard open and close, no sideways scroll), unit row-detail.test.ts; mutations kresp-uik2-* | 012 | enforced |
