# Findings: kconn/crm-hubspot

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row c-crm-hubspot. Mutations in `tests/mutations.d/adapter-crm-hubspot.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| crm-10 | The rules of a CRM were tested on the simulator through the kernel only: a real adapter could have broken one (an emptied field left as it was) with every test green | The simulator and each real CRM pass one suite, `adapter_crm::conformance` | `the_simulator_conforms`, `it_passes_the_same_suite_as_the_simulator`; mutation `crm-hubspot-empties` | 041 | enforced |
| crm-11 | "Not found" ends a removal for good, but any server in between can answer 404: the person would have stayed in the CRM with our row gone | A removal is done only on an answer the CRM itself gave, to the search and to the removal | `only_hubspot_can_say_that_a_person_is_gone`; mutations `crm-hubspot-gone`, `crm-hubspot-removed-says-who` | 041 | enforced |
| crm-12 | The name of the property that holds our key was a setting: after a change nobody was found under the new name, so a removal ended as done with the person still in the CRM | What finds a person again is fixed, or changing it is refused while someone is there | no such setting in `DECLARATION`; `it_passes_the_same_suite_as_the_simulator` | 041 | enforced |
| crm-13 | Names sent once are emptied ever after, and the CRM refuses a person whole for a name it does not know: one misspelt name blocked people for good, also once corrected | A choice that was wrong once can be corrected: the fake refuses what the real one refuses | `a_misspelt_name_blocks_nobody_once_it_is_corrected`; mutations `crm-hubspot-old-name`, `crm-hubspot-old-name-kept` | 041 | enforced |
| crm-14 | Each old name of a refused person was one more question: a slow HubSpot kept the whole round, and a question that failed was read as "this person is refused" | A question about the account is asked once, and its failure is the connection's, never the person's | `a_misspelt_name_blocks_nobody_once_it_is_corrected`; mutations `crm-hubspot-names-unread`, `crm-hubspot-names-nobody` | 041 | enforced |
