# Contract vnext

Frozen by the merge queue from v241 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## Fields a tenant adds: the rules of a value

- A `choice` is an `option_value` id, `choices` a list of them; a value is held to its definition's rules and choices.
- New refusal `tenant_field.too_many` (422, `max`): more fields of one entity than an agency may keep. New key
  `tenant_fields.per_entity_max`.
- `required` is asked of a person's create of a field they read there. An import, an automation and a creator who does
  not read the field go through without it.
- `/v1/history`: an entry names a changed field (`inputs`: `x.<code>` is `set` or `cleared`), never its value.
- An automation's event names a changed field in `fields` as `x.<code>`, never its value.
- Follows: nobody.
