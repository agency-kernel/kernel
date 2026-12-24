# Contract vnext

Frozen by the merge queue from v137 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- An entry of `shown_to` may have `setting` (`ListedIn`), `from` and `until` (`TimeEdge`); the pack uses them with the
  settings `names.provider_past_days`, `names.supervisor_sees`, `names.substitute_sees` and
  `names.substitute_window_hours` (platform, pack and tenant).

## Who must follow

- No pack has to change. Code that builds a `ShownTo` sets `setting`, `from` and `until`.
