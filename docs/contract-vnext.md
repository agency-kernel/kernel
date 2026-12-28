# Contract vnext

Frozen by the merge queue from v255 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `site_profile.prospection_status` moves only by the command `prospection_step` (`step`), inside the agency's setting
  `site.prospection_moves` (a list of `from:to`; the tutoring pack has eleven). Any other move is refused with 409
  `site_profile.prospection_move`. A create and an update no longer take the field (422); a new profile
  starts at `none`.
- `site_profile.prospection_started_at`, `partner_at` (first times) and `opening_delay_days` (whole days between them), to
  read, filter (the last two) and sort by.

## Who must follow

A form or import that wrote `prospection_status` runs the command instead. The rest is optional.
