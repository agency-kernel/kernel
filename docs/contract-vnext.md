# Contract vnext

Frozen by the merge queue from v209 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `POST /v1/children` (f-guardian-child) with `{ "membership_id", "entity", "fields" }` answers `{ "child", "record" }`:
  a guardian adds their own child, whose record is created as the caller (never with `actor_id`, which the kernel
  sets: `field.not_creatable`). New refusal 403 `identity.not_guardian`; 403 `identity.not_member` where the pack sets
  no `identity.child_role` (pack only; the tutoring pack sets `learner`).

## Who must follow

Nobody has to. An "add a child" form for a guardian posts the new route.
