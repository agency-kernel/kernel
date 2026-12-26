# Contract vnext

Frozen by the merge queue from v255 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- HTTP: `POST /v1/pairs/{id}/sessions` (`starts_at`, `ends_at`, `title`; `?dry_run=true`): a tutor plans one session of
  their own active remote pair, with the pair's people, school and mode. New key `occurrence.provider_plans` (off by
  default). Refusals: `engagement.not_active`, `engagement.not_remote`, `engagement.staff_plan`,
  `occurrence.planned_in_past` (409) and `engagement.site_required` (422).

## Who must follow

Nobody: new fields, routes and keys; a blueprint that declares none of the new keys loads and checks as before.
