# Findings: uifix/header-greeting

Same columns as [lessons.md](../lessons.md). G40: a page header greets the signed-in person by first name.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-hg-1 | A home screen could not greet the person by name: page-header@1 had no binding, and the principal the compiler sees holds roles, never a name (documents are compiled per role set) | A per-person value on a compiled page is read at runtime through a binding the walk prunes like any other (here the person's own record, `self=true`), grouped in an optional object (`title_from`) so a principal who may not read it loses the binding alone, never the block; a text with placeholders always has a fallback for a row that is absent, refused or empty | `spikes/s4-ui/test/unit/header-greeting.test.ts`; `test/e2e/header-greeting.spec.ts` (web and native: fallback first, then the name; refused read keeps the fallback); `tests/mutations.d/ui-header-greeting.yaml` | - | enforced |
