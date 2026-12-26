# Findings: kresp/k-picker-clear-other

Same columns as [lessons.md](../lessons.md). Lane K-RESP, a reviewer's FYI on k-ui-picker-clear (rev8, kresp #254).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kresp-k-picker-clear-other-1 | An optional picker set to "Other" holds no id, its words in their own field, so the clear button (shown for a set id) never showed: someone who chose "Other" could not go back to empty, the form asking for the words. | The clear button shows for an optional picker that holds a choice or "Other" (`clearable` in picker/logic.ts, web and native); clearing takes "Other"'s words with it, so nothing of the choice is asked for or sent. | `spikes/s4-ui/test/e2e/picker-clear-other.spec.ts` (web and native, 375 and 1440 px, create and edit forms); mutations kresp-oc-clearable, kresp-oc-words, kresp-oc-native | 035 | checked |
