# Contract vnext

Frozen by the merge queue from v84 or later (it numbers it when the branch lands). Changed: `surface.txt`,
`http.json`.

## What changed

- Blueprints gain `create.with` (`surface.txt`: `UpdateDecl.with`, `CreateWith { entity, by }`): one-to-one
  children a client create may carry, each `{ entity, by }`, where `entity` is another generic-API entity a client
  may create and `by` its uuid `ref` to this entity, among the child's create fields and not its update fields. The
  load refuses anything else, and `update.with` (children are made at create only); no nesting, no repeat, and no
  field of the record named like the child.
- `POST /v1/records/{entity}` (and its `?dry_run=true` preview) takes each declared child's object under its entity
  name, for example `{ "name": ..., "parent_id": ..., "site_profile": { "city": ... } }`. The record and its children
  are written in one unit of work, each through the same checks as its own create (access, rules, closed fields,
  row-level security): a refusal of any write keeps none, and names its write (`params.write`: 0 the record, 1.. the
  children in order). The kernel makes the record's id and sets each child's `by`; a client that names the record's
  id, a child's id or a child's `by` is refused (`field.not_creatable`, `field`: `id`, `<child>.id` or
  `<child>.<by>`), 422. The answer is the record with each child nested under its entity name. A body without the
  child's key is the create as before.
- `/v1/meta/{entity}` gains `create_with` (`http.json`): `[{ "entity", "by" }]`, empty when the blueprint declares
  none.

## Who must follow

Nobody. A client that wants the one-step create sends the child's object under its entity name; a client that does
not keeps creating the record and then its child, as before. In the tutoring pack, `org_unit` declares
`site_profile` (by `org_unit_id`).
