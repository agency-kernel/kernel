# Contract vnext

Frozen by the merge queue from v88 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

Two refusal codes are added, both HTTP 403 and both answered only by the platform operator routes under
`/v1/platform/` (ADR 029):

- `platform.not_operator`: the token is valid for the operator audience, but its account is not an operator, or was
  removed. The two cases answer the same.
- `platform.not_allowed`: the operator's role does not hold the action.

No existing code, type, trait or HTTP envelope changed.

## Who must follow

Nobody has to change anything. A client of the platform routes shows the two codes with the core pack's translations
(English and French). Clients of the tenant routes never receive them.
