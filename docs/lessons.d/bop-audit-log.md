# Lessons from bo-audit-log (ADR 029)

| Rule | Check | Status |
|---|---|---|
| Rows of the platform itself in a tenant table (no `tenant_id`) get one extra policy that answers only where no tenant is set; the exact tenant policy stays as it is, and an operator reads a tenant's rows in a transaction that names it. | `the_app_role_reaches_rows_only_through_the_exact_tenant_policy` lists that one policy word for word; `a_tenants_log_is_its_own_and_for_its_admins` | test |
| `kernel_protect` grants UPDATE and DELETE: an append-only table takes them back after it. | mutation `bop-audit-is-append-only` | test |
