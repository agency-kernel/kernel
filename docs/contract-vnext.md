# Contract vnext

Frozen by the merge queue from v122 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A lookup's `shown_to` (`ShownTo`: `field` or `guardians_of`, and `role`): the target's display for the people the
  record names, unless they may create such records (ADR 004). Optional. The tutoring pack's sessions and pairs name
  the tutor to the pupil and their guardians, and the pupil to the tutor.

## Who must follow

- No pack has to change.
- Code that builds a `LookupDecl` sets `shown_to`.
