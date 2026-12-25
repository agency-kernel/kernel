# Findings: kconn/crm-2

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row c-crm-sync part 2: the nightly round and the removals (`crates/kernel/src/crm.rs`). Tests in
`crates/server/tests/crm_sync.rs`; mutations in `tests/mutations.d/adapter-crm.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| crm-4 | A removal kept as a message of its own can be dropped at the last retry, or never be written while the sync is off | What the other side has is a row that stays until it accepted the removal; each night every row is decided afresh from the record | `a_removal_waits_for_the_crm_through_a_lost_connection_and_a_switched_off_sync`, `someone_who_leaves_while_the_sync_is_off_is_still_removed`; mutations `crm-removal-kept`, `crm-off-still-removes` | 041 | enforced |
| crm-5 | A call whose answer is lost may have arrived: a field the agency then stops sending would stay outside for ever | Note what is about to be sent before the call, and what was accepted after it | `a_lost_answer_leaves_no_field_behind`; mutation `crm-lost-answer` | 041 | enforced |
| crm-6 | "No names sent" was read as "the CRM never heard of this person": once all fields were emptied, the person was never removed | Whether something exists outside is its own fact, not derived from an empty list | `with_no_field_left_everyone_is_emptied_and_can_still_be_removed`; mutation `crm-emptied-is-removed` | 041 | enforced |
| crm-7 | A check of the CRM list ran while the pack was still being read, before the blueprints' own checks: a blueprint that broke its own rule was told about the CRM instead, and the rule had no test | A list that names blueprint fields is checked after the blueprints are | `shorten_is_checked`, `a_person_in_the_crm_list_always_has_a_kind`; mutation `crm-kind-required` | 041 | enforced |
| crm-8 | A person already emptied who changed was noted as being sent before the gate refused "nothing chosen": the note cleared the hash, the one sign that the CRM still had them, and their removal was never sent (rev7 #137) | A note made before a call is written only when there is a call to make | `with_no_field_left_everyone_is_emptied_and_can_still_be_removed`; mutation `crm-emptied-then-changed` | 041 | enforced |
| crm-9 | The kernel noted the names of a plan, then the gate read the choice again and sent what it found: a field chosen in between, with the answer lost, left a person outside that no row knew of (rev5 #140) | Two reads of a setting may differ: what is done outside is checked against what was written down before it | `a_field_chosen_during_a_call_is_not_sent_before_it_is_noted`; mutation `crm-only-noted-names` | 041 | enforced |
