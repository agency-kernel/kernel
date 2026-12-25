# Contract vnext

Frozen by the merge queue from v185 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Enrolment on a training platform (ADR 044, c-training-platform part 1):
  - `kernel-api` gains the module `training`: `Trainee` and the port `Training` (`enrol`, `withdraw`).
  - `manifest` gains `Manifest::training` (`training.yaml`: `TrainingPeople`, `Among`).
  - New config keys `training.enrol`, `training.groups` and `training.simulator_key` (secret), and the provider
    `training-simulator`. Nothing calls the port yet (part 2).
  - New refusal codes `training.not_connected`, `training.switched_off`, `training.no_group`, `training.refused` (409)
    and `training.unavailable` (503).

## Who must follow

Nobody has to.
