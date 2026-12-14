# Findings: lane KB, kb/shell-footer

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kb-8 | kb/shell-footer (G29): a help link counted as a bottom tab on a phone, and the shell had no place for items that belong at the foot of the sidebar; a light/dark switch on a client that cannot draw it would break web-native parity | A navigation item with `place: footer` is drawn at the foot of a sidebar or rail and under "more" on bottom tabs, never as a tab; the light/dark switch reaches only the clients whose shell draws it (web), like the search | `test/unit/shell-footer.test.ts`, `test/unit/compile.test.ts`, `test/e2e/shell-footer.spec.ts`; mutations `kb-footer-not-a-tab`, `kb-scheme-switch-web-only` | 012 | enforced |
