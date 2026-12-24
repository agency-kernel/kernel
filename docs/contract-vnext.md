# Contract vnext

Frozen by the merge queue from v135 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- New `GET /v1/me/prefs` and `PUT /v1/me/prefs` (k-user-prefs): the signed-in person's own preferences, an object of
  kept keys and text values. GET answers `{}` when none is kept; PUT takes a change (`{ "<key>": "<value>" |
  null }`, each key set or removed, the others kept) and answers the whole set. Refusals: `prefs.not_kept` (a key
  that `prefs.kept` does not name, alone or with a `.<suffix>`), `prefs.bad_value` (not a text), `prefs.too_large`
  (over `prefs.max_bytes`), `access.forbidden` (acting for someone, or no `Prefs`
  grant).
- New kernel entity `Prefs` (tenant, owner) in the generated Cedar schema, permitted to its owner by the tutoring
  pack (`policies.d/prefs.cedar`).
- New registry keys `prefs.kept` (platform, pack) and `prefs.max_bytes` (int, 256 to 65536, default 4096).

## Who must follow

Nobody. Existing routes keep their shape. A client that offers light or dark, or list or cards, can keep the choice
with the person through these routes; the web shell will (k-user-prefs, the UI branch).
