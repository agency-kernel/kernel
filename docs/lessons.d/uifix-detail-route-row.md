# Findings: uifix/detail-route-row

Same columns as [lessons.md](../lessons.md). G42: a detail's route actions read the shown record.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-drr-1 | The compiler accepts `row.<field>` in a detail's route-action args and the records-door details pass the row, but the mock-door detail (web and native) passed it to command actions only, so a route action such as "Plan sessions for this learner" opened its page without the learner | A block that shows one record gives that record as `row` to every action it draws (command, route, link_from), on both doors and both platforms; which actions read it is the action's args' business, not the renderer's | `spikes/s4-ui/test/e2e/detail-route-row.spec.ts` (web and native); `tests/mutations.d/ui-detail-route-row.yaml` | - | enforced |
