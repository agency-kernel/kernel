# Contract vnext

Frozen by the merge queue from v284 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

Additive (ADR 047, command checks):

- `kernel_api::checks`: `CheckCall` (the check's name, entity, command, and the record before and after) and the
  trait `CommandCheck` (`handles`, `check(unit, ctx, call)`), re-exported at the crate root.
- Manifest: a blueprint command's `checks: [<module>.<check>]` (`CommandDecl.checks`), and a module's
  `provides.checks: [{ name, principal }]` (`Provides.checks`, `CheckDecl`). A command names only checks of its
  entity's module, each once; a check is named after its module and runs as a declared principal.

## Who must follow

A pack whose command declares a check needs its module's code installed by the host (`Kernel::install_checks`);
otherwise the command is refused and the server does not start (`Kernel::unhandled_checks`). Packs and modules that
declare none change nothing. HTTP: the move command can now answer 409 `occurrence.closed_day` with `{ day }`.
