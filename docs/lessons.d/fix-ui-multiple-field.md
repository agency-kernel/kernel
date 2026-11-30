# Findings: fix/ui-multiple-field

Same columns as [lessons.md](../lessons.md). G14 and G15 from the demo pack: the report form's new field rules
(`multiple`, `min`, `max`) in the records form.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| mf-1 | G14: the records form drew a field with `rules.multiple` (a json list of options, the report's activities) as a single choice and sent a string; the server refused it (`field.wrong_type`), and hand-in, which requires the activities, could not happen in the app | A field of several options is a box per option, labelled as one group, and is sent as a list in the options' order; the detail shows the chosen labels | `test/e2e/renderer-fixes.spec.ts` "G14, G15" (mutation `ui-form-multiple-as-list`); `test/live/reports.spec.ts` (the tutor fills the whole form, the saved body holds the list, hand-in passes) | 012 | enforced |
| mf-2 | G15: integer fields were text boxes, sent as text | A bounded integer is a scale of choices when its range is short (a 1–5 rating), else a number box with its bounds; it is sent as a number, an emptied box as null. The server still checks the bounds (`field.too_small`, `field.too_large`) | `renderer-fixes.spec.ts` "G14, G15" (mutation `ui-form-rating-scale`); `reports.spec.ts` | 012 | enforced |
| mf-3 | The live reports spec read a family's `summary`, which families no longer see (only the messages for them) | The spec reads `message_to_parent` and checks the assessment is masked | `reports.spec.ts` "a family reads..." | 012 | enforced |
