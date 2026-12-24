# Findings: krpt/school-year (a school year makes its terms)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| krpt-school-year-1 | The key naming the roles that set a period's target was a tenant setting, and the pack's settings editors are the coordinators it restrains: one could add their own role | A key that says who may do something is platform and pack scope only, like `admin.roles` | `only_the_named_roles_set_a_target` (the setting is refused); mutation `period-target-roles` | 024 | enforced |
| krpt-school-year-2 | Archiving a school year left the terms it had made, so they stayed the agency's current terms | A record that makes others on create declares what its end does to them | `module_list_leaves_archived_periods_out`; mutation `school-year-archives-terms` | 021 | enforced |
| krpt-school-year-3 | A migration checked the agencies' data for duplicates in every schema and failed: an own-schema placement gets an earlier migration's column only when 9999 runs, after it | A migration that reads tenant rows skips a schema that lacks the column, and a test runs it on a shared and an own-schema agency | `migrations_build_the_generated_schema`, `a_period_code_used_twice_stops_the_migration_that_makes_it_unique`; mutation `school-year-code-guard` | 003 | enforced |
| krpt-school-year-4 | A year starting a few days before 1 September met the end of its last term first, and lost that term nine months later | A yearly span is tried against a year that starts just before it and one that starts just after | `a_span_is_cut_to_the_year_it_falls_in`; mutation `school-year-late-august` | 021 | enforced |
| krpt-school-year-5 | A coordinator could hang a term on another site's year, and that year's keeper could then not archive it: the cascade refused the foreign term | Where a command cascades to related records, only whoever keeps the parent may relate one to it | `a_term_joins_a_school_year_of_its_own_unit`; mutation `school-year-own-unit` | 021 | enforced |
| krpt-school-year-6 | Four refusals at load or on save had no test: each could be removed with the suite green | Every refusal a branch adds has a case and a mutation, the ones at load too | mutations `create-cascade-internal`, `create-cascade-setting`, `set-by-command`, `span-set-max` | 013 | enforced |
