# Findings: kresp/followups

Same columns as [lessons.md](../lessons.md). Lane K-RESP, NITs left by the reviews of g-resp-3 and g-uik-2.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kresp-followups-1 | Review NITs. (g-resp-3) Turning a tablet while the filter sheet was open unmounted the sheet without applying its draft, so the inline panel showed values the list did not use. (g-uik-2) A row whose first cell was empty named its details toggle "Details: —", because the empty value's display text is a dash. Review (rev8) found the first fix applied the draft whenever the panel stopped being a sheet, open or not, so a saved view's filter the panel cannot show was dropped by widening the screen; closing an untouched sheet dropped it too (on main before) | A view that goes away does what closing it does: a filter sheet unmounted by the width crossing 768 px applies its draft. A draft is applied only once a widget or Reset changed it, so an untouched sheet never overwrites a filter set from outside. A control named after a row's first cell uses the row id when that cell is empty, never the empty-value dash | e2e filter-sheet ("screen widens", "saved view the panel cannot show"), row-detail ("first cell is empty"); mutations kresp-fu-* | - | enforced |
