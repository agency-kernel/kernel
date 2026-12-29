# Contract vnext

Frozen by the merge queue from v328 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Manifest: a version's `tenant:` block (`can_turn_off`, `offset` ranges by unit, `at` range, `days`) and the
  key type `flow_timing` (ADR 008 amendment of 22 Dec).
- Kernel: `automations::doc` (`AutomationsDoc`, `FlowDoc`, `Levels`) behind `GET /v1/settings/automations`, and the
  config keys `automations.off` and `automations.timing` with their refusals (`automations.not_tunable`,
  `automations.timing_out_of_range`, `automations.not_optional`) and the dry run's `upgrade.timing_out_of_range`.
- A tenant table `automation_days` (one firing per flow and local day), internal.

## Who must follow

Packs: nothing unless a version opts in with `tenant:`. The console reads `GET /v1/settings/automations` and writes
the two keys through the settings document and its drafts. No route changed shape.
