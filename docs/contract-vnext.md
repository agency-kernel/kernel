# Contract vnext

Frozen by the merge queue from v92 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `kernel-api`: `RequestCtx::principal(tenant, actor)`, the context of a declared principal (a flow cause, acting for itself).
- `manifest`: `PrincipalDecl::actor()` (the principal's stable actor id, the kernel's `automations::principal_actor`) and `Manifest::principal_ctx(tenant, id)`, which is `None` for an id the pack's `automations.yaml` does not declare. A module that must read as itself uses it; it never acts as an undeclared principal. The crate `manifest` now depends on `uuid`. No route or reason changes.

## Who must follow

TODO before review.
