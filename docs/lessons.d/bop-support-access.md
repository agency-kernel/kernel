# Lessons from bo-support-access (ADR 029)

| Rule | Check | Status |
|---|---|---|
| A role that must only read is held where every policy answer passes (`Kernel::residual`), not only by checking the pack's policies at start-up: a tenant publishes its own set later. | `a_support_read_is_masked_whatever_the_tenant_publishes` | test |
| "Never widens" needs both sets asked: a list of allowed actions says nothing about which rows a published rule opens. A test that a list is empty needs a row that could be in it. | `a_support_read_is_masked_whatever_the_tenant_publishes` | test |
| A role for outsiders has its readable tables listed in a test, so a rule for any member cannot widen it unseen. | `the_support_role_reads_only_these_tables` | test |
| The audit row of a read is committed before the read, in its own transaction: a failed or empty read keeps its row, and the read itself can be read-only. | `each_support_read_is_logged_first_and_the_tenants_admins_see_and_end_it` | test |
| A rule about two people (the second is never the first) is a database constraint as well as a refusal. | `the_database_refuses_a_grant_that_breaks_the_rules` | test |
