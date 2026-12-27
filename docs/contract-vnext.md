# Contract vnext

Frozen by the merge queue from v265 or later (it numbers it when the branch lands). Changed: `http.json`.

## What changed

- `GET /v1/meta/{entity}` also returns `paging: { size, sizes, max }`: the rows a list shows on one page, the sizes a
  reader may choose (ascending) and the largest page (the smaller of `api.page_size_max` and the platform's own limit). Neither `size` nor any of `sizes` is above `max`.
- Two settings, for platform, pack and tenant: `api.page_size` (default 25, 5 to 200) and `api.page_size_choices`
  (a list of 5, 10, 15, 20, 25, 50, 75, 100, 150 and 200; default 10, 25, 50, 100; empty: no choice offered).

## Who must follow

Nobody: the member is new. A client that pages a list should read `limit` rows of `paging.size`, and never more than
`paging.max`: the server gives at most that many, so a larger page would skip rows.
