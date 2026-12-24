# Findings: boui/console-e2e

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| boui-25 | Walking the console against the real server found what route mocks hid: home said `GET /v1/settings/draft` "is not available yet" when it is on main, and every refusal read "Could not load this page: 403" | A console page is also walked against the seeded server, as each role, before its row is done: a mock answers what the test author expects, the server answers what it does | test/console/live/*.spec.ts (live.config.ts) | | done |
| boui-26 | A refusal showed the bare status | A refusal says who may see the page in plain words (403: the role, 401: the sign-in); only other failures keep their status | refusals.spec.ts; live/agency.spec.ts "a tutor" | | done |
