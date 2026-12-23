# Findings: kid/guardian-view (f-guardian-child, the guardian's view of a child)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kid-gv-1 | A parent adding their child could not create the record: the individual's rules read `birth_date`, an internal field, so any create by someone without `view_internal` was refused, and `view_internal` would show the staff notes too. | A field set one reader class may read (`self_view`, `guardian_view`) is a declared list with its own action, bound by the kernel to the reader (the caller, or their children), never a wider `view_internal` grant. | `tests::access_shapes::a_guardian_view_binds_the_callers_own_children`, `crates/server/tests/guardian_view.rs`; mutations `kid-guardian-view-*` | 004 | fixed |
| kid-gv-2 | Fields in both `self_view` and `guardian_view` took the first mask that matched, so a guardian read null where the person's own mask did not apply. | A field shown by several masks shows under their union; never the first match. | `a_parent_reads_their_childs_contacts_and_nothing_staff_only`; mutation `kid-guardian-view-read` | 004 | fixed |
| kid-gv-3 | Review: counts and lookups outside the summary took "the rows read in full" from the first mask with a row condition. A guardian field's is wider (the reader's children), so with one first a parent read a child's counts. Only the pack's field order hid it. | A condition one projection needs is handed to it on its own, never derived from another field's mask that a later change may widen. | `query::full_rows_tests::a_lookup_outside_the_summary_ignores_a_guardian_fields_wider_rows`; mutations `kid-guardian-view-full-rows`, `kid-guardian-view-full-on-every-mask` | 004 | fixed |
