# Contract vnext

Frozen by the merge queue from v113 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

A message step can open its record in the app (k-notify-recipients, part 4 of 5).

- `Notify.link` (`AppLink`: `{ page, arg }`, `arg` defaults to `id`), the template variable type `link`, the platform
  setting `messaging.app_url` (default empty) and the reason `messaging.no_app_url` (422; `template`).
- `Action::Notify` holds its step in a `Box`, and `VarType::field_type` returns an `Option`: a link has no field type.
- People's names (f-messages-session, part 1): `Notify.names` (text variable to a label of the record) and
  `messaging.yaml` `person_names` (`PersonNames`: `entity`, `unknown`). Both optional.

## Who must follow

- No pack has to change.
- A deployment sets `messaging.app_url` before its pack uses a link.
- Code that matches on `Action::Notify` or calls `VarType::field_type` follows the new types.
