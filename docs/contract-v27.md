# Contract v27

- **Status:** frozen by `tools/contract/bump.py` from [contract v26](contract-v26.md) (main's newest), on branch
  `feat/attendance-writes` (demo lane A1, a1-4 and G18). Numbers follow landing order; on a conflict in
  `contracts/`, run `tools/contract/bump.py --redo`.
- **Frozen files:** `contracts/v27/surface.txt`; `http.json` and `http-modules.json` are v26's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: one blueprint key, one reason code, a new column on participations; nothing removed. One behaviour opens:
the generic records edge now updates participations (it answered `record.module_only` before).

- `update.edge_fields` (blueprint, `UpdateDecl::edge_fields`, with `UpdateDecl::edge_list`): the fields a plain
  update on the generic records edge may set. Any other field of an edge update is refused `field.not_updatable`
  (422, `field`, every such field at once). Modules, webhooks and flows keep writing what `update.fields` allows.
  The entity metadata (`GET /v1/meta/{entity}`) gives the edge's list as `update_fields`. Checked at load: an update
  only, not with `module_only`, within `fields` when they are given, never empty.
- Participations (tutoring pack): `PATCH /v1/records/participation/{id}` sets `attendance`, `absence_reason` and
  `attendance_note`; presence (`joined_at`, `left_at`), the party, the session and its provider are refused there.
  Each row carries `provider_id`, the session's provider (null on rows written before this version: their provider
  neither reads nor records them until a repair fills them). The provider
  of a session reads every participation of the sessions they deliver, records their attendance and reads the staff
  note; coordinators at the site and managers as before.
- `participation.provider_not_the_session` (422): a participation written with a provider that is not its session's.
- An occurrence's `provider_id` is locked once it exists (`field.locked`, 409): no route changed it before.

## Who must follow

- HTTP clients and the UI: offer the attendance row action where the row's `_can.edit` is on, with the fields of the
  metadata's `update_fields`; show `participation.provider_not_the_session` with its label. A tutor's participation
  list now holds every participant of their sessions, not only their own row.
- Pack authors: declare `update.edge_fields` where the edge may write only part of what modules write.
