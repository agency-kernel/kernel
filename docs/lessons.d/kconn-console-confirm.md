# Findings: kconn/console-confirm

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Row c-crm-sync.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| console-confirm-1 | A setting confirmed by name could be set by no screen: every page saves through the draft, and a draft confirms nothing | A key the server guards with a confirmation has a screen that gives it, saved by the route that takes it; each new value has its own yes | `settings-confirm.spec.ts`; mutations `console-confirm-not-by-draft`, `console-confirm-asks-each`, `console-confirm-names-only-new` | 041 | enforced |
| console-confirm-2 | A save beside the draft moved the settings' version: a change made while it ran was refused as if someone else had published, and the list before the save was shown as the saved one until it was read back | A second way to save takes its turn with the first, hands on the version it made, and is said to be done when the page shows what it saved | `settings-confirm.spec.ts` with slow answers; mutations `console-confirm-in-turn`, `console-confirm-on-its-version`, `console-confirm-saved-when-read`, `console-confirm-draft-of-same-key` | 041 | enforced |
