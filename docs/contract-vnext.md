# Contract vnext

Frozen by the merge queue from v92 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `manifest`: a pack may ship `onboarding.yaml` (format `onboarding/1`, ADR 032). `Manifest` gains `onboarding: OnboardingFile` (journeys, their steps and dossier status rules), loaded with its labels checked. A pack without the file loads as before (no journeys).
- `manifest::onboarding`: the load checks of the journeys (`validate`) and the variables of their expressions (`when_env`, `status_env`). A pack whose journeys break a rule of ADR 032 no longer loads.
- Reason `onboarding.no_journey` (409): a person the caller can see whom no journey of the pack is for. The onboarding module (crate `mod-onboarding`) refuses with it; its route comes with the next branch.

## Who must follow

Code that builds a `Manifest` by struct literal adds `onboarding` (`OnboardingFile::default()` for none). No route changes.
