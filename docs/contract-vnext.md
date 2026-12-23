# Contract vnext

Frozen by the merge queue from v112 or later (it numbers it when the branch lands). Changed: `http.json`.

## What changed

`GET /v1/meta/{entity}` gains `times`: `{ "zone": <the tenant's tenant.time_zone>, "both": <tenant.show_both_times> }`
(k-timezone-badge). Every reader of an entity's records gets the agency's zone and whether its pages show a reader
their own time too, without the Settings view. Additive: no key is removed or renamed.

## Who must follow

Nobody must. Clients may read `times` to show times in the agency's zone, with the reader's own time when it differs
(the S4 UI does so in a later part). A client that ignores it is unchanged.
