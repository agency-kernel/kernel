# Contract vnext

Frozen by the merge queue from v165 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

`SelfView` (a blueprint's `access.self_update`) gets `module_fields`, default empty: fields the record's own person
sets themself through a module-only command alone, never through the generic edge (an onboarding acceptance, ADR
032). Such a command that sets only those and `fields` runs under the self edit's grant.

## Who must follow

Nobody: an addition only. `module_fields` defaults to empty, so every pack loads as before.
