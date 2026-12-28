# Contract vnext

Frozen by the merge queue from v300 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- HTTP: `POST /v1/occurrences/{id}/guests` (`first_name`, `last_name`, `phone`, `email`, `guardian_name`) saves a pupil
  without an account at a field event; answers `id`, `occurrence_id` and `keep_days`. They are read as records
  (`event_guest`, staff of the event's site only) and erased by `event_guest.erase_guest` or, on time, by the pack. New keys
  `event_guest.enabled` (off by default), `event_guest.contacts`, `event_guest.keep_days` and `event_guest.per_event_max`;
  new reasons `event_guest.*`.
- Manifest: an automation that `always_runs` runs, commands included, for a tenant with its entity's module off too, and
  its firings are not cut at `automations.fanout_max`.

## Who must follow

Nobody: new fields, routes and keys; a blueprint that declares none of the new keys loads and checks as before.
