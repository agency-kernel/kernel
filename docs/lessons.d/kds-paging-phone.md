# Findings: lane K-DS (kds/paging-phone, ds-paging-phone)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-pp-1 | A phone list read on by offset loses a row when one before it is removed meanwhile, and shows one twice when one is added | Each further read starts at the last row held; another row there, or another total, means the list changed, and it is read again from its start. As many rows added as removed before that row show only at the next whole read | `test/unit/long-list.test.ts` "THE LIST AS IT IS NOW, EACH ROW ONCE" | - | enforced |
| kds-pp-3 | A cargo target directory shared by several worktrees gave one worktree's `fitness` (its root is compiled in) to another: the contract tests compared the wrong checkout and `bump.py` deleted a needed `contracts/vnext/` | One target directory per checkout; after a bump, look for your own change in `contracts/vnext/` | none yet: `fitness::root()` could refuse a root that is not the current checkout | - | open |
| kds-pp-6 | A list read again after a pull kept rows its reader was no longer allowed, a new start that failed dropped every row, and Retry after a failed pull read nothing | Rows stay only when the read failed on the way or in the server; Retry repeats the read that failed | `test/unit/long-list.test.ts` "A REFUSED LIST KEEPS NO ROW", "THE ROWS HELD STAY WHEN THE NEW START FAILS" | - | enforced |
| kds-pp-7 | After another filter was set, a phone list went on asking the server for the pages of the list it no longer shows | A read of several pages asks before each one whether its list is still the one shown | `test/unit/long-list.test.ts` "A LIST LEFT BEHIND IS NOT READ ON" | 012 | enforced |
