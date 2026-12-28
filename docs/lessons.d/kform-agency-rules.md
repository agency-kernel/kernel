# Findings: kform/agency-rules-set

Same columns as [lessons.md](../lessons.md). Lane K-FORM.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kform-agency-13 | A blueprint that lists no write fields made every field look like a question, the kernel's own marks too, so a rule could ask for an answer nobody can give | A check that asks "may a person write this" reads a list; where there is none, the answer is no | `agency_rules::check::an_entity_is_open_once_its_writes_are_listed`; mutations `kform-agency-unlisted`, `kform-agency-mark` | ADR-033 | enforced |
| kform-agency-14 | A rule could erase a field that its own person alone may change: a colleague's save of another field was then refused for it, in the pack's rules too | What a rule does to a value goes through every wall a person's own change of it meets | mutation `kform-agency-own-person-fate` | ADR-033 | enforced |
| kform-agency-1 | The list of what else writes a field knew what commands set, copies, fills and cascades, and not the fields a timer or an outside call fills through a command | A hidden value is erased only when a person's own answer is the one thing that writes it | `agency_rules::check::whatever_else_writes_a_field_keeps_its_value`; mutation `kform-agency-written-erases` | 033 | enforced |
| kform-agency-2 | A run of weakened versions read "caught" for each one, because the test was already red | A run that breaks a protection starts by showing its test green | `scripts/mutate.sh` (`baseline-failed`) | - | enforced |
| kform-agency-3 | Internal fields all counted as read by the same people, so a question a person answers could depend on a staff note | Who reads a field is a set (its person, their guardian, the roles); a condition reads only what every reader of the question reads | `agency_rules::check::each_rule_an_agency_may_not_write_is_refused_by_name` | ADR-033 | enforced |
| kform-agency-4 | A set inside every limit on its size took 26 s to check: each pair of conditions was proven again for each field and each pair of roles | A check that runs on a write counts what it tries, and past the count it refuses nothing more | `agency_rules::prove::a_set_within_its_limits_is_soon_checked` | ADR-033 | enforced |
