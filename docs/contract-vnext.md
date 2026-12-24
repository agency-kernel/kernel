# Contract vnext

Frozen by the merge queue from v138 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Filters: a blueprint may declare `calendar:` (one per pack); the relative spans `this_term` and `this_school_year` are
  then served in `list.spans` and accepted in a filter. Without one they are not listed.

## Who must follow

A pack that declares no `calendar:` loads and answers as before.
