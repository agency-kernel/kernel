# Findings: kgap/bulk-picker (k-bulk-picker, G-PCW-50)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-bulk-picker-1 | A bulk action that asked a reference (a pair's end reason kept in the agency's list, a site) drew it as a text box, so a person had to type an id; and an ask whose picker the reader may not search would have been dropped from its action without a word, the list walk keeping a shorter list | An asked reference takes the form's ref-picker of its target (`picker`), refused by the compiler without one, with a query of another entity, or on a value that is no reference; a command input counts as a reference when its `set` writes it as is to a reference field. A list of essential items is denied whole when one is (an action's asks): no action is offered without what it asks | `an asked reference takes a picker of its target, and goes with it`; `a command input written to a reference field is a reference of that field's target`; e2e `a reference is asked with its picker and sent as the picked id` (web, native); mutations `kgap-bulk-picker-*` | 035 | enforced |
