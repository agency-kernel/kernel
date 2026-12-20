# Findings: uifix/bundle-8 (drawer leave)

Same columns as [lessons.md](../lessons.md). G-PCM2-DRAWER (#187): a route action in a learner's drawer to another page
with the same param name (`id`) made the page being left re-read its drawer's record with the next page's id (a 404
and a console error) while the next page's document was on its way.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-dl-1 | The host applied the new route's args to the scope at once, while the old page's document stayed on screen until the new one arrived, so the old page's drawers and queries ran with the next page's args | A page on screen reads only its own route: the next route's args apply when its document is on screen (the host holds the last route of the document's page meanwhile) | `spikes/s4-ui/test/e2e/drawer-leave.spec.ts`; `tests/mutations.d/ui-drawer-leave.yaml` | 012 | enforced |
