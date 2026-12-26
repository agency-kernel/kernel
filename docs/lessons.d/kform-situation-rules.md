# Findings: kform/onboarding-situation-rules

Same columns as [lessons.md](../lessons.md). Lane K-FORM, what a person's situation asks (ADR 033).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kform-situation-1 | A rule that compares a code with an agency's own list hides the question for everybody while the list is empty, and the next write clears the answers already given | A rule driven by a tenant's list says what an empty list means, and a test runs every group with nothing set | `situation_rules::an_agency_that_lists_nothing_sees_no_rule`; mutation kform-situation-empty | 033 | enforced |
| kform-situation-2 | `related.x != null` counts as reading every field of the related record, so a field no rule read was reported as used | A condition asks `record.<id> != null` whether a record is chosen, and reads `related.x.<field>` by name | `tests::the_uses_of_a_field_and_of_a_value_are_found` | 033 | enforced |
| kform-situation-3 | The first real rules of a pack broke tests that insert their own `form_rules` block into its file | A test that writes a blueprint section removes the pack's own first (`form_rules::without_rules`) | the tests that patch `form_rules` | 033 | enforced |
| kform-situation-4 | Two lanes read "situation" differently and both were approved: one refused it on anyone but a tutor, the other required it of guardians; together no guardian could be saved | A record rule that forbids a field to a kind of person is checked against the rows that ask it of that kind | `person_rules::an_employer_is_a_tutors`, `situation_rules::a_listed_kind_gives_its_situation` | 033 | enforced |
