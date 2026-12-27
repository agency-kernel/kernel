# Contract vnext

Frozen by the merge queue from v270 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `config.weaker_than_platform {key, limit}` (422) is new. It refuses an agency, group or unit value of a key with
  `safety:` that is weaker than the platform value, at save, publish, restore and the unit setting (ADR 011
  amendment of 26 Dec, row k-config-groups).
- A read of a key with `safety:` takes the strictest of the groups that hold, the agency value, the pack's targeted
  values, the pack value and the platform value (or the default), whatever the precedence. Two groups of a safety
  key that disagree are neither refused nor a failed read.
- `config.ambiguous_group {key, groups}` names one such pair per key.

## Who must follow

Clients that save or publish settings show the new refusal. No existing request or answer changes shape.
