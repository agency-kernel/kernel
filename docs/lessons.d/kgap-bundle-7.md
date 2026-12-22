# Findings: kgap/bundle-7

Same columns as [lessons.md](../lessons.md). Lane K-GAP, row 3 (f-people-kernel): one-step school create.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-bundle-7-1 | Creating a school took two writes (the unit, then its site profile), so a refused profile left a unit with no profile | A record and its declared one-to-one children (`create.with`) are created in one unit of work: the record, then each child linked by the kernel, each through its own create checks; a refusal of any write keeps none, and the client never names the link or an id | `sites.rs` a_unit_and_its_profile_are_created_in_one_step_or_not_at_all; manifest a_create_with_child_is_a_fixed_ref_of_a_creatable_entity; mutations kgap-create-with-* | 012 | enforced |
