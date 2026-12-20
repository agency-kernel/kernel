# Findings: uifix/tabs-variant

Same columns as [lessons.md](../lessons.md). G-PCC-PW8 (#183): a pack's page set `variant: scroll` on a tabs node.
The compiled doc and both renderers took it, but the page schema's strict tabs node refused the key at server start.
Only an `at` override for each size class could name it.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-tv-1 | A key every layer after the schema understood (`variant` on tabs) was refused by the strict page schema, so a pack could not use a renderer feature without repeating it per size class | A node property the doc and the renderers take is declared on its config node, with the values the renderers know (an enum, not a free string); a size class's `at` override still wins over it | `spikes/s4-ui/test/unit/tabs-variant.test.ts`, `spikes/s4-ui/test/e2e/tabs-variant.spec.ts` (drawn on web and native); `tests/mutations.d/ui-tabs-variant.yaml` | 012 | enforced |
