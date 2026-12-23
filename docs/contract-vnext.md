# Contract vnext

Frozen by the merge queue from v107 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `GET /v1/metrics/{entity}` lists the measures the caller may read. `GET /v1/metrics/{entity}/{id}` answers one
  (`value`, `by`, and `part` and `whole` for a share) over the records of the caller's own list, with the list's search
  and filter parameters and `by=a,b`. Decimals are strings, as in records.
- Three more refusal codes, 422: `metric.unknown` (`metric`; also a measure of records the caller may never see),
  `metric.invalid` (`metric`, `at`) and `metric.not_a_dimension` (`metric`, `field`).

## Who must follow

Nobody. The two routes and the three codes are new; a pack that declares no measure lists none.
