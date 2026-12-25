# Findings: ksrc/report-labels

Same columns as [lessons.md](../lessons.md). Lane K-SRC, k-report-option-labels.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ksrc-rl-1 | A report kept the agency's own answers (`feeling_id`, `activity_ids`) but nobody could read them back in words: a label over an internal reference was refused at load, because it took only its target's mask. | The names of an internal reference or ref list are declared internal with it (refused at load otherwise). Every check by field name then covers them, and a read shows them only under both masks: the row's `view_internal` and the reader's view of the target. A read without masks shows none. | crates/manifest/src/tests.rs `the_names_of_an_internal_reference_are_internal`; crates/kernel/src/query.rs `the_names_of_an_internal_reference_pass_both_masks`; crates/server/tests/reports.rs (the family's view of a section); mutations option-names-row-mask, option-list-names-row-mask, option-names-target-mask, option-list-names-no-mask, field-mask-validate-label, option-names-only-internal | 004 | enforced |
