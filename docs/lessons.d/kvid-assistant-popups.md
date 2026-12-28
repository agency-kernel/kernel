# Findings: kvid/assistant-popups

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Mutations are entries of `tests/mutations.d/kvid.yaml` (`scripts/mutate.sh --only <id>`); each was run on this
branch: its test passed unmutated and failed with the protection removed, with the assertion named in `fails_with`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kai-7 | The in-call assistant's question box (f-ai-session-assistant-page) did not hold popups back, so a popup could open over a question being typed (ADR 036). The UI unit test that catches it runs in no CI job, so the branch landed and main was red. | A block a person types in holds popups back while it is shown and holds unsent text or a send in flight (`useHoldPopups`; a hidden block that keeps its text holds none), or is named in popups.test.ts with why it need not. The condition is a pure function with its own unit test: the file scan only sees that the hook is called. popups.test.ts now runs in s4-checks. | Unit `popups` "every block a person types in holds popups back" (now a step of s4-checks.yml); unit `video-call-assistant` "the panel holds popups back while a question is typed or asked". Mutations `kai-page-holds-popups-over-a-question`, `kai-page-hidden-holds-nothing`, `kai-page-holds-while-asked`. | 036 | new |
