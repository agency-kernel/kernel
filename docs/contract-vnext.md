# Contract vnext

Frozen by the merge queue from v285 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## The values a filter offers

- `GET /v1/records/{entity}/values?field=&find=` (new): the values a filter offers, from the rows the caller sees. New
  keys `filters.values_page_max`, `filters.values_find_min`, `filters.values_ms`; new refusals `filter.find_too_short`
  (422, `field`, `min`) and `filter.values_too_slow` (503, `field`).
- Follows: nobody.
