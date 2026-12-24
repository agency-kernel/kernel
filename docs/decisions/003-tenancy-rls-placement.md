# 003. Shared tables with row-level security; placement as a tenant property

- **Status:** accepted, revised after spike S1 (26 Nov 2026)
- **Date:** 2026-11-26

## Context

Most agencies are small; some will be large or demand data residency. Isolation must not depend only on application code.
Spike S1 (1,000 tenants, 20 M occurrences, 60 M participations, PgBouncer in transaction mode) found two design bugs in
the first version of this decision. See `spikes/s1-rls/RESULTS.md`.

## Decision

1. **Shared tables, `tenant_id` on every row, forced RLS,** `tenant_id` first in every index, large tables hash-partitioned
   by `tenant_id`.
2. **One door to the database.** Modules never open a connection. The kernel's tenant transaction does three things,
   always in this order:
   1. Opens a transaction and sets the tenant **transaction-locally** together with a stamp equal to the transaction's
      start time (`set_config('app.tenant_id', $t, true)`, `set_config('app.tenant_at', extract(epoch from now())::text, true)`).
   2. Builds every query with an **explicit, bound `tenant_id = $t` predicate**. RLS is the second wall, not the only filter.
   3. Picks the database pool from the tenant's **placement** (shared, own schema, own database), cached in the
      app. The schema is not taken from the cache: the first statement, `tenant_ctx(tenant, write)`, reads the
      live placement after the move lock (step 4) and sets `search_path` itself, in the same round trip.
3. **Fail-closed policy.** Policies compare `tenant_id = current_tenant()`, where `current_tenant()` returns the tenant id
   only when the stamp matches the current transaction, and NULL otherwise. A session-level leftover on a pooled
   connection therefore matches no rows.
4. **Placement per tenant** (`tier`, `region`, `placement`). The top 1 % by size, and tenants that need residency, move to
   their own schema or database with a scripted copy, a short write freeze and a router switch.
   - **The freeze is a lock, not a sleep.** Every write transaction takes the tenant's advisory lock SHARED
     without waiting; the move holds it EXCLUSIVE for the delta copy and the switch. During the move, writes are
     refused at once with "busy, retry" (SQLSTATE `AP503`); none can land in the old place.
   - **Bounded transactions.** The app role has `transaction_timeout` (5 s); the delta copy starts from a mark
     taken 10 s before the bulk copy, so every write that started earlier is covered.
   - **The old copy is deleted only after** every app transaction that started before the switch has ended.
5. **Lost connections are retried by the kernel.** A pooler restart, a killed server session or a failover
   reconnects with backoff and retries the request (at most 3 times). Writes carry an idempotency key, because a
   lost connection after COMMIT leaves the outcome unknown. Busy (`AP503`) is retried after a short delay, then
   returned to the caller as a retryable error.

**Revised 21 Dec 2026 (ADR 029, platform operator):** the one door has a second mode, the **platform
transaction**, for platform tables only (operators, tenant metadata, platform values, the operator side of the audit
table). The kernel opens it like the tenant transaction, but it sets no tenant: `current_tenant()` is NULL, so every
forced-RLS tenant table answers no rows inside it. Modules still never open a connection, nothing bypasses RLS
(`BYPASSRLS` and `row_security = off` stay refused), and tenant records are read only through the tenant transaction
(an operator under a support grant included).

**Revised 22 Dec 2026 (ADR 029, suspended tenants):** `tenant_ctx` also refuses a suspended tenant (`AP404`, as for an
unknown one). `tenant_ctx_for` is the same with a flag that opens it, for the platform operator's module alone.

## Why (S1 evidence)

- RLS-only queries: Postgres estimates the RLS expression from the tenant that planned the statement first on a
  connection. A small tenant's estimate (about 1 row) was cached in the generic plan and reused for a tenant with
  1,080,000 rows in the same partition: primary-key lookups took 114 ms mean (party list 616 ms) instead of 0.3 ms.
  With the bound predicate, the planner uses the per-tenant average and the RLS check becomes a one-time filter:
  detail 0.31 ms, party list 3.8 ms, p95 under 25 ms end to end for every operation and size class.
- A `set_config(..., false)` left on a pooled connection showed tenant 1's rows to a client with no context under the
  naive policy (1 row visible); the fail-closed policy returned 0 rows.
- The first move script (freeze = placement flag + 2 s sleep for app caches) moved a 1.1 M-occurrence tenant under
  load with a 6.3 s freeze and 0 mismatched rows, but 4 writes still reached the old tables after the freeze
  started (stale caches). They were caught only because the delta copy ran after them. Hence the lock.
- With the lock (S1c), a catch-up copy before it and deletion only after older transactions end: write freeze
  2.58 s for a 1.14 M-occurrence tenant, 0 writes during the freeze or in the old place, 0 rows differ. Server-side
  context costs about 7 % throughput. A pooler restart plus killed server sessions under load: 0 failed requests.
- Forcing generic plans gave no clear gain (rounds disagreed); the default plan cache mode stays.

## Alternatives considered

- Database per tenant for all: strong isolation, heavy operations for thousands of small tenants.
- Schema per tenant for all: migration fan-out and catalog bloat.
- `plan_cache_mode = force_custom_plan`: avoids the stale estimate but adds planning on every statement and still
  depends on RLS-only estimates. Rejected.
- Connection-pinning proxies (for example AWS RDS Proxy): pin on every `set_config`, losing pooling. Rejected; use PgBouncer.

## Consequences

- The query layer must know every tenant table (generated from blueprints), so it can always add the predicate.
- Moving a tenant between placements is built and rehearsed from the start (S1 cutover script).
- Connection pooling is transaction mode; nothing may rely on session state.
- Each request does one extra primary-key read of the tenants row inside `tenant_ctx` (about 7 % throughput in S1c).

## How it is enforced or revisited

- **Build:** the database crate is visible only to the kernel. A SQL lint rejects queries on tenant tables without a
  `tenant_id` predicate, and any `set_config(..., false)` or `SET` without `LOCAL`.
- **CI:** every tenant table has `tenant_id`, RLS enabled and forced, the fail-closed policy, and a policy test. A
  skewed-data fixture (tiny and huge tenant in one partition) checks each query's generic plan uses the intended index.
  A one-connection pool test checks that a session-level leftover returns 0 rows. A move-under-load test checks
  0 writes in the old place, and a restart test checks 0 failed requests after a pooler restart.
- **Runtime:** statement stats, plans slower than 200 ms logged, p95 tracked per tenant size class.
