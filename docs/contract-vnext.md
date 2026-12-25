# Contract vnext

Frozen by the merge queue from v156 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Access: an attribute may be declared `kind: list` (a multi-select with options), which a policy reads with
  `contains` and `isEmpty`. No pack declares one yet, so no answer changes.

## Who must follow

Nobody: it only adds.
