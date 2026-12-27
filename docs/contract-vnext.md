# Contract vnext

Frozen by the merge queue from v272 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What a filter costs

- `GET /v1/filter-catalogue/{entity}/cost?field=` (new): `fine`, `slow`, `refused` or null. New keys `filters.slow_ms`,
  `filters.refused_ms` (the first below the second). New reason `filters.busy`.
- Follows: nobody.
