# Contract vnext

Frozen by the merge queue from v237 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Four reasons, all 422: `config.group_not_allowed {key, group, dimension}` (a group's value of a key whose
  `targets:` do not list a dimension the group conditions on), `config.group_value_not_allowed {key, group}` (a
  group's value of a `member_of` or `confirm` key), `config.too_many_groups {max}` and
  `config.too_many_group_values {group, max}` (ADR 011 amendment of 26 Dec, row k-config-groups).
- `kernel::pack_upgrade::TenantChanges` gains `groups` (name to `GroupExport {label, when, values}`), and the dry
  run reports a group's value the candidate refuses (`level: group`, `group`), and a group whose condition value or
  key the candidate no longer takes.

## Who must follow

- A console that saves groups meets the four refusals at save, publish and restore. No key of the built-in packs
  lists `targets:` yet, so no group value can be set today.
