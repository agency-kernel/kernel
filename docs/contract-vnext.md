# Contract vnext

Frozen by the merge queue from v88 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Manifest: `CascadeDecl` (a blueprint's `cascades`) gains `inputs` (fixed inputs of `run`), `clear` (with `command`:
  nullable fields of the related records to empty), `when` (CEL over the related `record` and `now`) and `run_as` (a
  declared principal the related writes run as, judged by its policies only and skipped for a tenant with the related
  entity's module off).
- Automations: record events carry `event.cascade` (`<entity>.<command>`) when a command's cascade made the write.
- Tutoring pack: ending a pair (`engagement.end_pair`) cancels its sessions to come, gives the provider's place back
  (`capacity.release_places`, run by the pack only) and clears both people's follow-up manager.

## Who must follow

Nobody. A blueprint that declares none of the new keys loads and runs as before, and no route changes shape. A client
that shows a pair's sessions reads them again after `end_pair`.
