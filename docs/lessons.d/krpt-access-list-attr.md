# Findings: krpt/access-list-attr (a policy reads a list of the record)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| krpt-access-list-1 | Without its NULL check, a list read by a forbid hid the rows Cedar keeps, while every permit still gave the right rows: a test on permits alone stayed green | A new condition of the access translator is compared with Cedar's own decisions on every value a row may hold, no value included, under permit, `unless` and forbid | `a_list_admits_the_rows_cedar_allows`; mutations `access-list-absent`, `access-list-empty-absent`, `access-list-whole-value` | 004 | enforced |
| krpt-access-list-2 | Cedar compares lists without their order, jsonb with it: translating `==` between them would answer differently | An attribute kind the translator can read in one way only refuses every other use | `any_other_use_of_a_list_fails_closed`; mutation `access-list-not-a-scalar` | 004 | enforced |
| krpt-access-list-3 | The parts of a new attribute kind were each tested on a schema and a map written by hand: a wrong mapping from the pack's declaration left every one of them green | What a pack can newly declare has one test from the declaration to the answer over HTTP | `a_declared_list_decides_who_reads_a_record`; mutation `access-list-declared` | 004 | enforced |
