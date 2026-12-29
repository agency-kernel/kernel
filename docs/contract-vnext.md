# Contract vnext

Frozen by the merge queue from v335 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

Four new reason codes (kgap/policy-overlay-store, ADR 004 policy overlay), all 422:
- `access.overlay_kernel_action`, `access.overlay_unknown_name`, `access.overlay_no_unit`
  (params `grant`, `role`, `action`, `entity`): a grant of a tenant's policy overlay is refused, by its place in the list.
- `upgrade.access_refused` (params `cause`, `grant`, `role`, `action`, `entity`): the pack upgrade dry run finds a
  stored overlay grant the candidate refuses (finding kind `access_refused`).

## Who must follow

Clients that show reasons: the console's pack dry-run page meets the new finding kind and code; the overlay editor
(a later branch) meets the three `access.overlay_*` codes. Nothing existing changes.
