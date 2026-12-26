# Contract vnext

Frozen by the merge queue from v245 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Family codes (f-family-code). `POST /v1/records/{entity}/{id}/family-code` (no body) answers `{ "code", "person",
  "expires_at" }`: a 6-digit code for the record's person, for a caller who may edit the record. New refusals 422
  `identity.family_code_entity` (a table guardians do not read) and 409 `identity.family_code_no_person` (the record
  names no person yet). New config (int, ceiling): `identity.family_code_ttl_seconds` (default 7 days).

## Who must follow

Nobody has to. A staff screen may offer "family code" on a linked person's record.
