# S10 results: database-enforced double-booking rule

Status: **partial**. Measured on 3.16 M occurrences, not 20 M, and one client count (16) instead of 16 and 32. See
"What was not measured". Setup and limits: [README.md](README.md). Raw output: `results/`.

Postgres 17.11, container with 8 CPUs and 14 GB, shared host (load 8 to 9), runs of 8 to 15 s, one run each.
Data: 122 tenants of the S1 shape (100 small, 20 medium, 2 large), 3,160,000 occurrences and 3,160,000 provider occupancy rows
per design, 16 hash partitions by `tenant_id`, forced RLS.

## 1. Partitioned tables accept the constraint (PG 17)

An `EXCLUDE USING gist` on a hash-partitioned table works if it contains the partition key with `=`:

- `(tenant_id WITH =, room_id WITH =, tstzrange(...) WITH &&)`: accepted, one index per partition.
- `(room_id WITH =, tstzrange(...) WITH &&)`: refused, `0A000 unique constraint on partitioned table must include all partitioning columns`.

Semantics checked in `sql/08-semantics.sql` (all passed): adjacent slots allowed (`[)` ranges); cancelled rows never block, and
re-activating one that now overlaps is refused; rows with no room never conflict; a row can move inside its own range; a move
onto an occupied slot is refused; a provider overlap is refused by the occupancy table; a booking in another tenant with
the same room id is independent.

## 2. Index size and build time

| | A: EXCLUDE (gist) | B: btree lookup index | C: none |
|---|---|---|---|
| Occurrences index size (3.16 M rows) | 496 MB | 116 MB | 0 |
| Provider occupancy index size (3.16 M rows) | 562 MB | 161 MB | 0 |
| Build time, occurrences | **161 s** | 1.5 s | 0 |
| Build time, provider occupancy | **244 s** | 2.1 s | 0 |
| Heap per table | 423 MB (occurrences), 308 MB (occupancy) | same | same |

The gist build is about 100 times slower than the btree and the index is 3.8 times larger (1,058 MB against 277 MB).
Constraint builds cannot run concurrently (no `CONCURRENTLY` for `ADD CONSTRAINT ... EXCLUDE`) and block writes on the table
(each partition).

**At 20 M rows (extrapolated, not measured):** 20 M / 3.16 M = 6.3. Linear scaling gives about 17 min (occurrences) and
26 min (occupancy) for A, against about 10 s and 13 s for B, and about 6.7 GB of A indexes against 1.8 GB for B. Gist builds tend to
get worse than linear once the index outgrows memory, so treat these as lower bounds. Measuring them takes about 45 to 50 min of
runner time plus about 5 min for the copy, which is more than the cap allowed. The S1 volume holds no room column, so the measurement
needs a regenerated copy anyway.

## 3. Latencies (16 clients, conflict-free; one run of 10 s each, p50 / p95 ms)

| Operation | A: EXCLUDE | B: advisory lock + check (one function) | C: no check |
|---|---|---|---|
| Insert one occurrence + one provider row | 3.01 / 5.88 (4,533 tx/s) | 10.4 / 16.6 (499 tx/s) | 2.36 / 5.14 (5,864 tx/s) |
| Series of 52 weekly rows in one transaction | 15.9 / 45.4 | 33.2 / 705 | 8.5 / 54.9 |
| Series of 500 weekly rows in one transaction | 94.7 / 239 | 38.3 / 50.0 | 47.7 / 1,637 |
| Move a slot (16 clients on 20 shared rows per tenant) | 15.2 / 249 (p99 10 s) | 13.9 / 161 (p99 9.3 s) | 9.5 / 749 (p99 3.8 s) |

Reading:

- A costs about 27 % at p50 and 14 % at p95 on single inserts, and 1.9 times C on a 52-row series (the constraint maintains
  two gist indexes per row). The 500-row series is the same order as C (the C p95 is noise).
- B's single insert is 4 to 5 times slower than A in this implementation (a plpgsql function with two advisory locks and two
  index lookups); the cause was not diagnosed (a generic plan across 16 partitions is the first suspect). B is fast on long series
  because the check is one set-based query for the whole series: 500 rows in 38 ms against 95 ms for A.
- Move numbers are dominated by 16 clients updating the same 20 rows per tenant (lock waits, p99 of seconds in all three designs,
  C included): they do not separate the designs. A cleaner move test (distinct rows per client) was not run.
- B on a real network pays more: the numbers above run the check in one function call. An application doing lock, check, insert as
  separate statements adds two round trips while holding the lock.

## 4. Correctness under concurrency (16 writers, one large tenant, deliberate collisions)

Three contested workloads, each 8 s: **exact** (10 rooms times 200 slots, the same room and the same start, one provider per
room), **part** (random start offset 0 to 59 min, so ranges overlap partly), **prov** (random rooms, 10 providers, 200 slots:
only the provider can conflict). Then a contested **series** test (4 rooms, 52 weekly rows each, start phases that cross).
After each run the tables are checked for any two live rows overlapping in the same room or for the same provider (false accepts),
and every refused attempt is checked for an accepted row that really overlaps it (false refusals).

