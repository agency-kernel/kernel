# S2 results: Cedar list filtering

Status: **passed** (26 Nov 2026). Decision record: [ADR 004](../../docs/decisions/004-cedar-access.md).

## Setup

- `cedar-policy` **4.15.0** with the `tpe` feature (typed partial evaluation, experimental), pinned exactly.
- Policies (`policies.cedar`): coordinator scoped by org tree (`resource.site in principal.scope`), tutor's own
  occurrences, substitute access from 24 h before start until end (arithmetic on attributes and `context.now`),
  parents through legal authority (`principal.children.contains(resource.beneficiary)`), and a forbid that hides
  archived records from everyone but coordinators.
- Data: 100,000 occurrences over 2 tenants, org tree network → 3 regions → 12 sites per tenant, 20% with a substitute,
  10% archived. In-memory SQLite with an org closure table.
- 20 principals: every role, empty and multi-node scopes, combined roles (tutor + parent, coordinator + tutor),
  a user with no role, in both tenants.
- For each principal: TPE with the resource unknown, residual policies translated from Cedar's JSON form to an SQL
  `WHERE` (permits OR-ed, forbids subtracted), then compared with the normal authorizer's decision on every record.

## Results

| Check | Target | Result |
|---|---|---|
| SQL list equals per-record decisions | 0 differences | **0 differences** over 2,000,000 decisions |
| Rows from another tenant | 0 | **0** |
| Translation time (TPE + SQL), uncached | < 2 ms after caching | **0.29 ms p50, 0.84 ms p95** uncached |

Expression shapes that appeared in residuals: `&&`, `!`, `==`, `<`, `<=`, `-`, attribute access, `has`, `in` (org
tree), `contains` (set literal), set and value literals. Example residual for a tutor:

```
permit (principal, action, resource) when {
  (resource.tenant == Tenant::"t1") && (resource has substitute) &&
  (resource.substitute == User::"t1-tutor-0") && (!(1790000000 < (resource.starts_at - 86400))) && ...
};
```

## Verdict

**Usable now, with limits.** Typed partial evaluation gives clean residuals that a small translator (about 200 lines)
turns into SQL. Rules for production:

1. **Fail closed.** Any expression shape the translator doesn't know (for example `like`, `if-then-else` on
   unknowns, extension functions) rejects the role at **publish time** in Studio, not at request time. Studio only
   offers role inputs that compile to known shapes.
2. **Hierarchy through closure tables.** `in` on an unknown resource is answered by the org closure table (ADR 005).
   Other relationship types get their own closure or membership tables before a role may use them.
3. **Errors never grant.** Comparisons are wrapped so a missing attribute is false, matching Cedar (an error never
   satisfies a permit and never triggers a forbid).
4. **Pin the version** (`=4.15.0`) while the feature is experimental, and keep this property test in CI: any Cedar
   upgrade must pass it unchanged.
5. **Cache per (role set, scope, config version).** Uncached cost is already under 1 ms; caching makes it negligible.
6. The fallback planner is not needed now. The same translator interface (decision always/never/conditional plus a
   condition tree, as Cerbos does) stays, so a planner could replace TPE without touching callers.

Not covered here: field masking (a projection decided per field from the same policies, tested with the kernel) and
relationship types beyond the org tree and guardianship.
