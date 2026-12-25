# Contract vnext

Frozen by the merge queue (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

Refusal codes, answered only by the platform operator routes under `/v1/platform/` (ADR 029):

- `platform.operator_exists` (409), `platform.unknown_operator` (404), `platform.last_admins` (409),
  `platform.no_request` (404), `platform.no_invitation` (403): operators invited and removed (ADR 029 item 1).

No existing code, type, trait or HTTP envelope changed.

## Who must follow

Nobody has to change anything. A client of the platform routes shows the codes with the
core pack's translations (English and French). Clients of the tenant routes never receive them.
