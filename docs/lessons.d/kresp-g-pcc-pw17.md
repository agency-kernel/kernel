# Findings: kresp/g-pcc-pw17

Same columns as [lessons.md](../lessons.md). Lane K-RESP, G-PCC-PW17 (a table cell's lead icon shrinks when its value wraps).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kresp-g-pcc-pw17-1 | A table cell's lead icon sits in a flex row beside its value. A flex item shrinks by default, so when the value wrapped the icon went from 16 px to about 8 px wide | An icon beside text in a flex row is `flex-shrink: 0`: only the text gives way. A wrap test forces the wrap with a narrow test style, so it holds on any width and with any data | e2e cells.spec.ts "G-PCC-PW17 web" (icon width and height on one line and wrapped); mutation kresp-pw17-icon-no-shrink | - | enforced |
