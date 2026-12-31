# Lessons from kds/help-by-mode

Same columns as docs/lessons.md; folded in after the merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-hm-1 | An agency with a help line of its own for remote work had one number for everybody; the first answer was a second pair of settings named after the mode, which the registry refuses | A value that differs by mode is the same setting with `targets: [mode]`, given by a group; the app says its mode, and one the pack does not declare counts as none | `crates/server/tests/help.rs`, `test/unit/shell-help.test.ts`, `test/e2e/query-context-args.spec.ts`; mutations `kds-hm-*` | 011, 030 | enforced |
