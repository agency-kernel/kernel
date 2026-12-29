# Contract vnext

Frozen by the merge queue from v329 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Manifest: a blueprint's `access` may declare `doers: { of, create, commands, fields }`: the fields that say what kind
  of record it is, and per act (its create, a command run by users, a field an update changes) the `text_list` setting
  of the roles that do it, as `role:value:value` entries. It narrows what the policies permit, never widens it.
- Settings: `occurrence.may_plan`, `occurrence.may_move` and `occurrence.may_cancel` list who plans, moves and cancels
  each kind and mode of session. By default they hold what the pack's policies let a role do; an act by a role not
  listed is refused (403), and `_can` says so. A group session takes its parts with it, whatever their kind. An agency
  whose own policies let another role do one of these also lists that role (`manager`, `remote_coordinator`).

## Who must follow

Nobody: new fields, routes and keys; a blueprint that declares none of the new keys loads and checks as before.
