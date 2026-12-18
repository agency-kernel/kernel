# Findings: uifix/drawer-query-idle

Same columns as [lessons.md](../lessons.md). G9: a drawer's page data entry waits for the drawer.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-dq-1 | The host ran every page data entry on load, so an entry only a drawer reads (`args: { f.group_id: params.id }`) was sent with an empty argument while the drawer was closed: a wasted list query, a refusal or warning on the pack's build, and rows that belonged to no record | A page data entry that reads a drawer's `open_on` argument is not run while that argument is absent, on every client (one helper in the shared host: `runtime/src/drawers.ts` `idleEntries`); it reads as no rows until the drawer opens | `spikes/s4-ui/test/e2e/drawer-query-idle.spec.ts` (web and native: closed sends nothing, opened sends the id); `tests/mutations.d/ui-drawer-query-idle.yaml` | - | enforced |
