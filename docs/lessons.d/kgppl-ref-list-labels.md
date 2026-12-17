# Findings: kgppl/ref-list-labels

Same columns as [lessons.md](../lessons.md). Lane KG-PPL, G-PCA-6 (G79 reads return the names).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgppl-ll-1 | A list of references (G79) read back as ids only, so a pack's people pages could not show the subjects' names without one more read per page, over the 6-query budget. A stored copy would need upkeep on every target change and could hold the name of a record a reader may not see. | A ref list is named at read time by a declared `read_model.list_labels` column: `[{id, label}]` in the list's order, read in the same list query, each label the display of that record under the reader's own view of the target (null for one they cannot see, or with the target's module off), null with the list. `of` is a visible (not internal) ref list into a target with a display of plain fields; the column is never sorted or filtered on. | crates/server/tests/ref_lists.rs `an_item_the_writer_or_reader_cannot_see_answers_like_an_unknown_one`, `a_list_of_subjects_takes_subjects_only`; crates/manifest/src/tests.rs `list_labels_name_a_visible_ref_list`; lint_kernel_sql (the sub-select under every residual); mutations list-labels-under-view, -ref-list-only, -not-internal, -target-shown, -not-sorted | 004 | enforced |
