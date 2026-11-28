# Findings: fix/form-preview-race

Same columns as [lessons.md](../lessons.md). Input lost in record forms on a loaded host.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| fpr-1 | On a loaded host a drawer saved without the user's first edit: the write dialog lost the Summary and the score dialog lost the Score. The pui-2 merge kept "what the user changed" from the `touched` set of the render the effect belonged to. An edit that landed between that render and its effect (the record arriving as the user typed) was not in it, so the record's empty value replaced it. `change` and Save also read a render's copy of the values | A form's handlers and effects read the latest values and changed fields from one ref updated as each edit happens, never a render's copy. Whatever arrives later (the record, a preview answer) never replaces a field the user changed | `test/e2e/form-race.spec.ts`: both dialogs, the first edit made the moment the record lands, the first preview 1.5 s late, CPU throttled 20x, both values asserted in the saved body (red on the old form: `summary: null`, `score: null`) | 012 | enforced |
| fpr-2 | A preview answer to an earlier edit that landed while a later edit still waited for its debounce was shown as the form's state (`data-preview="ok"` about values the form no longer held) | Each edit makes every answer in flight stale: only the answer about the latest edit is reported | `test/unit/preview.test.ts` "an answer older than the latest edit is dropped" (red before `schedule` bumped the sequence) | 012 | enforced |
