# Contract vnext

Frozen by the merge queue from v233 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

The onboarding step route (`POST /v1/onboarding/{id}/steps/{step}`) can refuse a tutor's hand-in (their charter) and
its validation with two new reasons, both 409: `onboarding.availabilities_short` (`{wanted, offered}`: fewer
distinct weekly slots than the pupils wanted) and `onboarding.slots_over_read_max` (more slots than
`onboarding.hand_in_read_max`).

## Who must follow

A client of the step route shows the two reasons like the route's other refusals. Nothing else changes: an
addition only.
