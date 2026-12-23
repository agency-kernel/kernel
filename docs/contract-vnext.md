# Contract vnext

Frozen by the merge queue from v90 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `CommandDecl.to` is optional (`Option<String>`) and `from` defaults to empty. A command with neither moves no
  state: allowed only `module_only`, on a blueprint without a lifecycle, writing its `fields` or `set`. Load
  refuses it otherwise, naming the rule it breaks (module_only, `from` without `to`, nothing written, a blueprint
  with a lifecycle).
- Records::command on such a command writes no lifecycle field; its trail entry and write event have no `from`
  and `to`. Every other check is the same.
- The tutoring person (`individual`) declares the module-only command `onboarding_step` (fields: the five
  onboarding step dates). The dates are no longer create or update fields: a create or update naming one is 422,
  and the generic command edge answers `command.unknown`.

## Who must follow

- Rust code reading `CommandDecl.to` reads an `Option` (a module binding a command to a target state, as
  mod-reports does, treats `None` as no target).
- Clients that wrote the step dates through a create or update (none on main: the tutoring screens list them only
  as read-only computed steps) go through the onboarding module's route once it lands (K-MOD, ADR 032).
