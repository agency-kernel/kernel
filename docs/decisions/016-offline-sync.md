# 016. Offline sync: PowerSync by default, decided by spike

- **Status:** proposed
- **Date:** 2026-11-26

## Context

Field staff and caregivers work without signal; the mobile app must read and write offline.

## Decision

Default choice PowerSync (client SQLite, sync rules, upload queue sending writes through our own checked API). Sync rules are generated from blueprints and access scopes. Each entity declares a conflict rule: last write wins, field merge, or server decides (attendance, payments, evidence). The spike confirms Expo support, RLS compatibility, self-hosting terms and licence. Fallback: Electric for reads plus our own write queue.

## Alternatives considered

- Online-only mobile: unusable in the field.
- Own sync engine: large and risky.

## Research before the spike (26 Nov 2026)

- **Licence:** the PowerSync service and the JS/React Native SDK are Apache-2.0 (LICENSE files checked); the
  self-hosted Open Edition is free. Embedding it in a paid SaaS needs no commercial licence (to confirm by counsel).
  Electric is Apache-2.0 too.
- **RLS does not protect the read side.** PowerSync reads the WAL with a BYPASSRLS role, so the sync configuration is
  the only tenant boundary for data sent to devices. Writes still go through our Rust API, so RLS and Cedar protect them.
- It needs `wal_level=logical`, a publication and a replication slot on a **direct** connection (not through PgBouncer).
- Default limit of 1,000 buckets per client.
- React Native: `@powersync/react-native` with op-sqlite needs an Expo dev build (not Expo Go).
- Electric has no documented Expo story and no write path, so it is a weaker fallback than assumed.

## Consequences

- ~~Writes stay idempotent with client-generated ids (UUIDv7).~~ **Replay keys (amendment, k-offline-queue, 27 Dec
  2026):** the kernel refuses a client-chosen id (GA17), so a waiting write is made idempotent by its replay key
  instead: every client write (record create and update, and commands) carries a fresh random `Idempotency-Key`, kept
  with the write while it waits on the phone. The kernel's ledger (`kernel::replay`, table `command_replays`, per person,
  for `command.replay_window_minutes`) answers the same key again with the first result and writes nothing; the same
  key with another body, a one-step create's children included, is `command.replay_mismatch`; a replay is answered
  only to a caller who still sees each record. The agency lists the forms whose writes may wait (`offline.forms`), how
  long (`offline.keep_days`) and how many (`offline.queue_max`), served to the phone by `GET /v1/me/offline` with the
  key's window: a write the server may have kept is never sent again past that window.
- **Versions (amendment, planning step 3c):** every record carries a kernel `version`; a plain update, and a command
  with fields of its own, must send the version it was computed from, and the kernel refuses any other with 409
  `record.stale`. The entity's conflict rule therefore lives in the upload queue, never in the kernel: "last write
  wins" re-reads the record and resends with the current version (a second, logged write), "field merge" merges onto
  the re-read row, "server decides" reports the refusal. No writer, offline or not, can skip the check.
- **Sync streams are generated, never hand-written:** the kernel compiles them from blueprints and the same access
  scopes as Cedar, always including the tenant id from the signed token. A CI check compares, for sample users, the rows
  the sync config would send with the rows the API would return (they must be equal).
- The replication slot is monitored (retained WAL, lag) and dropped by runbook if the sync service is gone, so it can
  never fill the primary's disk.

## How it is enforced or revisited

Spike S3 success criteria (`docs/spikes.md`): tenant isolation on the device with a forged-parameter test, revocation
removes rows on next sync (time measured), 50 offline writes replayed in order with retries and one rejected write that
does not block the queue, each conflict rule, Expo dev build on iOS and Android with a 10k-row initial sync, and slot
retention under load.
