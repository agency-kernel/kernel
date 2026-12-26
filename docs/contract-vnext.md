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
- `kernel_api::targets::Targets` gains `absent: BTreeSet<Dimension>`: the dimensions the context has no value for.
  A read of a key that takes groups (a tenant key whose `targets:` list `mode`, `programme`, `audience` or
  `org_unit`) takes the value of the tenant's groups that hold, before the tenant value. It needs each of `mode`,
  `programme` and `org_unit` that the key lists set or named in `absent`, else `config.target_missing {key,
  dimension}` (422). Its `org_unit` is a unit of the tenant's own tree (`config.unknown_org_unit` otherwise), and a
  group of a unit holds for every unit under it.
- `config.ambiguous_group {key, groups}` (422): a read that finds two groups that hold and give the key different
  values fails with it, whichever is more specific.

## Who must follow

- A console that saves groups meets the four refusals at save, publish and restore. No key of the built-in packs
  lists `targets:` yet, so no group value can be set today.
- A caller of `Settings::setting_for` on a key that takes groups names each target the key lists, or puts it in
  `absent`. No key of the built-in packs lists `targets:` yet, so no read changes today. A struct literal of
  `Targets` that names every field adds `absent`; one with `..Default::default()` needs nothing.
