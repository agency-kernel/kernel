# Contract vnext

Frozen by the merge queue from v293 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A message step of an automation may name who already did what it asks (`Notify.unless`, a list of `AlreadyDone`): rows
  of an entity that reference the step's record and hold the listed values. The Party such a row names is left out; a row
  without a `party` leaves everyone out. The run and its trail are the same either way.
- New field `occurrence.report_asked_at` (when its report was asked for).
- New config keys `report.reminder_first_minutes` (default 1440) and `report.reminder_second_minutes` (default 5760).

## Who must follow

Nobody has to. `Notify` is built in Rust only by the pack loader; a pack without `unless` is unchanged.
