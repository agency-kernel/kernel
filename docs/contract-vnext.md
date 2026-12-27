# Contract vnext

Frozen by the merge queue from v277 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `PUT /v1/settings/connections/{kind}`, `PUT` and `DELETE /v1/settings/secrets/{name}` take an optional `reason`
  (text), kept in the activity log. Each change of a connection or of one of its secrets has a row in `GET /v1/audit`:
  provider, `off` and the names of the changed settings, never a value; a secret's row holds a marker only.
- `DELETE /v1/settings/secrets/{name}` reads its body now: none, `null` or `{"reason": "..."}`. Any other body, which
  it ignored before, is refused (`field.unknown`, `field.wrong_type`, 422).
- New reason `secrets.value_in_reason {name}` (422): the reason of a `PUT` holds the new value itself.

## Who must follow

- The console's Connections page may send `reason`; it becomes required once the page does. The page warns beside the
  field that every reader of the log sees the words.
- A client that sends a body with that `DELETE`.
