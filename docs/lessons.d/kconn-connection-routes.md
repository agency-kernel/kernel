# Findings: kconn/connection-routes

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row c-connection-routes (ADR 037 decision 3). Tests in `crates/server/tests/connection_routes.rs` and
`failed_messages.rs`; mutations in `tests/mutations.d/kconn-connection-routes.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| conn-1 | A provider takes seconds to answer a test, and an admin may enter a new key, delete it or set `off` meanwhile. The old key's success would prove the new one | The provider is asked outside any transaction. Its answer counts for the version that was tested only, and the admin is told when it did not count | `an_answer_about_a_changed_connection_counts_for_nothing`, `a_connection_without_its_key_is_not_on`; mutations `connection-routes-changed`, `connection-routes-key-deleted` | 037 | review |
| conn-2 | "Clear the error" could be read as "it works again": a `failing` connection would turn `on` with no proof | Clearing takes the shown failure off and leaves the state; the change row keeps the code | `a_test_uses_the_agencys_own_key_and_a_failure_shows_until_it_is_cleared`; mutation `connection-routes-clear-keeps-state` | 037 | review |
| conn-3 | A second list of outbox rows for staff would have been a second copy of the reader's view check and of what a reason may show | One read of the outbox under the reader's view (`Kernel::outbox`), told which rows; each list picks its own fields from it | `a_connections_log_shows_its_kinds_messages_without_whom_they_were_for`; mutations `connection-routes-log-kind`, `kmsg-failed-under-view` | 037 | review |
