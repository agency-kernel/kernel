# Contract v14

- **Status:** frozen by `tools/contract/bump.py` from [contract v13](contract-v13.md) (main's newest: parent and
  child occurrences), on branch `fix/membership-role-ceiling`. Numbers follow landing order: renumber with
  `tools/contract/bump.py --redo` (from a full clone) if another version lands first.
- **Frozen files:** `contracts/v14/surface.txt`; `http.json` and `http-modules.json` are v13's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: one reason code, no route, envelope or type changed.

- `membership.beyond_reach` (403): a user wrote a membership (create, update or command) that no single membership of
  theirs reaches: one that ranks at least as high as its role in `access.role_order` (a new platform/pack config key,
  lowest first) and manages its org unit and every unit of its scope; checked for the row before and after the change
  (kernel `reach`, ADR 004).

## Who must follow

- Pack authors: set `access.role_order` (lowest first, each role once: a duplicate stops the kernel at load). Until a
  pack lists its roles, no user can write a membership of an unlisted role.
- HTTP clients and modules: show the label of the new code; writes within the writer's reach are unchanged.
