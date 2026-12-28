# Findings: ksrc/school-classes

Same columns as [lessons.md](../lessons.md). Lane K-SRC, k-school-classes.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ksrc-cls-1 | Two people may add the same class of a school at once, one as "3B" and one as "3b " | A unique name is held by a unique index on its folded form (`fold(name)`), never by a rule that reads the other rows; its text is stored without the spaces around it (`rules: { trim: true }`) | crates/server/tests/sites.rs `a_class_is_one_per_school_year_and_name`, `classes_filter_by_level_and_stay_with_the_staff_of_the_school`; mutations class-once, class-name-case, class-name-trim-create, class-name-trim-change, class-name-trim-first, class-trim-text-only, class-trim-follows, class-archived, class-level-live, class-manager-scope, class-coordinator-scope | 004 | enforced |
| ksrc-cls-2 | Which specialties and levels go together was built from a row's one line and missed two limits | What a list may hold is said by the blueprint (`source.depends`, `form_rules`), and the need behind a row is read before it is built | crates/server/tests/sites.rs `specialties_go_by_level`, `specialties_go_by_school`; mutations class-specialty-levels, class-specialty-school, class-specialty-live, class-level-names | 033, 035 | enforced |
