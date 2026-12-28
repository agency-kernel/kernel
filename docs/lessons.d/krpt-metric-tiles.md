# Lessons of krpt/metric-tiles (row k-dashboard-measures: tiles read the declared measures)

| id | Lesson | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| krpt-metric-tiles-1 | A share of no record is not a share of 0 %, and a tile that turns a missing figure into zero reports a failure that never happened | A `kind: metric` query keeps an absent figure as null, and the tile and its caption show a dash | test/unit/metric-tiles.test.ts; mutations metric-tiles-absent-is-not-zero, metric-tiles-empty-category | 025 | open |
| krpt-metric-tiles-2 | A caption that quotes a figure in one language and not in another, or a name nobody reads, shows braces to the reader | `caption_values` names exactly the figures the caption quotes, in every language of the agency; a caption with braces and no list is refused too | test/unit/metric-tiles.test.ts; mutations metric-tiles-caption-checked, metric-tiles-share-format | 012 | open |
| krpt-metric-tiles-3 | A dashboard of eight counts used up the six queries meant for lists | A tile's own count or measure has a budget of its own, with its own limit; a tile that compares counts twice | test/unit/metric-tiles.test.ts; mutations metric-tiles-budget, metric-tiles-known-measure, metric-tiles-dimension, metric-tiles-only-tiles | 012 | open |
