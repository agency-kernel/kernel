# Findings: lane KB, kb/native-fallback-after-prune

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kb-15 | g-native-fallback-after-prune (found by lane KN-3): the compiler chose the client fallback before it checked access, so on an older client that lacks a block, a principal who may not read that block got an "update the app" notice in its place (a History tab on native-1.0 for a role without the history query), where a newer client prunes the block. No data leaked, but the notice told the reader something was hidden and kept an empty tab. Review round 1 found the same gap in the authored-fallback branch (the author's fallback was sent for an unreadable block) | When the client lacks a block, the authored block's props are walked once, before any downgrade, authored fallback or update notice is chosen (a form's `row.<field>` bindings resolve as in the main walk): if any reference is denied, the block is pruned for access, as on a client that has it | `test/unit/fallback-after-prune.test.ts`; mutations `kb-fallback-prunes-unreadable-first`, `kb-fallback-authored-fallback-pruned`, `kb-fallback-form-rows-in-check`; security oracle 0 violations | 012 | enforced |
