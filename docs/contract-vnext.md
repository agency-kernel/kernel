# Contract vnext

Frozen by the merge queue from v213 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A node entry of a tenant's `screen-overlays/1` document may carry `applies_when` (ADR 030 decision 2): who the change
  is for. A document without it reads and applies as before. In an entry, `hidden: false` and an empty list now say
  "not for this target" and are kept as written.
- `GET /v1/screen-overlays/{route}`: each element gains `targeted`, the node's entries for a target; `draft` stays the
  entry for everyone.
- `GET /v1/screens/{entity}/live` takes the target members of `/v1/screens/{entity}` (`programme`, `mode`, `platform`,
  `kind`) and answers one entry per node, settled for the caller: never `applies_when`, nor an entry for others.
- One reason, answered by the publish: `ui.overlay.ambiguous` (422, `page`, `node`).

## Who must follow

An editor of the document (the console's screens page): keep the entries that carry `applies_when` when it replaces a
node's entry for everyone. A reader of screens has nothing to do; an app that wants
changes for its platform, a mode, a programme or a kind names them in the query of the live route.
