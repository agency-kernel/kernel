# Contract vnext

Frozen by the merge queue from v84 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Blueprints gain `create.with` (`surface.txt`: `UpdateDecl.with`, `CreateWith { entity, by }`): one-to-one
  children a client create may carry, each `{ entity, by }`, where `entity` is another generic-API entity a client
  may create and `by` its uuid `ref` to this entity, among the child's create fields and not its update fields. The
  load refuses anything else, and `update.with` (children are made at create only); no nesting, no repeat, and no
  field of the record named like the child. In the tutoring pack, `org_unit` declares `site_profile` (by
  `org_unit_id`).
- Nothing reads the declaration yet: a create's body is checked as before. The one-step write and `/v1/meta`
  `create_with` follow in the next version.

## Who must follow

Nobody.
