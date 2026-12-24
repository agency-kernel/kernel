# Contract vnext

Frozen by the merge queue from v136 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

A new module route, `GET /v1/onboarding/{id}`: a person's onboarding dossier (`{journey, status, steps: [{id, state,
done_on, by, kind}]}`), read through the caller's view and hidden when the onboarding module is off (ADR 032).

## Who must follow

Nobody: additions only. The route is new, so no client depends on it yet.
