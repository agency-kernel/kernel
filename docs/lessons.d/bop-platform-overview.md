# Lessons from bo-platform-overview (ADR 029)

| Rule | Check | Status |
|---|---|---|
| A total over tenants says how many tenants it could not count: a number that is silently too low reads as "nothing waits". | `a_tenant_whose_database_is_down_is_said_and_hides_no_count` | test |
