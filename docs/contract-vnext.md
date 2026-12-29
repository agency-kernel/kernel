# Contract vnext

Frozen by the merge queue from v330 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Manifest: `video` gains `seats: { field, values }`: on those records whoever has a place (or legal authority for someone
  who has one) may join. An instant named `organiser_opens_at` opens those calls
  earlier for their organisers. New key
  `occurrence.organiser_early_minutes` (15 by default).
- Behaviour: presence of an organiser or of someone with a place on a meeting is kept (it was refused). A remote collective
  meeting is `done` when an organiser or its provider and someone with a place both connected, else `missed`.

## Who must follow

Nobody: new fields, routes and keys; a blueprint that declares none of the new keys loads and checks as before.
