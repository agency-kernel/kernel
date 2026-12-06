# Findings: kd5/g31-nav-role-sets

Same columns as [lessons.md](../lessons.md). G31: the navigation limit counted per role set (amends uif0a-7).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kd5g31-1 | G31 acceptance: a document with two disjoint role sets of seven items each must compile. Each declared set passed, but the validator also counted every role at once, "a person may hold them all". So 7 tutor items and 7 planner items failed as one menu of 14 to 19 entries, which no declared set ever sees | The navigation limit counts the declared role sets only: they are the combinations people hold. A tenant that declares none counts all its roles together. A person holding two roles is a declared set, and that set is limited (amends uif0a-7) | `walk.test.ts` "G31: two disjoint role sets of seven items each compile; a declared set holding both is limited"; mutation `ui-walk-nav-limit-declared-sets` | 012 | enforced |
