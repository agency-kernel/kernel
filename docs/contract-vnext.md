# Contract vnext

Frozen by the merge queue from v203 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- HTTP: `POST /v1/people/{id}/engagement` (`starts_on`, `months`, `agreed_end_on`, `confirm`, `cancelled`) sets a tutor's commitment dates, and their
  series and pairs follow in the same unit of work: extended when they ended with the old end, cut when they run past
  the new one. Answers `ends_on`, `applied`, `items`, `blocked`, `stopped` and `cancelled`. New key
  `series.follow_engagement` (`off`, `propose` by default, `apply`): with `propose` nothing is written until `confirm`;
  `cancelled` is the number shown, refused as `series.cancels_changed` when it moved. An agreed end wins over the months.

## Who must follow

Nobody: new fields, routes and keys; a blueprint that declares none of the new keys loads and checks as before.
