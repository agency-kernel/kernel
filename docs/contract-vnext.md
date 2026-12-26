# Contract vnext

Frozen by the merge queue from v220 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Routes `GET /v1/popups`, `PUT /v1/popups/draft` (body `{ version, draft }`) and `POST /v1/popups/publish` (body
  `{ version, reason }`), on `Settings`, for a tenant-wide admin: the popups an agency writes itself, in the pack's
  format with their texts, and the pack popups it switches off. Their ids are answered as `tenant.<id>`.
- A tenant table `popups`.
- `GET /v1/popups/now` answers a popup the pack marks `locked` before every other at its moment.
- A blocking popup may not be `every_time` (refused at load and at publish).

## Who must follow

A console that edits an agency's popups saves the draft with the `version` it read, then publishes it with a reason.
Nobody else: the app reads them through `GET /v1/popups/now` as before.
