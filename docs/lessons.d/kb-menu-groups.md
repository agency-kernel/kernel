# Findings: lane KB, kb/menu-groups

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kb-7 | kb/menu-groups: the navigation's `collapsed` reached the compiled document but no shell read it, so every menu group was always open and none could be closed | A sidebar group is a disclosure button; `collapsed` is its start state; the group of the current page opens when that page is opened; the reader's choice holds until then | `test/unit/menu-groups.test.ts`, `test/e2e/menu-groups.spec.ts` (web and native); mutations `kb-menu-group-collapsed-start`, `kb-menu-group-current-opens` | 012 | enforced |
