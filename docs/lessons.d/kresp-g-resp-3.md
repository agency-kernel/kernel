# Findings: kresp/g-resp-3

Same columns as [lessons.md](../lessons.md). Lane K-RESP, G-RESP-3 (UI parity audit 22 Dec).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kresp-g-resp-3-1 | On a phone a filter panel was the full desktop panel: every widget open above the list, selects as wide as their longest option, each change sent at once. A filter bar opened 100-400 px high on a config list | Below 768 px a filter panel (`presentation: auto`, the default) is a button with the active count that opens a modal bottom sheet. Its widgets change a draft, applied when the sheet closes, and its fields are full width. A filter bar starts folded behind its title and count. `inline` and `sheet` hold at every width | e2e filter-sheet.spec.ts at 375, 768 and 1440 px, unit filter-sheet.test.ts; mutations kresp-resp3-* | 012 | enforced |
