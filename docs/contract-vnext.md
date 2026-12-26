# Contract vnext

Frozen by the merge queue from v227 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## Fields a tenant adds: definitions

- Blueprint: `tenant_fields: open` (a tenant may add fields to it) or `definitions` (its records are their
  definitions). A pack field may no longer be called `x`. New refusals `tenant_field.bounds`, `tenant_field.length`,
  `tenant_field.list` (422). Values are not read or written yet.
- Field format `name`: a stable key a condition can read as a member: a letter first, then lowercase letters, digits
  and single `_`, never a word CEL keeps. A definition's `code` takes it.
- Follows: a pack with a field or copied label called `x` renames it. No shipped pack has one.
