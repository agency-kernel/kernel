# Lessons from kds/banner-by-time

Same columns as docs/lessons.md; folded in after the merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-bn-1 | A page could not say "cancelled", "nobody has joined" or "opens in 12 minutes": a block's `show_if` reads the roles and settings, never a record, so each such banner would have been code of its own | A banner bound to one record is `notice@2`: a field's values, a start and an end in minutes around a time field, all held or nothing drawn; it comes, counts down and goes by the server's clock; a field the reader may not see draws nothing, and an older app shows nothing in its place | `test/unit/timed-notice.test.ts`, `test/e2e/timed-notice.spec.ts`; mutations `kds-bn-*` | 012 | enforced |
