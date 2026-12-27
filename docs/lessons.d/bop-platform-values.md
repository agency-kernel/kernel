# Lessons from bo-platform-values (ADR 029)

| Rule | Check | Status |
|---|---|---|
| A value a server reads once at start-up is not editable at run time: saying "saved" for a change that does nothing misleads. The list of such keys is taken from the code that reads them (`Limits::keys`), not typed again; sign-in reads its keys through `setting_at_start`, which refuses one not listed. | `a_platform_value_out_of_bounds_or_by_another_role_is_refused` | test |
| A kill switch is tested on a second server with a warm cache, not on the one that set it. | `a_platform_value_reaches_every_tenant_on_every_server` | test |
| A new table that copies configuration must leave declared secrets out, also those the host set: a rule that refuses a secret at one level (ADR 034, tenant) is checked at every other level that stores values. | `no_version_holds_a_secret` | test |
| A stored document that takes over from configuration holds only what it can change: a copy of the rest freezes it at its old value. Tested by a second server started with another host value. | `a_key_read_at_start_stays_the_hosts` | test |
| The platform's list of values offers what the write takes, for every type whose check knows the answer, and no choice the write always refuses (a bare role where entries are `role:id`, an automation that always runs) | `the_list_offers_the_automations_and_modules_a_value_may_name`; mutations `bop-values-offer-automations`, `bop-values-offer-modules`, `bop-values-offer-only-what-is-taken`, `bop-values-offer-no-always-running` | test |
