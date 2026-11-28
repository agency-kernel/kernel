# S10: cost of a database-enforced double-booking rule

Question (planning module risk 1, `docs/planning-module.md` §9): can "no two live occurrences use the same room, or the same
provider, at overlapping times, in one tenant" be enforced by the database at S1 scale, and what does it cost?
Results: [RESULTS.md](RESULTS.md).

## Designs compared

| Label | Design |
|---|---|
| A | `EXCLUDE USING gist (tenant_id WITH =, room_id WITH =, tstzrange(starts_at, ends_at) WITH &&) WHERE (status <> 'cancelled')` on the occurrence table, plus a provider occupancy table (one row per occurrence and provider) with its own `EXCLUDE` on `(tenant_id, party_id, range)` |
| B | Application check in the unit of work: per-(tenant, room) and per-(tenant, provider) advisory locks taken in sorted order, an overlap lookup on a btree `(tenant_id, room_id, starts_at)` (bounded by a 12 h maximum duration, enforced by a CHECK), then the insert |
| B-FU | The weaker variant people reach for: `SELECT ... FOR UPDATE` on the overlapping rows only, no advisory lock |
| C | No check (baseline) |

Everything is hash-partitioned by `tenant_id` (16 partitions) with forced RLS, as in S1.

## Layout

- `sql/01-schema.sql`, `02-gen.sql`, `02b-copy.sql`, `03-indexes.sql`: tables, conflict-free data, the three structures (timed).
- `sql/04-rls-funcs.sql`: RLS, booking / series / move functions per design, attempt log. `05-bench-rows.sql`: movable rows.
- `sql/06-verify.sql`: correctness checks after a contested run. `07-sizes.sql`: index and heap sizes.
- `sql/08-semantics.sql`: semantics (adjacency, cancelled, null room, self, partition rules) and the safe conflict report. Rolls back.
- `bench/`: pgbench templates (`expand.py` fills them per design, `summ.py` turns pgbench logs into p50/p95).
- `run.sh`: the driver. `up`, `setup`, `quick`, `bench <label>`, `down`.

## How it was run

The S1 data volume was copied (read only, `cp -a` into a new volume), never opened in place; a new container on the copy
holds all tables. Jobs ran through the shared runner's job slot. The S1 tables were not touched. At the end the
container and the volume copy are removed.

Data is generated, not taken from S1's rows: S1's occurrences overlap each other heavily (one-hour rows spaced about a minute
apart) and have no room, so no constraint could be built on them. The generator keeps S1's tenant shape and ids and makes each
tenant conflict-free with rooms and providers (4 / 16 / 120 rooms by size class).

## Limits of this run (read before trusting a number)

- **Scale was cut to fit a runner time cap.** Measured on 3.16 M occurrences and 3.16 M provider rows (100 small, 20 medium
  and 2 large tenants), not 20 M. The 20 M figures in RESULTS are extrapolated and marked as such.
- Short runs (8 to 15 s per measurement), one run each, on a shared machine with other jobs (load 8 to 9): treat latencies as
  orders of magnitude.
- pgbench runs on the same host through a local socket, so there is no network round trip; B's lock-hold time is therefore
  understated against a real app server (B needs more round trips than A unless it runs as one function).
