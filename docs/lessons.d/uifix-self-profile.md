# Findings: uifix/self-profile

Same columns as [lessons.md](../lessons.md). G89: the UI runtime follows the kernel's self edit and "my profile".

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-sp-1 | The kernel added `self=true` reads and the self edit (`access.self_update`, `_can.self_update`), but the UI runtime kept only its known list keys, so `self` never reached the server, and the form block enabled an edit on `_can.edit` only, so a person could not change their own name and phone | A list or read argument the kernel adds reaches it through the runtime's one list of keys (lists, counts, exports) and the one-record read; an edit form whose every field the blueprint's `access.self_update` names is marked by the compiler (from the blueprint, the kernel's own source), enabled on the row's `_can.self_update` and sends only those fields as a plain update, never `X-Acting-For`. Any other form still needs `edit` | `spikes/s4-ui/test/unit/self-profile.test.ts` (self on list, count, export, one; formWrite and writeFields; selfUpdateOf on the real blueprint; the compiled form); `test/e2e/self-profile.spec.ts` web and native; `tests/mutations.d/ui-self-profile.yaml` (7 entries) | - | enforced |
