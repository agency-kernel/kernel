# Lessons from x-kernel-tables-slice

| Rule | Check | Status |
|---|---|---|
| A list that parallel branches append to has no declared count: `KERNEL_TABLES` is a slice (`&[&str]`), so two branches that each add a kernel table merge without a conflict and still compile (23 Dec: nine PRs red at once on `[&str; N]`). This gives the rule from bo-platform-tenants about raised counts its check. | `the_kernel_table_list_is_a_slice_without_a_count`, with `a_counted_kernel_table_list_is_reported` as its own failing case | test |
