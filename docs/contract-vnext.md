# Contract vnext

Frozen by the merge queue from v213 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A new route form, `POST /v1/bulk/{entity}/update` (the bulk route's `{command}` named `update`, for a table that
  declares no command of that name): each item `{ "id", "fields" }` carries the record's `version` and runs as that
  record's single update, with its access, checks and refusal codes; an emptied optional text is no value.
- A new reason, `bulk.shortened_field` (422, `field`): while the agency keeps a text short, a bulk update does not
  carry that field (change it on each record).

## Who must follow

Nobody: both are additions. A client that offers a bulk update sends each row's version as it read it, and shows
`bulk.shortened_field` as the refusal of the whole request.
