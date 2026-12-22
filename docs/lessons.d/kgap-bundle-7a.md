# Findings: kgap/bundle-7a

Same columns as [lessons.md](../lessons.md). Lane K-GAP, row 3 (f-people-kernel): one-step school create, part 1 of 2
(the declaration and its load checks; the write is kgap/bundle-7b).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-bundle-7a-1 | Creating a school took two writes (the unit, then its site profile), so a refused profile left a unit with no profile | A blueprint declares its one-to-one children (`create.with: [{ entity, by }]`); the load takes only another generic-API entity a client may create, linked by a uuid ref to the record that only its create sets: no nesting, no repeat, no field of the record by that name, nothing at update | manifest a_create_with_child_is_a_fixed_ref_of_a_creatable_entity; mutations kgap-create-with-link-is-a-ref, kgap-create-with-link-is-fixed | 012 | enforced |
