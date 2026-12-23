# Findings: boui/console-operators

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| boui-23 | The design's team table has a second sign-in step and a last sign-in, and its Support access tab an endpoint name; the landed operators endpoint gives none of these | A column or an endpoint name the server does not give stays off the page: a missing endpoint reads "not built yet", never a guessed path | support.spec.ts "the team" (header is Who, Can do, Added), "support access and activity say what they wait for" | | done |