| Workload | Design | Attempts | Accepted | Room overlaps | Provider overlaps | False refusals | Deadlock aborts |
|---|---|---|---|---|---|---|---|
| exact (2,000 keys) | A | 30,643 | 2,000 | 0 | 0 | 0 | 10 |
| exact | B | 59,639 | 2,000 | 0 | 0 | 0 | 0 |
| exact | B-FU (FOR UPDATE only) | about 50,000 | 2,009 | **9** | **9** | n/a | 0 |
| part | A | 21,772 | 1,455 | 0 | 0 | 0 | 20 |
| part | B | 45,999 | 1,503 | 0 | 0 | 0 | 0 |
| part | B-FU | about 55,000 | 1,513 | **12** | **12** | n/a | 0 |
| prov (2,000 keys) | A | 38,757 | 2,000 | 0 | 0 | 0 | 11 |
| prov | B | 35,287 | 2,000 | 0 | 0 | 0 | 0 |
| series (52 rows) | A | 2,913 | 28 series | 0 | 0 | n/a | 27 |
| series | B | 161,433 | 28 series | 0 | 0 | n/a | 0 |

(Attempts for B-FU are the pgbench transaction counts; its attempt log was written under the wrong label, so only row counts
and overlaps are verified for it. The false-refusal query is not meaningful for series, so it is not reported.)

- **A and B: zero false accepts and zero false refusals** in about 395,000 contested attempts (A 93,000, B 302,000 with the
  series test, both 16 clients). The accepted counts equal the number of distinct keys (2,000 of 2,000).
- **`SELECT ... FOR UPDATE` alone is not a check.** It locks only rows that exist; two writers inserting into an empty slot both pass.
  It accepted 9 duplicate keys (and 9 provider overlaps) in the exact test. The lock has to be on the key (advisory lock or a
  lock row), not on the rows found.
- **A aborts about 0.03 % to 0.9 % of transactions with a deadlock** (10, 20, 11 and 27 aborts): two writers each hold a room slot
  and wait for the other's provider slot. Each abort costs the 1 s `deadlock_timeout`, so the kernel must retry `40P001`. B with
  advisory locks taken in sorted order had none.
- Series under collision: the 52-row series are all-or-nothing in both designs; 28 of them won and nothing overlapped.

C (no check) was run for the same workloads but its overlap verification did not finish in the time available (the self join
has no index to use); its false accepts are therefore not counted. By construction it accepts every collision.

## 5. Read paths (S1's list and detail, 16 clients, read only, 10 s)

| | A | B | C |
|---|---|---|---|
| List p50 / p95 (ms) | 0.66 / 1.75 | 0.54 / 1.40 | 0.49 / 1.33 |
| Detail p50 / p95 (ms) | 0.87 / 2.26 | 0.70 / 1.76 | 0.66 / 1.87 |
| Requests per second | 17,785 | 21,648 | 22,223 |

The read queries use the primary key and the `(tenant_id, starts_at)` index; neither design adds an index they use. A is about
20 % slower here, most likely cache pressure from 1 GB of extra gist pages and run-to-run noise (single 10 s runs, shared host), not a
plan change. Reads were not measured at 20 M rows, nor mixed with writes (the mixed run was not executed).

## 6. Refusals without leaks

- A refusal is `23P01` (design A) or the check's `false` (B). The kernel never forwards the database message: it names the
  partition's constraint, and for a table owner it carries the other row's key values. With forced RLS and the app role, this run's
  error detail was only "Key conflicts with existing key.", but that is a database behaviour to rely on as a second wall, not a contract.
- The kernel then calls one conflict report (`conflict_report` in `sql/08-semantics.sql`) in a new transaction: it
  reads the overlapping rows of the same tenant (room and provider), lists those the caller's access residual allows (id, kind, range)
  and only **counts** the others (`hidden_count`). Tested: a caller seeing site 2 got one row and `hidden_count: 1`; a caller seeing both got two and 0; a call for
  another tenant is refused.
- The same query is the dry run (preview, live form warning, series pre-check listing every conflicting week), served by the
  gist index of A or the btree of B.
- The count of hidden conflicts is itself a small disclosure (GA17 accepts it); it can be dropped by the pack.

## What was not measured (and what it would take)

| Item | Why | Time to finish |
|---|---|---|
| 20 M row build time and index size | Regenerating 20 M rows in three designs plus two gist builds | about 55 min |
| 32 writers, mixed read/write run, edits that move a slot without row contention, C overlap counts | Cut for time | about 10 min |
| Re-run of every figure with several repetitions | Single 8 to 15 s runs on a shared host | about 30 min |
| Why B's single insert is slow | Not diagnosed | 15 min with `auto_explain` |
| Hybrid: sorted advisory locks in front of the constraint | Untested | 10 min |

## Recommendation (input to ADR 021 and the planning note)

1. **Enforce room and provider conflicts with the database constraint (A), plus an occupancy table, for every writer.** It is the only
   design that cannot be bypassed by a code path, it refused every true conflict with zero false accepts, and its write cost is
   modest (about +27 % p50 on a single insert, about 2 times on a 52-row series).
2. **Create the constraints with the table, never retrofit.** Adding it to populated data is a blocking build of minutes per few
   million rows (about 17 to 26 min at 20 M by extrapolation). Per-tenant placement moves (ADR 003) must create the
   constraint before the copy, or accept the same build on the new schema.
3. **The kernel handles `40P001` and `23P01`**: retry deadlocks (at most 3), turn `23P01` into the typed refusal, never forward the
   message. Taking the sorted advisory locks of design B before writing (the hybrid) would remove the deadlocks; it is untested.
4. **`FOR UPDATE` alone is rejected**; advisory-lock-only checks (B) are correct in this run but depend on every writer calling the check;
   keep B only as the dry-run query.
5. **Occupancy rows are written by the kernel in the same transaction** as the occurrence, and the status is mirrored on both rows
   (a CI invariant checks the two tables agree).
6. Rooms need a duration cap (12 h CHECK) only for design B; A does not.
