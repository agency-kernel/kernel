# Findings: kgses/detail-show-if

Same columns as [lessons.md](../lessons.md). G10 verified: the records detail already filtered every action kind with
`show_if`; the e2e covered command and route actions, not a module call's.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgses-detail-1 | The G10 e2e proved `show_if` on the detail's command and route actions only; the detail's module call (`occurrences.edit`, a dialog opened by route) rendered through the same filter but no test would notice a call action escaping it | Every action kind on the records detail (command, route, call) follows its `show_if`; the e2e holds one of each | e2e `renderer-fixes.spec.ts` G10 (the series edit call shows only on online sessions); mutation `ui-detail-call-action-show-if` | 012 | enforced |
