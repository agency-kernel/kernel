# Contract vnext

Frozen by the merge queue from v110 or later (it numbers it when the branch lands). Changed: `surface.txt`, `http.json`.

## What changed

- `GET /v1/metrics/{entity}` lists the measures the caller may read. `GET /v1/metrics/{entity}/{id}` answers one
  (`value`, `by`, and `part` and `whole` for a share) over the records of the caller's own list, with the list's search
  and filter parameters and `by=a,b`. Decimals are strings, as in records.
- Three more refusal codes, 422: `metric.unknown` (`metric`; also a measure of records the caller may never see),
  `metric.invalid` (`metric`, `at`) and `metric.not_a_dimension` (`metric`, `field`).
- An agency's own measures: the setting `metrics.own` (new key type `metric_set`, at most 50), checked when saved and
  again when read. A measure's answer says `own`, and `GET /v1/meta/{entity}` gains `list.measure`: what a measure of
  the entity may sum, average or take the median of.

## Who must follow

Nobody. The routes, the codes and the setting are new, `list.measure` is an addition; a pack that declares no measure lists none.
