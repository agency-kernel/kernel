# Contract vnext

Frozen by the merge queue from v81 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

New module routes `POST /v1/matching/candidates` (ranked candidates, nothing written) and
`POST /v1/matching/counterparts` (one side's people whose window fits a slot, split into `unmatched` and `matched`,
with `truncated`), both view on capacity.

## Who must follow

No one: an addition only (new module routes); nothing existing changes shape. Clients of the matching page may use
them.
