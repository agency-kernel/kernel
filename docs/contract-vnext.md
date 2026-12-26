# Contract vnext

Frozen by the merge queue from v156 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Staff record a training from its certificate (part 4): `POST /v1/onboarding/{id}/training` answers the new dossier;
  refused as `training.no_certificate`, `training.done_already` or `training.not_for_them` (409). A person has the file
  `training_certificate`, internal.

## Who must follow

Nobody has to.
