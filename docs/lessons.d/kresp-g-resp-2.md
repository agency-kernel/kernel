# Findings: kresp/g-resp-2

Same columns as [lessons.md](../lessons.md). Lane K-RESP, G-RESP-2 (UI parity audit 22 Dec).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kresp-g-resp-2-1 | Second sideways-scroll fix of the records table (after G-PCC-PW7's unbroken cells): six wide people lists were 1233-1525 px in a 1142 px card at 1440 px, the row actions off-screen; cards came only on a phone | A list fits its frame by config, measured: columns carry a `priority` and give way highest number first while the table overflows (named in a note, back when the frame grows), the row-actions column is pinned to the frame's end, `collapse_at` widens cards to a tablet | e2e table-fit.spec.ts at 375, 768 and 1440 px (no sideways scroll, table fits its frame, actions in view), unit table-fit.test.ts; mutations kresp-table-* | 012 | enforced |
