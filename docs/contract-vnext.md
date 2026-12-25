# Contract vnext

Frozen by the merge queue from v187 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `GET /v1/config/messages` (`view` on `Settings`; `locale`) and an optional `label` on a template of `messaging.yaml`.

## Who must follow

- No pack has to change: a template without a `label` is listed by its key.
