# Contract vnext

Frozen by the merge queue from v88 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `manifest`: a pack may ship `onboarding.yaml` (format `onboarding/1`, ADR 032). `Manifest` gains `onboarding: OnboardingFile` (journeys, their steps and dossier status rules), loaded with its labels checked. A pack without the file loads as before (no journeys).
- `manifest::onboarding`: the load checks of the journeys (`validate`) and the variables of their expressions (`when_env`, `status_env`). A pack whose journeys break a rule of ADR 032 no longer loads.

## Who must follow

Code that builds a `Manifest` by struct literal adds `onboarding` (`OnboardingFile::default()` for none). No route or reason changes.
