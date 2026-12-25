# Contract vnext

Frozen by the merge queue from v92 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Manifest: `usage::uses` finds where the pack's configuration uses a field, or one value of it: screens, conditions,
  automations and cascades, matching, sources of other fields.
- Follows: nobody, no shipped caller yet.

## Corrects v139 (`source.fill`)

- `source.fill` is written by the kernel now: a new choice writes its copies in the same write, whoever sends it.
  `/v1/meta` serves `source.fill` and `source.locked`; a locked copy sent by a caller is refused
  (`field.not_creatable`, `field.not_updatable`).
