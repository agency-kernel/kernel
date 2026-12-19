# Contract vnext

Frozen by the merge queue from v67 or later (it numbers it when the branch lands). Changed: `http-modules.json`.

## What changed

Additive: the create preview's `checks` (`POST /v1/occurrences?dry_run=true`) add `classroom_id`:
`{seats, expected, fits}` (the room's capacity against its places when capped, else one), or null without a room.
Warnings only. G-PCB-5, part 2.

## Who must follow

Nobody: a client that ignores `classroom_id` reads the preview as before; the planning page may show it.
