# Contract vnext

Frozen by the merge queue from v156 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A completed training opens a step (part 3): the signed entry takes `training.completed` (`person`, the key they were
  enrolled with, and `at`), refused as `training.unknown_person` (409). A person has `trained_on`, read only. New config
  key `training.steps`: the onboarding steps that wait. A step of `GET /v1/onboarding/{id}` has `needs_training`.

## Who must follow

Nobody has to.
