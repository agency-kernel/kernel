# Contract v21

Frozen by `tools/contract/bump.py` from v20. Changed: `surface.txt`.

## What changed

One addition, nothing removed or renamed.

- **Reason code** (`surface.txt`): `membership.too_many_children` (422, params `max`). A membership write (create,
  update or command) whose row, as it will be stored, lists more children than `records.membership_children_max`
  (a new platform/pack config key in `packs/core`, 1 to 500, default 50) is refused with it, whoever writes.
  A row already over the limit (written before it, or after a pack lowers it) is not touched, but every update and
  command of it is refused with this code until its children are trimmed to the limit (the trimming write itself
  passes, since the limit judges the row as it will be stored).

## Who must follow

- Clients writing memberships (the UI, imports): show the label `reason.membership.too_many_children` (added to
  `packs/core/i18n/en.yaml`) with its `max`, and keep a membership's children under the limit.
