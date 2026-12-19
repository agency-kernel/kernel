# Findings: uifix/topbar-one-row

Same columns as [lessons.md](../lessons.md). G-PCC-PW6: the web shell's top bar wrapped to two rows at 1280 px.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-tb-1 | The top bar was a wrapping flex row, so a long page title pushed search and the bell under it at 1280 px (French titles are long) | From a medium window up the shell bar is one row: the title is the one item that gives way (ellipsis, full text in `title`; the page header shows it whole), the controls keep their size; a phone may still wrap | `spikes/s4-ui/test/e2e/topbar-one-row.spec.ts`; `tests/mutations.d/ui-topbar-one-row.yaml` | - | enforced |
