# Contract vnext

Frozen by the merge queue from v320 or later (it numbers it when the branch lands).

## What changed

Additive (k-background-check, part 6):

- Setting `background_check.dossier` (on by default): the validation step of a tutor's onboarding is refused while their
  check is not in force (409 `individual.check_not_validated`), and so is giving a validated record to another tutor
  whose check is not. Dossiers already validated stay.
