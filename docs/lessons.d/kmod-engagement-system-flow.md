# Findings: kmod/engagement-system-flow

Same columns as [lessons.md](../lessons.md). The flow principal's view of pairs, for the tenant-wide hold count of
an accept (ADR 022; review rev1 #6 on kmod/bundle-1).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmod-engagement-system-flow-1 | An already-matched check counted in the caller's view lets a coordinator match a pupil whom a pair at another site follows | The matching module counts live pairs as the flow principal, which views every pair of its own agency and does nothing else with one (no create, no edit); a person gains no view from it | `crates/server/tests/matching.rs` `the_flow_principal_views_pairs_and_no_person_gains_from_it`; mutations `system-flow-reads-engagements`, `system-flow-views-only`. The policy's tenant clause has no mutation: another agency's pairs live in its own schema, so they never reach the policy (the test's other-agency read checks the outcome; a mutation dropping the clause survives) | 022 | enforced (tier 1) |
