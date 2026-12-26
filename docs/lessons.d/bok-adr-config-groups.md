# Lessons of bok/adr-config-groups (row k-config-groups, paper first)

| id | Lesson | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| cg-1 | An agency's own targeted values were missing: a tenant value replaced every per-target value, and only unit-scoped keys could differ by site | A group is conditions on the closed vocabulary, never a list of people; two groups that can both apply and disagree are refused at publish, whichever is more specific | the k-config-groups code branch: server tests for modes, sites, ambiguity, the strictest rule both orders, the tenant wall; one mutation each on the wall, the platform limit, the strictest rule and the audience overlap (rev5 #183: two audience conditions always overlap) | 011 | open |
| cg-2 | A safety value decided by precedence lets a later or more specific value weaken it | A `safety` key takes the strictest value that applies, never weaker than the platform's; a read must name each dimension the key takes, so a missing target cannot skip a stricter group | the same branch's tests and mutations | 011 | open |
| cg-3 | A group's targets taken from the request would let a caller pick the laxer group | A read's targets come from the record and the principal, resolved by the kernel, never from a body or a query | the code branch: a test that a request naming another mode still gets its record's group | 011 | open |
