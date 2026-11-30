# Findings: fix/ui-renderer-g9-g10-g12

Same columns as [lessons.md](../lessons.md). Generic renderer bugs the demo pack found on the oakridge fixture.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| rf-1 | G9: leaving a page that reads a record by route param (the report page, `?id=`) asked for `GET /v1/records/<entity>/` with an empty id (404): the host renders the old document once with the new address's parameters before the new document arrives | The records API asks for one record or its trail only with an id; without one it answers nothing, and sends no request | `test/e2e/renderer-fixes.spec.ts` "G9" (mutation `ui-one-record-needs-id`) | 012 | enforced |
| rf-2 | G10: an action's `show_if` (a client-time rule over `row`) was applied by the mock renderer only: records table rows and the records detail showed every action | The records blocks evaluate `show_if` over the row and the page scope, for command actions and links alike; the server still decides whether the command may run | `renderer-fixes.spec.ts` "G10" (mutations `ui-row-action-show-if`, `ui-detail-action-show-if`) | 012 | enforced |
| rf-3 | G12: with no route in the address the host asked for `page.home`, which a tenant whose home is another page (`screens.home: page.learners`) had no document for | `page.home` (`HOME_ROUTE`) resolves to the tenant's `screens.home`, through its screen variants when `screens.routes` declares them, and the compiler always emits its documents | `renderer-fixes.spec.ts` "G12" (mutation `ui-home-route-is-tenant-home`) | 012 | enforced |
| rf-4 | A browser assertion of absence (`toHaveCount(0)`) passed before the list had loaded, so the first G10 test could not fail | Wait for what must be there (the row) before asserting what must not | the G10 mutations are caught | 012 | enforced |
