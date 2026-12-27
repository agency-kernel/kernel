# Lessons from bo-audit-log (ADR 029)

| Rule | Check | Status |
|---|---|---|
| Rows of the platform itself in a tenant table (no `tenant_id`) get one extra policy that answers only where no tenant is set; the exact tenant policy stays as it is, and an operator reads a tenant's rows in a transaction that names it. | `the_app_role_reaches_rows_only_through_the_exact_tenant_policy` lists that one policy word for word; `a_tenants_log_is_its_own_and_for_its_admins` | test |
| `kernel_protect` grants UPDATE and DELETE: an append-only table takes them back after it. | mutation `bop-audit-is-append-only` | test |
| A config door beside the settings (connections, their secrets) writes its audit row too, also for what it changes along the way (a password dropped with its host) | server `settings_connections` the_activity_log_tells_each_change_and_no_password; mutations `bop-audit-connection-told`, `bop-audit-password-dropped-told` | test |
| Before a new row is written to a log, ask who reads the log: operators read this one, so a connection's row names the changed settings and never holds a value | same test; mutation `bop-audit-names-no-setting-value` | test |
| A log row takes the time it is written at (`clock_timestamp()`), not its transaction's start: a change that waited for a lock would be listed before the one it waited for | same test; mutation `bop-audit-time-of-the-row` | test |
| A test that no value shows in an answer looks only at the parts that could hold it: a short number turns up in an id or a time by chance, and the test then fails at random | same test, on each row's `from` and `to` only | test |
