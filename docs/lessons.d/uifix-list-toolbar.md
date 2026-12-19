# Findings: uifix/list-toolbar

Same columns as [lessons.md](../lessons.md). G-PCC-PW5 (#108), part 2 of 2: a records list drew every filter, the
view switch and export as labelled controls in its toolbar, where the existing screen folds the filters behind an
icon button with the active-filter count and shows export and the view switch as icon buttons.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-lt-1 | A list with several filters spent a row of controls on them before any data, and the reader could not see at a glance how many were set once they were out of sight | A list can fold its filters behind one button (`toolbar: compact`) whose accessible name says how many are set (`activeFilters`, an empty value unset) and which states whether the fold is open; an icon-only control always carries the name its label had | `spikes/s4-ui/test/unit/pager.test.ts` ("activeFilters"); `spikes/s4-ui/test/e2e/list-toolbar.spec.ts`; `tests/mutations.d/ui-list-toolbar.yaml` | - | enforced |
