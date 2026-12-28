# Contract vnext

Frozen by the merge queue from v300 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- New `GET /v1/me/offline` (Prefs, view): `{forms, keep_days, queue_max, replay_window_minutes}`, the agency's `offline.*` settings. The
  caller's own answer; refused while acting for someone.
- `POST /v1/records/{entity}` and `PATCH /v1/records/{entity}/{id}` now take `Idempotency-Key`, as commands already
  did. The same key again within `command.replay_window_minutes` answers the first result and writes nothing; a create
  replay answers 200 instead of 201. The same key with another body is 422 `command.replay_mismatch`. Keys are per
  person, and a replay is answered only to a caller who still sees the record. Without the header nothing changes.

## Who must follow

Nobody must: both are additions. A client that keeps writes to send later (k-offline-queue) sends a key with each one
and reads `GET /v1/me/offline` to know which forms may wait.
