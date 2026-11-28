# S1 results: row-level security at 1,000 tenants

Status: **passed** (26 Nov 2026). Decision record: [ADR 003](../../docs/decisions/003-tenancy-rls-placement.md).

## Setup

- Machine: laptop-class runner (i7-1355U, 12 threads, 37 GB RAM, NVMe), shared with other work; Postgres container
  limited to 8 CPUs and 14 GB. Numbers are pessimistic compared with a dedicated server.
- Postgres 17 + PgBouncer 1.24 (transaction mode, 16 server connections, protocol-level prepared statements).
- Data: 1,000 tenants (800 small × 2,000 occurrences, 190 medium × 40,000, 10 large × 1,080,000) = 20 M occurrences,
  60 M participations, 19 GB. 16 hash partitions by `tenant_id`. Seed 4 min, indexes 5.5 min, vacuum 26 s.
- Traffic: 32 workers, mix list 35 %, detail 25 %, party list 15 %, insert 8 %, update 12 %, attacks 5 %. Tenant class
  picked 40/30/30 (small/medium/large). Every returned row is checked against the expected tenant.
- Attacks (each must find nothing, change nothing or be refused): read another tenant's record by id, insert a row
  stamped with another tenant, update another tenant's record, query with no tenant context on a pooled connection,
  ask for another tenant explicitly. Attacks use RLS only (no explicit predicate) so the wall itself is tested.

## Findings

### 1. RLS-only queries get plans built for the wrong tenant (fixed)

Postgres estimates the RLS expression from the tenant that planned the statement first on a connection. A small
tenant's estimate (about 1 row) was cached in the generic plan and reused for a tenant with 1,080,000 rows in the same
partition. The plan used the `(tenant_id, starts_at)` index and filtered `id = $1` afterwards.

| Statement | RLS only (mean exec) | With `tenant_id = $t` (mean exec) |
|---|---|---|
| Detail by id | 114 ms | 0.31 ms |
| Party list | 616 ms | 3.8 ms |
| Update by id | 105 ms | 0.31 ms |

End to end (50k requests, fixed client): p95 11–24 ms for every operation and size class; 0 leaks in 1.3 M checked rows.

**Fix:** the kernel adds a bound `tenant_id = $t` to every query; RLS stays as the second wall.

### 2. A session-level tenant setting leaks through the pooler (fixed by design)

Test: one server connection; client A sets the tenant at session level (the bug), client B reads with no context.

