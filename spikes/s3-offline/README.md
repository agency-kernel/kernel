# Spike S3: offline sync with PowerSync

Status: **prepared, green on small data** (26 Nov 2026; write path fixed after review: 16 unit + 27 stack tests). Test plan: `docs/spikes.md` (S3), decision: ADR 016.
The device-level criteria (Expo dev builds, 10k rows, background resume) and the load criteria still need their run.

## What is here

| Path | What it does |
|---|---|
| `compose.yaml` | Postgres 17.11 (`wal_level=logical`, `max_slot_wal_keep_size=1GB`) holding the source database `spike` and the PowerSync bucket storage database `ps_storage`; PowerSync Open Edition service `journeyapps/powersync-service:1.29.1` (Apache-2.0). Containers `ap-s3-*`, ports on 127.0.0.1 only (57432 Postgres, 58080 PowerSync). |
| `sql/` | S1 shape (shared tables, `tenant_id` first, hash partitions, forced fail-closed RLS) plus `site_id` / `provider_id`, the access inputs (`user_roles`) and the materialized Cedar scope (`sync_scopes`, kept in step by a trigger that stands in for the kernel). Seed: 3 tenants, 180 occurrences, 360 participations, 36 parties. |
| `blueprint/tables.json` | Stand-in for the kernel blueprint: every tenant table with a sync decision, synced columns, scope kinds (from the S2 Cedar policies) and the conflict rule per field. |
| `tools/gen-sync-config.ts` | Generates the sync streams (edition 3, one stream per synced tenant table), the publication (partitions one by one) and the client SQLite schemas. Every query is `tenant_id = auth.parameter('tid') AND <col> IN (SELECT ref FROM sync_scopes WHERE user_id = auth.user_id() AND tenant_id = auth.parameter('tid') AND kind = …)`. |
| `tools/check-sync-config.ts` | CI-style check: every tenant table in the schema has a blueprint decision; each synced table is in exactly one stream; every query has the top-level token tenant predicate, a scope subquery bound to the user and tenant, no top-level `OR`, no `SELECT *`, no undeclared column, no client-controlled parameter (`subscription.` / `connection.` / `auth.parameters()`); the publication matches; committed client schemas are fresh. `test/check.test.ts` proves it fails on 12 kinds of mistakes. |
| `tools/jwt-issuer.ts` | Dev issuer: RS256 keys generated at run time in `.local/keys` (git-ignored), JWKS inlined into the rendered `.local/powersync/service.yaml`, `sign`, `revoke` (deny list). |
| `api/stub-api.ts` | Node stand-in for the Rust API write path: tenant and user from the verified token, fail-closed tenant transaction as role `app`. Reads mirror the S2 Cedar view policies (written against `user_roles`, independent of `sync_scopes`). Writes are authorized **by action** (create / edit / delete), Cedar-style: permits per role with the fields each may set, forbids first (archived is read-only), deny by default (only coordinators delete, and only occurrences); the pre-image is checked before the write and the post-image after it, so no write moves a row to another site or provider. Idempotency per (tenant, user, key) bound to a hash of the op (`409 idempotency_key_mismatch` on reuse); only final outcomes are stored, transient database errors (lock timeout, deadlock, serialization) abort the batch with 503. Per-op savepoints, conflict rules, fault injection (503 before or after commit). `POST /dev/token` exists only with `S3_DEV_TOKENS=1` (`./run.sh api`) and caps the ttl at 900 s. |
| `shared/` | Connector (upload queue handler) and UUIDv7, used by both the app and the tests. |
| `app/` | Expo SDK 58 scaffold: `@powersync/react-native` 2.4.1 on op-sqlite 18.2.5, occurrence list read from local SQLite, offline note writes through the shared connector. `npx tsc --noEmit` passes; no native build was made. |
| `test/` | Node tests with the PowerSync Node SDK (`@powersync/node` 1.3.1), one SQLite file per simulated device. |
| `run.sh` | `gen`, `up`, `seed`, `unit`, `test`, `down`, `all`, `api`, `app-check`. |

## Run

```
./run.sh all          # gen, up, seed, unit, test, down (needs Docker and Node >= 24)
./run.sh app-check    # npm install + tsc --noEmit in app/
```

