# Findings: uifix/table-cell-wrap

Same columns as [lessons.md](../lessons.md). G-PCC-PW7 (#108): a long unbroken value (a video URL) pushed a records
table's actions column out of its frame at 1280 px.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-tcw-1 | Table cells kept their default `overflow-wrap`, so an unbroken value set the column's minimum width to its whole length and the auto-layout table grew past its frame, the actions last and off screen | Only a cell whose value holds a long unbroken run (`breaksAnywhere`, 25 characters with no space) may break inside a word (`overflow-wrap: anywhere`, which, unlike `break-word`, lowers the cell's minimum width); on every cell it split short words at 1024 px (review #161), so it is set per value, never on all cells | `spikes/s4-ui/test/e2e/table-cell-wrap.spec.ts`; `tests/mutations.d/ui-table-cell-wrap.yaml` | - | enforced |
