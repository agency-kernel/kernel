# Findings: ci/closed-port-tests

Same columns as [lessons.md](../lessons.md). A merge queue run went red on a branch that had nothing to do with it.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| closed-port-1 | `a_question_that_never_left_costs_nothing` took a free port, dropped it and expected nobody there. Its own fake servers start after that and one can be given the same port: it answered, and the question counted | A test that needs a port where nobody answers binds a socket and holds it without listening; it never frees a port and hopes | Review; the two tests that did it hold theirs now (`adapter-ai-http`, `adapter-push-http`) | none | planned |
