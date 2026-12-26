# Contract vnext

Frozen by the merge queue from v242 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `Offset.before` and `Offset.after` (a relative time's delay from an `int` key with a `min` of 0 or more; `Offset` is no longer
  `Copy`) and an optional `where` on `Trigger::RelativeTime` (values of text fields fixed at creation).
- An automation's `payload` may read a field of its record's parent (`<relation>.<field>`, a single `read: kernel`
  relation). `FlowStep::payload_types` takes the manifest.
- The settings `reminder.signup_first_minutes` (default 1440, 60 to 20160), `reminder.signup_second_minutes` (default 60, 5 to
  1440) and `reminder.signup_missed_minutes` (default 1440, 0 to 20160), for platform, pack and tenant.

## Who must follow

Nobody: the new parts are optional. Code outside the kernel that calls `FlowStep::payload_types` passes the manifest.
