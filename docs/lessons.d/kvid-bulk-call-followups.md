# Findings: kvid/bulk-call-followups

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Mutations are entries of `tests/mutations.d/kvid.yaml` (`scripts/mutate.sh --only <id>`); each was run on this
branch: its test passed unmutated and failed with the protection removed, with the assertion named in `fails_with`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kbf-1 | A bulk call's ask with `multiline` on a day, a choice or a yes/no was not refused (rev8 #399 SHOULD 1): the compiler typed an ask from a command's or the update's fields only, so a call's ask had no type and the check `ui.bulk.multiline_not_text` never ran for it. The e2e asked only a day (SHOULD 2). | A check that depends on an asked value's type reads it wherever the ask is typed from: a command's input, the entity's field for an update, or the call's own input. An e2e of a typed ask covers every type the bar draws for it. | Unit `bulk-bar` "a bulk call asks only what the bar draws and sends as typed" (multiline per type). e2e `bulk-call-input` "a bulk call asks a yes/no as a box (no until ticked) and a choice from its options", web and native, the box left and ticked (a value the person changed, not only the start). Mutations `kbf-call-ask-multiline-only-a-text`, `kbf-call-ticked-yes-is-sent-as-yes`. | - | new |
