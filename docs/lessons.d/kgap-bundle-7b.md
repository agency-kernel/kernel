# Findings: kgap/bundle-7b

Same columns as [lessons.md](../lessons.md). Lane K-GAP, row 3 (f-people-kernel): one-step school create, part 2 of 2
(the write; the declaration is kgap/bundle-7a).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-bundle-7b-1 | Creating a school took two writes (the unit, then its site profile), so a refused profile left a unit with no profile | A record and its declared children (`create.with`) are created in one unit of work: the record, then each child linked by the kernel, each through its own create checks; a refusal of any write keeps none, and the client never names the link or an id | `sites.rs` a_unit_and_its_profile_are_created_in_one_step_or_not_at_all; mutations kgap-create-with-child-written, -one-unit-of-work, -chosen-link-refused, -chosen-id-refused | 012 | enforced |