## First run (26 Nov 2026, Linux Docker host, small data): 17/17 tests pass

| Criterion | Result |
|---|---|
| Generated config accepted by the service | yes: 3 streams, 6 queries, partitions via `"occurrences_p%" AS occurrences` |
| Device rows = API visibility, one tenant only | **equal** for 6 sample users (coordinators with 1 or 2 sites, tutor with the hide-archived rule, one user with roles in two tenants, both tokens); server-only column `data` never on the device; first sync 0.2-0.5 s |
| Forged input | connection params and stream subscription params naming tenant 2: **no change**; token signed by another key: 401, **0 rows**; valid token for a tenant where the user has no role: **0 rows** |
| Revocation | site scope removed: rows gone from the device in **~150 ms**; all roles removed: device empty in **~110 ms**; token revoked: sync stops only at token expiry (**18 s** with a 20 s TTL), later server rows never arrive, the app wipes with `disconnectAndClear()` |
| 50 offline writes | uploaded in ~1.4 s after reconnect with one 503 before commit and one after commit: **each op applied once, in queue order**, the retried batch answered from the idempotency table (50 replays, 0 re-applied), the out-of-scope insert rejected (403) and recorded locally without blocking the queue; no duplicate inserts |
| Conflict rules | last write wins (notes): later upload wins, both devices converge; field merge (phone on A, email on B): **both kept**; server decides (attendance set in the office while the device was offline): server value kept, API answers `kept_server`, device converges |
| Replication slot | one active `pgoutput` slot, `wal_status=reserved`, retained WAL ~0.4-0.6 MB and lag under 1 MB after 2,000 updates, disk guard 1 GB |

Findings to carry into ADR 016:

1. **Partitioned tables:** PowerSync does not support `publish_via_partition_root`; partitions are published one by one
   and streams use a trailing wildcard with an alias. The generator handles both, so moving a table to partitions is a
   blueprint flag.
2. **Scope must be a column on each synced row.** Child rows (participations) carry the scope key (`site_id`)
   denormalized; the alternative, a subquery through the parent table, is not what we generate.
3. **Revocation is data, not tokens.** Removing roles or memberships works through the replicated scope table in
   ~0.1 s. A revoked token keeps working until it expires (the service cannot see our deny list), so tokens stay short
   (minutes) and the app clears local data when the issuer refuses credentials. Rows already on the device are not
   removed by expiry alone.
4. **Field-level writes come for free:** the SDK sends only the changed columns in a PATCH, so field merge needs no
   previous-value tracking.
5. **Replays must return the original outcome.** A lost response followed by a retry must still report a rejection
   (first version answered "duplicate" and the rejection was lost; fixed).

## Not run yet (and why)

- **Expo dev build on iOS and Android, resume from background:** needs native builds (out of scope for this
  preparation; `tsc` only). Next: `npx expo prebuild` + `npx expo run:ios` / `run:android` with a dev client.
- **10k-row initial sync time and memory on a device:** needs the dev build; seed size is one SQL constant.
- **Slot retention and lag under the S1 write load; ~500 simulated clients (service CPU, memory):** needs the S1
  dataset and a load driver; only a 2,000-update burst was run here.
- **Bucket count per client** (default limit 1,000): one bucket per scope key; a coordinator with many sites needs a
  measurement.
- Writes go through a Node stub, not the Rust API; scope kinds are declared in the blueprint instead of compiled from
  Cedar residuals (S2 showed the residual shapes; the kernel compiler is not built yet).
- Licence: the service and SDKs are Apache-2.0 (LICENSE checked); counsel confirmation still open.

## Versions

Postgres `postgres:17.11` · PowerSync service `journeyapps/powersync-service:1.29.1` · `@powersync/node` 1.3.1 ·
`@powersync/common` 2.5.0 · `better-sqlite3` 13.2.0 · `pg` 8.23.1 · `yaml` 2.9.1 · TypeScript 6.0.3 · Node 24 ·
Expo 58.0.26 · React Native 0.88.1 · React 19.3.0 · `@powersync/react-native` 2.4.1 · `@powersync/react` 2.2.1 ·
`@op-engineering/op-sqlite` 18.2.5.
