# Lessons from kds/landing-by-state

Same columns as docs/lessons.md; folded in after the merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-ld-1 | The server answered where a person lands by their sign-up state (`GET /v1/me/landing`) and no app asked: everybody opened on the same home | The home asks once per opening, waits 1.5 s at most (after a write, when nothing waits on it, a minute), and shows that page only while something of it is left for the reader; a followed address of any other page is never replaced (one of the home, with parameters or not, is the home); the last answer is kept per person for an opening without network and goes at sign-out | `test/unit/landing-by-state.test.ts`, `test/e2e/landing-by-state.spec.ts`; mutations `kds-ld-*` | 012 | enforced |
