# Contract vnext

Frozen by the merge queue from v225 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

Added (ADR 045, the push gate), nothing removed or changed:

- Reason `push.not_connected` (409): the push gate has no provider to use (no `push` connection, an unknown provider, or its key not set); the row settles `dead`. An `off` connection is refused earlier, as `connection.not_on`.

## Who must follow

Nobody has to change. This reason is read on a delivery row (its failure), never answered by a route the app calls.
