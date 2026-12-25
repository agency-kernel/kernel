# Contract vnext

Frozen by the merge queue from v188 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

A new module route, `POST /v1/onboarding/{id}/steps/{step}`: one step of the dossier done today as the caller (an
acceptance by the person, a review by staff, in the journey's order), answering the new dossier; reasons
`onboarding.unknown_step` (422), `onboarding.step_kind_not_here`, `onboarding.step_done`, `onboarding.step_locked`,
`onboarding.subject_only` and `onboarding.staff_only` (409).

## Who must follow

Nobody: an addition only. The step route is new, so no client depends on it yet.
