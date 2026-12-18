# Findings: uifix/nav-cap

Same columns as [lessons.md](../lessons.md). G133: the navigation file's item cap counts what each role set sees.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-nc-1 | The validator already limited the menu per declared role set and pattern after pruning (7 tabs, 12 sidebar entries, 12 in a group), but the schema also capped the whole navigation file at 40 items, so a tenant with several role sets of short menus was refused for the sum of menus no one person ever sees | A size limit counts what one principal receives (per role set, after pruning); a file-level cap is only a loose bound well above any one menu, never the limit that binds (raises the 40 named in uif0a-7 to 100) | `spikes/s4-ui/test/unit/walk.test.ts` ("G133: the file holds more than 40 items..."); `tests/mutations.d/ui-nav-cap.yaml` | - | enforced |
