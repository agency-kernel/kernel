# Contract vnext

Frozen by the merge queue from v78 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

New module route `POST /v1/matching/slot-check` (view on proposal): a party's live agreed slots overlapping the
slot asked, `{taken, outcome}` each.

## Who must follow

No one: an addition only (a new module route); nothing existing changes shape. Clients of the matching page may use
it.
