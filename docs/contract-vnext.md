# Contract vnext

Frozen by the merge queue (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

Refusal codes, answered only by the platform operator routes under `/v1/platform/` (ADR 029):

- `platform.value_read_at_start` (422): a platform value that running servers do not read again.
- `platform.value_secret` (422): a secret key's platform value, which stays in the host's configuration.
- `platform.no_support_role` (409), `platform.no_grant` (403), `platform.own_request` (403),
  `platform.grant_not_waiting` (409): support access (ADR 029 item 3).

No existing code, type, trait or HTTP envelope changed.

## Who must follow

Nobody has to change anything. A client of the platform routes shows the codes with the
core pack's translations (English and French). Clients of the tenant routes never receive them.
