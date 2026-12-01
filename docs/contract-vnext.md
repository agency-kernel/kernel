# Contract vnext

- **Status:** written by `tools/contract/bump.py` as the branch's next version on branch `kd6/inbox` (back office lane
  KD6, D19), on kernel main cddd8f6; the merge queue numbers it at landing (main's newest + 1).
- **Frozen files:** `contracts/vnext/surface.txt`; `http.json` and `http-modules.json` are main's newest, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: three routes on a new kernel resource, one nullable column, two config keys (`messaging.inbox_max`,
`messaging.inbox_scan_max`); nothing removed or narrowed.

- `GET /v1/inbox` (`?unread=true` keeps the unmarked ones): the signed-in person's own messages on an inbox channel
  (config `messaging.inbox_channels`, default `in_app`), sent, newest first, at most `messaging.inbox_max` (default
  100, 1 to 500). Answers `{ "items": [...], "more": bool }`. Each item: `id`, `entity` and `record_id` (what the
  message is about), `template` and `params` (the step's payload as stored when the message was queued; the client
  renders the template in the reader's language), `sent_at`, `read_at`, `read`. A message is listed only while the
  reader may view its record; one about a record they no longer see, or whose step the pack dropped, is not. The cap
  counts listed messages: the kernel keeps reading older rows (newest first, ties by id descending) until the list
  is full, none are left, or it has scanned `messaging.inbox_scan_max` of the reader's rows (default 2000, 1000 to
  20000), so hidden messages never push readable ones out. `more` is true when a readable message beyond the cap
  exists, or when the scan stopped at its bound (it then tells only that the reader has that many messages of
  their own).
- `POST /v1/inbox/{id}/read` and `/unread`: the owner's mark on one of their own messages; answers the item. Any other
  id (another person's message, another agency's, one about a record the caller does not see) is 404, as an unknown
  id. No body is read.
- Access: the kernel entity `Inbox` (attributes `tenant`, `owner`: the caller), `view` to list, `edit` to mark. The
  tutoring pack lets every person have their own (`resource.owner == principal`) and forbids it otherwise and to
  system principals. Acting for someone (`X-Acting-For`) is 403 `access.forbidden` on all three; so is any system
  cause. There is no mark-all-read route.
- Schema: `deliveries.read_at timestamptz` (migration `NEXT_inbox_read.sql`, numbered at landing; expand only).

## Who must follow

- The UI: the bell and inbox (block B11) read `/v1/inbox?unread=true` for the count (show "100+" when `more` is
  true) and `/v1/inbox` for the list, and mark with the two POSTs one message at a time; never send `X-Acting-For`
  to them.
- Other packs: no inbox until their policy set permits `view` / `edit` on `Inbox` for `resource.owner == principal`.
