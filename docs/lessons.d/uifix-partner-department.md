# Findings: uifix/partner-department

Same columns as [lessons.md](../lessons.md). G131: a partner's department.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-pd-1 | A pack listed its partners by department, but only a person (individual, 0014) had a department field; a partner had a postal code and a city only | A place field a pack filters on is a plain nullable text field on each entity that has a place, declared in the blueprint with its bounds (max 100, like a person's), added by an expand-only migration (no backfill), and listed in the blueprint's filter and sort lists so the kernel's list contract serves it (generated filter-operators) | `crates/server/tests/partners.rs` `partners_are_listed_by_department` (create, read by every staff reader, filter, sort, update, the max-length refusal); `managers_keep_the_partners` reads it back with every field | - | enforced |
