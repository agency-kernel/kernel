# Findings: fix/reach-guardians

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables there.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| reach-2 | Review round 3 of onboarding 2/3: `reach` judged a membership's role, unit and scope but not `children`, the guardian authority the kernel grants acting-for from: a site coordinator could write (or invite into) a parent membership naming a learner of another site, and act for that learner | A membership's `children` must all be held by the same writer membership that passes rank and scope: each child holds at least one membership (a child unknown to the agency is refused) and every membership of the child sits inside that writer membership's scope; else `membership.beyond_reach`. The testkit's "family with child" now seats the child as a learner of the site first | `crates/kernel/src/tests/reach.rs` (`guardian_authority_only_over_children_the_writer_manages`: a child inside accepted, a child of another site and an unknown child refused, adding an outside child by update refused); mutations `reach-children`, `reach-unknown-child` | 004 | enforced |
