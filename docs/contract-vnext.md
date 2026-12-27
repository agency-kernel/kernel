# Contract vnext

Frozen by the merge queue from v277 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## Ratios of sums (ADR 025)

- `metrics.yaml` and the setting `metrics.own`: a measure may be a `ratio` of `of` over `over`, two whole numbers of
  `list.measure`; the figure keeps both sums (`part`, `whole`).
- `list.measure`: a span between two whole numbers has `unit: number`.
- `GET /v1/metrics/{entity}` gains `over` on each item; a ratio has no `unit`.
- A sum of a span between two whole numbers is an integer. A ratio whose sums are past an integer's reach has its value
  and neither `part` nor `whole`.
- Tutoring: the measure `capacity_used` of `capacity`, places taken over places offered.
- Follows: a page that shows the share of places taken.
