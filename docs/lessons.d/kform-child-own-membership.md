# Findings: kform/child-own-membership

Same columns as [lessons.md](../lessons.md). Lane K-FORM, k-page-calls-family.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kform-child-own-membership-1 | `POST /v1/children` asked for the caller's guardian membership, which a page cannot find safely: a list shows ended ones, and a manager who is also a parent reads other families' | What only the kernel knows about the caller (which membership is theirs, live, with authority) it finds itself when the request names none; a page never works it out from a list | `a_child_added_without_a_membership_goes_on_the_parents_own`; mutations `kform-child-home-*` | 006 | enforced |
