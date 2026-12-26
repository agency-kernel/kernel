# Contract vnext

Frozen by the merge queue from v232 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `kernel-api` gains the module `write_check`: the port `WriteCheck` (a module's judgment of a create or a change of
  an entity), what it is given (`Written`: the entity, the row before, the row after) and how it reads
  (`WriteReads`: list, get and a setting, in the write's own transaction, as the writer or a declared principal).
  As for `inbound`, the module's own file is not frozen: only its declaration in `lib.rs` is.
- The module manifest's `provides` gains `write_checks` (entities whose writes the module judges; each must be a
  blueprint, and several modules may judge one). Optional, empty by default.
- The kernel gains `Kernel::with_write_check` and `Kernel::register_write_check` (not in the frozen surface).

## Who must follow

- Nobody has to: no module declares `write_checks` yet, and a manifest without it loads as before.
- A module that declares `write_checks` must have its host register its `WriteCheck`: while the module is on for a
  tenant, a write of a checked entity with no check registered is refused (500, fail closed).
