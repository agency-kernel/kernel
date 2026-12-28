# Contract vnext

Frozen by the merge queue from v310 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- New route `GET /v1/me/client` (k-deploy-refresh): `{min_version: {web, ios, android}}`, the oldest app version the
  platform still serves on each platform, `MAJOR.MINOR.PATCH`. `0.0.0` (every version) for a platform not named. The
  caller's own answer, under their `Prefs` view: refused while acting for someone.
- New platform config key `client.min_version`: `platform=MAJOR.MINOR.PATCH` pairs (`web=2.1.0`), each platform once,
  set by platform operators only (no pack or agency value).
- A `pairs` config key may now declare a `format`: it applies to each pair's value (after `=`). New format `version`.
- Manifest `KeyDecl::role_entries()`: whether a key's entries are `role:id` (format `role_id`). Only such a key offers
  no choices in the platform and settings lists; a key with another format offers its `allowed`.

## Who must follow

Apps: read `GET /v1/me/client` and compare their own version with their platform's. An older app asks the person to
update before it goes on, without losing a form in progress (the apps' part of k-deploy-refresh). Nothing else
changes: no existing route or key is touched.
