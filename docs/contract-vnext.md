# Contract vnext

Frozen by the merge queue from v296 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A new module route, `POST /v1/onboarding/steps/{step}` (G-PCW-53), with body `{ "ids": [<person id>...] }`. It does
  a step for several people at once. Each person is judged as the single route `POST /v1/onboarding/{id}/steps/{step}`
  would judge them, as the caller, with the same refusals. The answer is
  `{ "results": [{ "item", "id", "outcome": "ok", "status" } | { "item", "id", "outcome": "refused", "code",
  "params" }] }`, one result per id in the order sent. A hidden person reads like an id that names no one
  (`record.not_found`).
- An empty list, or more ids than `onboarding.step_max_people` (default 50, at most 200; a tenant only lowers it),
  is refused as a whole: 422 `bulk.item_count` with `{max}`.

## Who must follow

- Clients that do a step for picked people: call this route once instead of the single route per person, and read each
  result. A UI bulk bar does this with an action naming the call `onboarding.step_many`.
- Nothing else changes: the single route, its answers and its refusals are the same.
