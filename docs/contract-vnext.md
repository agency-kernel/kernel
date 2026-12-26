# Contract vnext

Frozen by the merge queue from v236 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## Fields a tenant adds: values

- `/v1/records/{entity}` of an entity tenants extend (`individual`, `learner`): a record a caller reads tenant fields on
  has `x`, an object of `code: value` (null without a value); otherwise no `x`. A create and an update take `x` with the
  codes they set. A `decimal` keeps 4 decimals, as text. The rules of a definition and its choices follow.
- A code that is unknown, archived or hidden from the caller is refused as `field.unknown` with `x.<code>`. New refusal
  `tenant_field.values_too_large` (422, `max`) and key `tenant_fields.values_max_bytes`.
- Follows: a client that lists every key of a record skips or shows `x`.
