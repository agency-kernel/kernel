# Contract vnext

Frozen by the merge queue from v256 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

The onboarding step route (`POST /v1/onboarding/{id}/steps/{step}`) can refuse a tutor's hand-in (their charter) and
its validation with one new reason, 409 `onboarding.slot_outside_programme` (`{availability_id}`: a slot inside no
window of a chosen programme and outside the in-person hours; the id only when the caller can read the slot).

## Who must follow

A client of the step route shows the reason like the route's other refusals; `availability_id`, when given, names
the slot to change. Nothing else changes: an addition only.
