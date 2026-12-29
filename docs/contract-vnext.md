# Contract vnext

Numbered by the merge queue when the branch lands. Changed: `http.json`, `surface.txt`.

## What changed

- `GET /v1/history/{entity}/{id}/sign-ins`: `{ items: [{ at, device, os, browser }], truncated }`, newest first: when the
  record's person used the apps. Read by the roles of `people.history_roles`; 403 for whoever else reads the record.
  Empty on the record of a site the person no longer belongs to.
- Settings `people.sign_in_roles`, `people.sign_in_every_minutes`, `people.sign_in_days` (365 by default, 730 at most, 0 keeps
  none).
- A role without `view_internal` on the person that is added to `people.history_roles` reads these sign-ins too.
- Manifest: a blueprint's `history` takes `sign_ins`. The tutoring pack declares it on `individual`.

## Who must follow

- Whoever erases a person deletes their `sign_ins` too.
