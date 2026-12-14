# Findings: lane KB, kb/shell-header-slot

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kb-9 | kb/shell-header-slot (G29): the walkthrough's mode switch is shell chrome, but mode-switch@1 could only sit on a page, so it had to be repeated on every page and vanished when the page changed | `mode_switch` on the navigation takes mode-switch@1's props and is drawn in the shell header on web and native. Each option is pruned like a route reference. The switch is sent only with two or more options left, and only to a client whose manifest lists mode-switch@1 | `test/unit/shell-header-slot.test.ts`, `test/e2e/shell-header-slot.spec.ts`; mutations `kb-header-switch-two-options`, `kb-header-switch-client-gate` | 012 | enforced |
