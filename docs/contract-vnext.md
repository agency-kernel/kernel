# Contract vnext

Frozen by the merge queue from v88 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Measures (ADR 025). A pack may ship `metrics.yaml` (`metrics/1`): figures over one entity's records, each with an id, a
  label, a kind (`count`, `distinct`, `sum`, `average`, `median`, `share`), a typed `filter` and the fields it may be cut
  by. A blueprint's `list` gains `measure`: the number fields, and the spans between two dates or instants, a figure may
  sum, average or take the median of.

## Who must follow

Nobody. A pack without `metrics.yaml` and a blueprint without `list.measure` load and answer as before.
