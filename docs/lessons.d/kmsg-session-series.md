# Findings: kmsg/session-series

Same columns as [lessons.md](../lessons.md). Lane K-MSG, row 5 (f-messages-session), part 4.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmsg-series-1 | "This and following" makes a new series, which would be announced as new sessions | A series is announced once; the new half of a split is not | kernel a_series_is_announced_once_and_a_split_is_not, server t12_golden_run; mutation kmsg-series-split | 008 | enforced |
| kmsg-series-2 | A pupil saw each session but not the series, so the message about it was refused | A pupil sees their own series, as their guardians do, and no other | same kernel test; mutation kmsg-series-own-only | 004 | enforced |
| kmsg-series-3 | Loading the series an agency already runs would announce each as new | A series is news only if it began less than a week ago, or is still to begin, and neither over nor ended | same kernel test; mutations kmsg-series-not-old, -not-over, -not-ended | 008 | enforced |
| kmsg-series-4 | Widening the reminders' right on series to every action failed no test | The reminders principal may only view a series | same kernel test; mutation kmsg-series-view-only | 004 | enforced |
| kmsg-series-5 | The limit on past names counted from the period's end, so an ended series named its pupil for months | A series is over at the first of its last local day, its period's end and its being ended (`shown_to` with `over`) | kernel a_series_that_is_over_keeps_no_name, manifest a_lookup_matches_and_shows_no_internal_field; mutations kmsg-series-name-* | 004 | enforced |