| Policy | Rows of tenant 1 visible to client B |
|---|---|
| Naive `tenant_id = current_setting('app.tenant_id')` | 1 |
| Fail-closed `tenant_id = current_tenant()` (stamp must equal this transaction's start time) | 0 |

### 3. Query plans

Every generic plan uses an index on one partition (runtime partition pruning), no sequential scans, for small and
large tenants (`out/plans.txt`).

### 4. Isolation under load

| Run | Requests | Rows checked | Leaks | Attacks | Attack failures | Errors |
|---|---|---|---|---|---|---|
| 10 M run, S1 client, stopped at 4.09 M to switch to the optimised client | 4,088,300 | (counters only) | 0 | ~204,000 | 0 | 0 |
| 10 M run, pipelined client, pool 8, tenant move at 2 min | 10,000,000 | 259,048,204 | 0 | 499,888 | 0 | 0 |

### 10 M run, latency (pipelined client, pool 8, 32 workers, 2,618 req/s over 63.7 min)

| Operation | p50 small / medium / large (ms) | p95 small / medium / large (ms) |
|---|---|---|
| List | 7.8 / 7.8 / 7.8 | 19.8 / 19.8 / 19.8 |
| Detail | 8.3 / 8.8 / 8.9 | 20.6 / 21.3 / 21.6 |
| Party list | 9.2 / 12.7 / 14.3 | 22.1 / 27.6 / 29.9 |
| Insert | 8.7 / 8.8 / 8.7 | 21.4 / 21.4 / 21.3 |
| Update | 8.7 / 8.8 / 8.8 | 21.2 / 21.5 / 21.4 |
| Attack (RLS only, by design) | 8.6 / 11.7 / 10.5 | 22.1 / 66.1 / 340.0 |

- Tenant size barely changes latency: the explicit predicate keeps every query on the tenant's own index range.
- Attacks are slow for large tenants because they deliberately skip the explicit predicate (finding 1). The lint
  that rejects RLS-only queries also closes this as a load vector.
- One stall of about 3.5 s hit every operation at once (same max everywhere); not isolated. 10 of 253 load
  samples saw other jobs on the machine, including another spike's containers for about 4 minutes (load up to 22).
  S1c records a timeline to find such stalls.

## Optimisation round (S1b)

Changes: one network round trip per request (BEGIN, tenant context, queries and COMMIT pipelined), placement
read from an in-app cache instead of the tenants table, UUIDv7 ids, client connects to the pooler's container address
(no Docker port proxy).

Interleaved A/B on the shared machine: 5 rounds × 4 variants × 100,000 requests, variants run in turn so background
load hits all of them alike. Medians of the 5 rounds:

| Variant | Throughput | p50 | Worst p95 (any op × class) | Leaks | Errors |
|---|---|---|---|---|---|
| S1 client, pool 16 | 2,359 req/s | 10.69 ms | 29.71 ms | 0 | 0 |
| Pipelined, pool 8 | 2,695 req/s | 8.46 ms | 24.61 ms | 0 | 0 |
| **Pipelined, pool 16** | **3,107 req/s** | **7.13 ms** | **27.81 ms** | 0 | 0 |
| Pipelined, pool 32 | 3,144 req/s | 5.67 ms | 43.87 ms | 0 | 0 |

- Pipelining: +32 % throughput, −33 % p50 at the same pool size.
- Pool size: 16 server connections (2 × the database's 8 cores) is the knee. 32 adds 1 % throughput and makes the
  worst p95 58 % slower (connections queue inside Postgres instead of in the pooler).
- Database CPU per request is about 2.6 ms; statement planning is about 0.2 ms of it (tested in S1c).

## Placement cutover

Version 1 (freeze = placement flag `moving` + 2 s sleep for app caches), run 2 minutes into the 10 M run, tenant
1000 (1,109,488 occurrences, 3,328,464 participations):

| Step | Time | Traffic |
|---|---|---|
| Bulk copy + indexes + RLS on the new schema | 23.95 s | continues |
| Write freeze (sleep, delta copy, switch) | 6.29 s | writes for this tenant refused (80 busy), reads continue |
| Delete of the shared copy | 6.15 s | continues |

Data check after the switch: 0 rows differ between the old and the new place. But **4 writes reached the old
tables after the freeze started** (app caches still said "shared"). The delta copy ran after them, so nothing was
lost, by timing only. Version 2 (lock-based, below) removes the dependence on timing.

Version 2 (S1c): writers take the tenant's advisory lock SHARED without waiting inside `tenant_ctx`, the move
holds it EXCLUSIVE for the final delta copy and the switch, a catch-up copy runs before the lock, the old copy is
deleted only after older transactions end. Tenant 998 (1,141,683 occurrences, 3,425,049 participations), under
load:

| Step | Time | Traffic |
|---|---|---|
| Bulk copy + indexes + RLS | 40.5 s | continues |
| Catch-up copy (no lock) | 9.9 s | continues |
| **Write freeze (lock held: last delta + switch)** | **2.58 s** | 18 writes refused as busy, reads continue |
| Delete of the shared copy | 15.0 s | continues |

Data check: 0 rows differ, **0 writes during the freeze, 0 writes in the old place after it**, 1 write already in
the new place right after the switch. Without the catch-up pass (tenant 999) the freeze was 15.3 s.

## Robustness and cost (S1c)

Interleaved rounds on the shared machine (medians of 3 × 150,000 requests per variant):

| Test | Result |
|---|---|
| Tenant context in the database (`tenant_ctx`: move lock + live placement) vs from the app cache | 2,357 vs 2,537 req/s (−7 %, noisy: rounds ranged −11 % to +2 %). Accepted: it removes stale-cache misrouting |
| `plan_cache_mode = force_generic_plan` vs default | 2,676 vs 2,827 req/s; rounds disagree (−8 %, −12 %, +22 %). No clear gain: keep the default |
| Pooler restart + all 16 server sessions killed, under load (600,000 requests) | **0 failed requests**, 48 retried, 96 reconnect attempts, 0 leaks |

## Mistakes in the test setup (kept for honesty)

- The first smoke run overlapped with other heavy jobs on the shared machine; the busy check missed them. Fixed: the
  driver waits for an idle machine and samples foreign load during each run.
- Diagnostic tracing (auto_explain with analyze, planning stats) was left on for three S1b runs and consumed a large
  share of database CPU. Those runs were discarded and repeated.
- Docker's port proxy capped throughput at about 2,400 req/s; later runs connect to container addresses directly.
- Another spike's containers and test builds ran on the same machine during part of the 10 M run and the S1c
  context A/B (load up to 22). Interleaving keeps the comparisons fair; absolute numbers are pessimistic.
- A leftover sweep script kept running beside the A/B runs: its pool-32 run restarted the pooler several times
  (667,203 errors in that run alone, none in the A/B runs) and added background load, and it left the pool at 8,
  so the final 10 M run used pool 8, not 16. The A/B comparison stays valid (all variants saw the same load);
  absolute numbers are low. Fixed: one spike job per machine (lock file), stop by saved PID only.
