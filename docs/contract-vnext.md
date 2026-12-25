# Contract vnext

Frozen by the merge queue from v161 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `ShownTo.over` (`OverBefore`: a last local day, its zone and a state): the other ways a record ends before the time
  in `until`.

## Who must follow

- No pack has to change: a `shown_to` without `over` reads as before.
