# Lessons from kds/history-changes

Same columns as docs/lessons.md; folded in after the merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-hi-1 | The server sent the old and new values of a change to the roles the agency lists, and the history block drew none of them | The history shows each value as the page's own fields do, a date with its year (a year may be all that changed); a reference is an id on the wire, so its name is read as the reader, 40 at most, and an id is never shown | `test/unit/history-changes.test.ts`, `test/e2e/history-changes.spec.ts`; mutations `kds-hi-*` | 012 | enforced |
