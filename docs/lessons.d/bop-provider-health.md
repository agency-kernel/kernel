# Lessons from bo-provider-health (ADR 029, ADR 037)

| Rule | Check | Status |
|---|---|---|
| A list across tenants that exists to show what is down answers for the tenants that work: one that fails is an entry, not an error of the whole list. | `a_tenant_whose_database_is_down_hides_no_other` | test |
| A read across databases has a time limit of its own: "down" also means a database that takes the connection and never answers, and a test of "down" that only fails fast does not show it. | `a_database_that_never_answers_stalls_no_list` | test |
