# Contract vnext

Frozen by the merge queue (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

Assisted access (docs/assisted-access.md) adds tenant routes: `GET` and `POST /v1/assisted-access`, `POST
/v1/assisted-access/{id}/accept`, `.../refuse` and `.../end`, and the codes `assisted.not_possible` and
`assisted.not_yours` (403), `assisted.already_asked`, `assisted.refused_recently`, `assisted.asked_often` and
`assisted.not_open` (409). The look
itself: `GET /v1/assisted-access/{id}/records/{entity}` and `.../{record}`, the list of looks `GET .../{id}/reads`, and the
code `assisted.no_look` (403).

No existing code, type, trait or HTTP envelope changed.

## Who must follow

Nobody has to change anything. A client that offers assisted access shows its codes with the core pack's translations
(English and French); every other client never receives them.
