# Findings: kgap/bulk-action-form

Same columns as [lessons.md](../lessons.md). Lane K-GAP, k-bulk-action-form (G-PCW-40), part 2: the UI.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-bulk-action-form-1 | A bulk bar sent the picked ids only, so no bulk action that asks could run (a reason, an end kind, today's date), and the bulk update (part 1) needs each row's version, which the selection did not keep. | A bulk action asks once (`ask`: a command's declared inputs, or the fields the entity's update takes, checked by the compiler) and fixes values (`values`, `{ today: true }` the day it runs in the agency's zone), sent on every item; an `update` action sends them as each item's fields with the version of the row as the person picked it (`selection_versions:<table>`), and sends nothing while a picked row's version is unknown. | `test/unit/bulk-bar.test.ts` (2 tests), `test/e2e/bulk-action-form.spec.ts` (web, native); mutations `kgap-bulk-form-inputs`, `-version`, `-missing`, `-today`, `-validate` | - | active |
| kgap-bulk-action-form-2 | The bar's form read a command's inputs with the bare command name; the meta helper splits `<entity>.<name>` itself, so every asked input lost its type and options. Only the e2e, with the server's input options, showed it. | A helper that takes a ref is given the whole ref; a renderer's typed input is checked end to end with the meta the server serves. | `test/e2e/bulk-action-form.spec.ts` (the reason is picked from the command's options) | - | active |
