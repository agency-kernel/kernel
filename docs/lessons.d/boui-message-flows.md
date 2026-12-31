# Findings: boui/message-flows

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| boui-69 | A console section that drafts one flow of a whole-key setting (`automations.off`, `automations.timing`, `automations.paused`) could write that flow alone and drop the agency's others, and the burst the server works out from its stored draft went stale after a save. | A page that edits one entry of a whole-key setting starts from the drafted value, else the live one, and keeps every other entry; a page whose answer the server derives from its stored draft reads again once that key is saved there (`useDraft().saved`). | `messages-automations.spec.ts`; mutations `tests/mutations.d/boui-message-flows.yaml` (7) | ADR 008 amendment of 22 Dec, point 5 | open |
