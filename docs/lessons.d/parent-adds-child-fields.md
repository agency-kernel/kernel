# Findings: kid/parent-adds-child-fields

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row k-parent-adds-child-fields, from a review of the tutor-adds-pupil grant. Test in
`crates/server/tests/guardian_view.rs`; mutations in `tests/mutations.d/kid.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kid-pac-1 | The parent-adds-child grant held the child to the parent's site, but a parent creating it could set a department, a programme or a follower (`managed_by`), and each lets other sites' coordinators read the child (read_scopes.cedar). | A grant that lets a non-staff role create a record refuses every attribute a read beyond the record's site keys on: what opens a record wider is staff's to set. | `a_parent_adds_a_child_the_site_alone_reads`; mutations kid-parent-adds-no-department, -no-programme, -no-follower | 004 | guarded |
| kid-pac-2 | A review asked to refuse `managed_by` on its raw field too, since `manager` reaches the follower's account and a staff record without one might give none. On a create it gives one all the same: with only `!(resource has manager)` such a follower is refused, and with no condition it is let in (both run). | Prove what a resolved attribute holds on the path in question (create here) before adding a raw one; pin both cases in the test. | `a_parent_adds_a_child_the_site_alone_reads`, a follower with and without an account | 004 | guarded |
