# Findings: uifix/bundle-9 (route row actions)

Same columns as [lessons.md](../lessons.md). G-PCB-16 (#193): a table's row actions took commands and calls only, so a
pack could not put an "open" eye on each row; the screen document's route action already had `icon` and `tone`, but
the schema refused them on a route and the compiler dropped them.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-rra-1 | The document type and the web renderer could draw an icon route action, but the page schema refused one in `row_actions` and the compiler dropped a route's look, so the capability was unreachable from config | A table's row actions take a route action with the same `icon` and `tone` as a command; an icon route action needs a label (its accessible name), and a route the reader may not open is dropped | `spikes/s4-ui/test/unit/row-route-action.test.ts`; `spikes/s4-ui/test/e2e/row-route-action.spec.ts`; `tests/mutations.d/ui-row-route-action.yaml` | 012 | enforced |
