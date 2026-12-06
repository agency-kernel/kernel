# Contract vnext

- **Status:** written by `tools/contract/bump.py` on branch `uifix/join-link` (lane UIFIX, G11), from main's newest
  version (v49); the merge queue numbers it at landing (`tools/merge-queue/renumber.py`).
- **Frozen files:** `contracts/vnext/surface.txt` and `contracts/vnext/http-modules.json`; `http.json` is
  unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

One route added, one field removed and one value narrowed.

- `GET /v1/occurrences/{id}/join` (action `view`, entity `occurrence`): `{ "join_url": text, "closes_at": rfc3339 }`,
  the session's video room link. Answered only to a participant of the session (a field of the blueprint's
  `participants`: provider, substitute, beneficiary), only inside its join window (`opens_at` .. `closes_at`, from
  `occurrence.join_window_minutes` and `occurrence.overrun_grace_minutes`), only while it is not cancelled, and
  only when it has a room. Anyone else, any other time, a cancelled session, a session without a room and an
  unknown id get the same 404 (`record.not_found`).
- Removed: `video_join_url` from the occurrence envelope (`GET /v1/occurrences`, `GET /v1/occurrences/{id}` and
  every answer that carries an occurrence). It was readable by anyone who could see the session, at any time; the
  join route is now the only way to the link.
- Narrowed: an occurrence's `data` no longer takes `video` (`{room_id, join_url}`): the generic records routes served
  it to every viewer. The room is a record of its own (`occurrence_room`), with no generic API, seen only by the
  scheduling module's flow principal; a write of `data.video` is refused (`field.schema_mismatch`).

## Who must follow

- Clients that read `video_join_url` from an occurrence ask `GET /v1/occurrences/{id}/join` instead, and offer
  "join" only when it answers 200. No client in this repository read it.
- The UI spike's join action (`link_from`) calls the new route; tenants list the video provider's host in
  `link_hosts`.
