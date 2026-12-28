# Contract vnext

Frozen by the merge queue from v293 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A message step of an automation may name who already did what it asks (`Notify.unless`, a list of `AlreadyDone`): rows
  of an entity that reference the step's record and hold the listed values. The Party such a row names is left out; a row
  without a `party` leaves everyone out. The run and its trail are the same either way.
- New field `occurrence.report_asked_at` (when its report was asked for).
- New config keys `report.reminder_first_minutes` (default 1440) and `report.reminder_second_minutes` (default 5760).
- An automation may read its record's internal fields in its condition when it declares `internal`
  (`AutomationDecl.internal`): its runs and messages then reach only who may read them, and it runs no command. Its condition
  may read settings of the agency (`AutomationDecl.settings`).
- A message step of an automation may be sent once per person and record (`Notify.once`).
- New config key `report.low_rating_max` (default 2, from 1 to 5).
- `Notify.while_in` and `Notify.until` are taken by any message step, not only one with an `address`; a message that tells
  its `until` time is refused (`messaging.no_longer_due`) when the record has another one.
- New reason `messaging.ran_out` (409): a message to a record's own `address` waited past its `until` time. It is listed by
  `GET /v1/messages/failed`; `messaging.no_longer_due` no longer is.

## Who must follow

Nobody has to. `Notify` is built in Rust only by the pack loader; a pack without `unless`, `once`, `internal`
or a condition's `settings` is unchanged.
