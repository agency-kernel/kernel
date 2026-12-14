# Findings: lane KB, kb/inbox-bell

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kb-14 | kb/inbox-bell: a person's unread messages were visible only on the page that holds the inbox block, so the shell had no way to say that something new had arrived | `navigation.bell` names an inbox query and the page that lists the messages; both are references, so the walk drops the bell for a role set that may not read the query or open the route; it is sent only to a client that draws inbox@1, and the validator refuses a query that is not of kind `inbox`; the count is the read model's unread messages with the inbox block's badge rule | `test/unit/inbox-bell.test.ts`, `test/e2e/inbox-bell.spec.ts`; security oracle (the document's `nav.bell` query and route are checked like every reference); mutations `kb-bell-walked`, `kb-bell-client-gate`, `kb-bell-inbox-kind` | 012 | enforced |
