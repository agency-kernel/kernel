# Contract vnext

Frozen by the merge queue from v284 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `background_check.in_force`, `next_check_at`, `remind_at`, state `run_out`: a validation holds for
  `background_check.valid_months` (12), its person is reminded `background_check.remind_days` (30) before the end and may
  then `send_next` it; the last decision holds until staff decide or the period ends (then `run_out`, and `resubmit`).
- Manifest: a command's `settings` (optional) names the tenant settings its `set` reads as `settings.<name>`.
- The end of a validation is an automation that `always_runs`, as the deletion of the document is.

## Who must follow

Nobody has to.
