# Findings: boui/ds-console-1

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| boui-59 | The console's aliases (`--ink: var(--color-text-default)`) were declared on `:root`, and the agency's theme set on `.layout` did not reach them: a custom property that names another is worked out where it is declared and inherited as a value | Where a part of the page takes other tokens, it declares again every alias that reads them, on the same element | console-look.spec `the agency's console draws in its own theme` (the page under the menu and the tab line read the agency's values) | | done |
| boui-60 | The first colour pass put the selected settings area and the segmented track on `color.surface.raised`, the page's own ground, so the agency console showed no selection; only a screenshot showed it | A selected or pressed part reads the component token made for it (`choice.*`, `color.brand.soft`), never the ground it sits on; look at both consoles after a token pass | screenshots of both consoles at 1280 px before the push | | done |
