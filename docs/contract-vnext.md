# Contract vnext

Frozen by the merge queue from v84 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- New reason `matching.already_held` (409, params `side`): an accept (or a group confirm) is refused when a party it pairs already holds all its places across the agency, counted tenant-wide, not only in the caller's view (ADR 022). The refusal names the side only, never the pair that holds it, so a caller learns nothing of a pair it may not see.

## Who must follow

Clients of `POST /v1/matching/proposals/{id}/accept` and `/v1/matching/group-drafts/confirm` show the reason's text; nothing else changes.
