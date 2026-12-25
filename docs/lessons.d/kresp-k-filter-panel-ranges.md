# Lessons of kresp/k-filter-panel-ranges

| id | What was missing | Rule | Check |
|---|---|---|---|
| kresp-k-filter-panel-ranges-1 | filter-panel@1 could not offer named ranges of a count (a matching status: « waiting » at 0 active pairs, « paired » at 1 or more): its kinds were chips, dates, presets, a picker, yes/no and text, and yes/no sends `eq` (G-PCW-19) | A panel widget over a number is the `ranges` kind: named ranges in the records API's own bounds (`from` inclusive, `to` exclusive), one pressed at a time, sent as `range` and read back from it; a range set elsewhere is reported, not guessed. The schema wants a bound on each range and `from` below `to`, the compiler refuses ranges over a date (served `relative`) or a field not served `range` | unit `filter-panel-ranges.test.ts`, e2e `filter-panel.spec.ts` "G-PCW-19" (web at 375, 768 and 1440 px, native); mutations `kresp-k-filter-panel-ranges.yaml` |
