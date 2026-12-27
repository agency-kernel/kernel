# Contract vnext

Frozen by the merge queue from v245 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `GET /v1/meta/{entity}`: each field has `follows`: null, or `{ from, field, while, when, source }`, what it copies
  from a related record while `while` holds (ADR 046). A field the reader never sees is not named.
- The fields a blueprint declares in `follows` (ADR 046; none does yet) are kept by every write of either record, not
  only checked at load. Config key `forms.followers_max` (platform and pack; default 100, 1 to 1000); reason
  `form.too_many_followers` (409).
- `event.cascade` reads `follow` for a record that moved with the one it follows.

## Who must follow

Nobody has to: a write that sends another value for a field that follows is refused with `form.field_read_only`, as for
any locked field. A form that wants to show it locked reads `follows`.
