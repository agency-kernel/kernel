# Contract vnext

Frozen by the merge queue from v191 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Programmes: `roles` (a list of roles; none or empty: every member). A member in none of them gets 404 for the
  programme, does not find it in a list and reads a null label on a record that names it. Managers always see it.
- Setting `programme.limit_roles` (platform, pack, tenant): the roles a programme may be limited to; adding another is
  422 `field.not_an_option`. A blueprint names such a setting for a multi-select with `access.values_from`.

## Who must follow

Nobody: it only adds.
