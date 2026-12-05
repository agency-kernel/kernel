# Findings: lane KB, kb/inbox-block

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kb-6 | kb/inbox-block (review round 2, F1): the inbox query's validator exemption and the rule that a page left with only personal data shows nothing were new protections with no mutation entry | A query of kind `inbox` takes no fields, args or params; a page whose only bindings are personal queries shows nothing and is not linked | `test/unit/inbox.test.ts` "a records tenant declares the inbox query", `test/unit/modules.test.ts` "two tenants on one build"; mutations `kb-inbox-query-closed`, `kb-inbox-page-not-alone` | 012 | enforced |
