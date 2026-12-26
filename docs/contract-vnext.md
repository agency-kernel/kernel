# Contract vnext

Frozen by the merge queue from v240 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A command run by users alone may name a setting in `roles_key`: only a caller who holds a role it lists may run it,
  within what the policies already allow. For anyone else it is refused and its `_can` flag is false.

## Who must follow

A pack that declares none of these keys loads and answers as before. No route changes shape.
