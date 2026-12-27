# Contract vnext: the goals of an agency (k-metrics-domain)

Frozen by the merge queue from v295 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## The goals of an agency (ADR 025)

- `metrics.yaml` and the setting `metrics.own`: any measure may carry a `goal`: `{ value, warn, better: more | less }`.
- New setting `metrics.goals` (new type `metric_goals`): an agency's goal for a measure of the pack, by its id.
- `GET /v1/metrics/{entity}` gains `goal` on each item.
- Follows: a tile that shows a figure beside its goal.
