# Findings: uifix/bundle-10 (filter-panel text widget)

Same columns as [lessons.md](../lessons.md). G-PCA-17 (#195): filter-panel@1 offered chips, ranges, presets, a reference
picker and yes/no, but no typed text, so a screen that needed "name contains" had to fall back to the filter bar.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-fpt-1 | The records API served `contains` on text fields and the filter bar used it, but the panel had no widget kind that emitted it | A panel `text` widget sends the trimmed text with `contains`, or `eq` when its `op` says so; it shows only where the server serves that operator on a plain (not date, boolean or reference) field; only `text` takes an `op` (`ui.filter.op_without_text`); typed text applies on Enter or blur, never per key; a saved term with another operator is not read back into it | `spikes/s4-ui/test/unit/filter-panel.test.ts`; `spikes/s4-ui/test/e2e/filter-panel.spec.ts`; `tests/mutations.d/ui-filter-panel-text.yaml` | 012 | enforced |
