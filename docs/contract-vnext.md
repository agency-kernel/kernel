# Contract vnext

Frozen by the merge queue from v100 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

Additive: one route, one field in an answer, two config keys. Nothing removed or narrowed.

- `POST /v1/inbox/read-all`, body `{ "until": "<RFC 3339>" }` (optional): marks read the signed-in person's own unread
  messages sent at or before `until`, only those about a record they may still see. Answers `{ "marked", "more" }`;
  `more` says the call stopped at `messaging.inbox_scan_max` rows and may be made again. Same walls as the single mark:
  never while acting for someone, never another person's.
- `GET /v1/inbox` also answers `refresh_seconds`: when an open client should read again.
- Config, both for a tenant to set: `messaging.inbox_keep_days` (default 90, 7 to 730), after which a message is gone
  from the inbox for a list and a mark alike (the outbox row stays); `messaging.inbox_refresh_seconds` (default 30, 10
  to 600).

## Who must follow

- Nobody has to. A client that reads `refresh_seconds` shows new messages without a reload.
- A pack that wants a message to open its record names the page per entity in the inbox block's `record_pages`.
- With the default, messages older than 90 days leave the inbox at once: an agency that wants them longer sets its own
  value.
