# Findings: kresp/sheet-text-escape

Same columns as [lessons.md](../lessons.md). Lane K-RESP, a finding of rev8's review of kresp/followups (#74).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kresp-sheet-text-escape-1 | In the filter sheet, words typed into a text field were lost on Escape or the close button: the field hands its text over on Enter or blur only, and closing the sheet applied the draft before the blur, while the sheet's comment says closing applies the draft. Review (rev6) found the first fix, a field draft and the sheet draft synced by two effects, lost or put back fast keys, and a text under "More filters" folded away when emptied while being corrected | Every widget of a draft-holding view (the filter sheet) writes into the draft as it changes; the "send on Enter or leaving" rule of a text field holds only where a change is sent at once (the inline panel). One state per value: in the sheet the input is the draft itself, never a copy kept in step by effects. A folded group opened by the reader stays open until the reader closes it | e2e filter-sheet ("applied by Escape", "Enter only", "stays open while it is corrected", "typed fast", "show trimmed"); mutations kresp-sheet-text-* | - | enforced |
