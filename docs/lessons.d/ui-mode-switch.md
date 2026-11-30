# Findings: feat/ui-mode-switch

Same columns as [lessons.md](../lessons.md). UI conception Phase 1 (`spikes/s4-ui`): the mode switch.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ms-1 | — | A page's modes (list or calendar, in person or remote) are explicit routes in a `mode-switch@1` (2 to 5 options), never a hidden condition on one document (UI conception 5.2). Each option is a route reference, so the compiler's deny-by-default prop walk drops the options a principal may not open; a switch left with fewer than two options draws nothing; the open option (route and arguments equal) is marked current | `test/unit/mode-switch.test.ts` "each option is pruned like a route"; `test/e2e/mode-switch.spec.ts` (web and native); mutation `ui-mode-switch-option-pruned` | 012 | enforced |
