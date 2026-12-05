# Contract vnext

Frozen by the merge queue from v49 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

A new reason, `availability.owner_missing` (422): creating an availability window that names neither a party nor a
programme is refused. `availability.party_id` becomes optional, and a window can name `programme_id` instead (or both).

## Who must follow

Clients that create availability windows: show the reason's text when it comes back. Readers of availability rows:
`party_id` can now be null (a programme's window). Nothing else changes; existing windows all name a party.
