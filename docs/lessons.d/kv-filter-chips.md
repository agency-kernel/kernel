# Findings: kv/filter-chips

Same columns as [lessons.md](../lessons.md). Lane KV: G76 filter chips.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kv-1 | The filter panel keyed widget state by field, so a "has a group" yes/no and a group picker on the same reference shared one `value`: answering yes also sent `eq "true"` for the picker | A filter panel's "has a related record" check is a yes/no over a reference: yes sends `is_not_empty`, no `is_empty`, and it shows only where the server serves both for the field. Its answer sits in its own slot (`present`), so another widget on the same field neither reads nor drops it; the panel reads such a filter back into both widgets | `spikes/s4-ui/test/unit/filter-panel.test.ts`, `test/e2e/filter-panel.spec.ts` (mutations `kv-filter-presence-kept`, `kv-filter-presence-served`) | 012 | enforced (renderer); the validator's operator check still assumes `eq` for yes/no (UIFIX line) |
| kv-2 | A long filter panel (up to 20 fields) pushed the list below the fold on phones | `more_after: n` folds the fields from index n behind "More filters" (open while one of them holds a value, with its own count); without it every field shows as before | `test/unit/filter-panel.test.ts`, `test/e2e/filter-panel.spec.ts` (mutation `kv-filter-more-default`) | 012 | enforced (renderer); `more_after` joins the panel's schema through lane UIFIX |
