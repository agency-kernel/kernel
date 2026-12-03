# Findings: kd4/reach-role-rank

Same columns as [lessons.md](../lessons.md). A wall test that a mutation showed could not fail.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| rr-1 | Mutation reach-role-rank survived: in the pack, every role above a coordinator's (a manager) is also one not limited to a unit, so the tenant-wide guard refused it first and a lost rank check never showed | Prove each wall on data where it alone refuses. A pack variant ranks `referent` above `coordinator`, and a site coordinator granting a referent at their own site is refused by the rank only | `tests::reach::the_rank_alone_refuses_a_role_above_the_granter_s`; mutation `reach-role-rank` | 004 | enforced |
