# Findings: feat/ui-preview

Same columns as [lessons.md](../lessons.md). UI conception Phase 2 (`spikes/s4-ui`): the tenant preview.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| pv-1 | The demo tenant reads every row from the kernel's records API and its fixture data was empty, so a preview built with no server showed it empty | The tenant preview (`npm run build:preview`) screenshots every page of every tenant per role set and size class, light and dark, from the built app with no server: mock tenants read their fixture data; records tenants read a stub of the records API fed by `fixtures/tenants/<tenant>/preview.yaml` (fictional rows of pack entities, read only, no filtering or paging), never by the compiler, tests or product app | `test/unit/tenant-preview.test.ts` (rows are pack entities with their fields, example.test addresses); `npm run build:preview` reports pages with errors | 012 | enforced |
| pv-2 | — | Open: the catalogue (every block × examples.yaml case × theme, scheme, density) on the same generator; the screenshot set kept as the visual baseline; an axe scan of the preview pages | — | 012 | open |
