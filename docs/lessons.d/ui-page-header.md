# Findings: feat/ui-page-header

Same columns as [lessons.md](../lessons.md). UI conception Phase 1 (`spikes/s4-ui`): the page header block.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ph-1 | — | `page-header@1` (title, subtitle, icon) carries the page's main actions as the node's own `actions`, so they are pruned per principal like every other action, and a client without the block gets the update notice with no actions. Its heading is level 2: the shell already shows the page title at level 1 | `test/unit/page-header.test.ts` "actions are pruned per principal", "a client without the block"; `test/e2e/page-header.spec.ts` | 012 | enforced |
| ph-2 | — | Open for F0-a (shell/1): a page with a header may drop the shell's own title line, so the page shows one title | — | 012 | open |
