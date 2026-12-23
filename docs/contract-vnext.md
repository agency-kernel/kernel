# Contract vnext

Frozen by the merge queue from v92 or later (it numbers it when the branch lands). Changed: `surface.txt`, `http.json`.

## What changed

- Manifest: a reference field, or a list of references, may declare `source:` (ADR 035): `live` (the target states that
  may be chosen anew), `depends` (the target's `match` field against another field of the record, or against the
  caller's roles with `on: $roles`), `code` (the label column holding the target's fixed code), `search` and
  `auto_select` (presentation). Checked at load.
- Kernel: every create, update and command checks the source on the row as stored. An id the record did not hold that
  does not fit is `field.ref_not_found` (404), as an unknown one. An id it held is asked again only when a field it
  depends on changed: new refusal `field.choice_outdated` (422, `field`, `on`).
- `GET /v1/meta/{entity}`: each field has `source`, null without one: `where`, `live`, `depends`, `code`, `search`,
  `auto_select`. A dependency on roles comes as the caller's own `values`, never the map.
- Pack: `ref_item.modes` is filterable.

## Who must follow

Nobody: no field of a shipped pack declares a source yet, and `source` in the metadata is new. A pack that declares one
sends the cleared dependants with a changed parent; the form blocks do it.
