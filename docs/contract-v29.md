# Contract v29

- **Status:** frozen by `tools/contract/bump.py` from [contract v28](contract-v28.md) (main's newest), on branch
  `kd4/memberships-edge` (lane KD4, D4 review fixes). Numbers follow landing order; on a conflict in `contracts/`,
  run `tools/contract/bump.py --redo`.
- **Frozen files:** `contracts/v29/surface.txt`; `http.json` and `http-modules.json` are v28's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: three reason codes; nothing removed or narrowed.

- `membership.self_grant` (403): a user writes a membership that names themselves (create, update, command), even
  one within their reach.
- `membership.admin_grant` (403): a user who is not a tenant-wide admin writes a membership that makes one (a role
  in `admin.roles` whose scope manages every org unit).
- `membership.children_role` (422): a membership lists children while its role is not in the new pack key
  `access.children_roles` (tutoring: `parent`).
- Memberships are on the generic records edge (list, detail, create; no update: `record.module_only`).

## Who must follow

- HTTP clients and the UI: show the three reasons with their labels. In the "add a collaborator" flow, never offer
  the signed-in user as the person, offer a tenant-wide scope for an admin role only to tenant-wide admins, and
  offer children only with a guardian role.
- Packs: list the roles that may hold children in `access.children_roles` (a membership with children on any
  other role is refused); a granter's membership needs a scope over the units it grants in.
