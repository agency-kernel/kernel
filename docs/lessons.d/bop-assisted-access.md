# Lessons from f-assisted-access

| Rule | Check | Status |
|---|---|---|
| A rule about age reads every record that has a place for a birth date, and a missing one counts as a minor's. | `only_a_listed_role_asks_and_only_about_an_adult_in_reach` | test |
| A check that reads someone's memberships also drops the roles their closed records took away: the membership row outlives the role. | `a_role_that_was_closed_asks_nothing_and_gets_no_yes` | test |
| A rule that rests on a stored fact asks who may change that fact: the one it holds back does not write it. | `who_changed_the_birth_date_does_not_open_the_account` | test |
| A trace kept to hold someone back is written by the record, not by whom it names: the record can be prepared first and linked after. | `a_date_changed_before_the_link_counts_and_the_link_clears_nothing` | test |
| A limit on asking again counts requests taken back and left without an answer, not refusals only. | `requests_without_an_answer_are_counted` | test |
| A yes is judged when it is given: what allowed the request is asked again, since roles, reach and records change while it waits. | `a_no_a_late_answer_and_what_changed_since_are_respected` | test |
| A refusal that depends on private facts (age, rank, an admin's rights) gives one answer for all of them. | `only_a_listed_role_asks_and_only_about_an_adult_in_reach` | test |
| A default meant for "administrators" names the right over the whole tenant, not the admin role: the same role over one site holds it too. | `by_default_only_the_tenants_administrators_ask` | test |
