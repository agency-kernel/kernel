# Findings: krpt/history-probe (a test of the history that a newer rule had made blind)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| hpr-1 | The history left out runs of automations the pack does not list; the test of an older rule (nothing written at a hidden write's time) planted just such a run, so it stayed green without its rule. The nightly mutation run found it, not the branch | A test that something is hidden plants the same thing once more where the rule does not reach, and asserts it is read. Whoever adds a rule that hides more runs the mutations of the rules beside it | server `history_leaves_out_writes_that_may_set_a_hidden_field_and_their_transaction`; mutation `field-mask-history-transaction` | 004 | enforced |
