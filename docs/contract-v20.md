# Contract v20

Frozen by `tools/contract/bump.py` from v19. Changed: `surface.txt`.

## What changed

One new reason code, `occurrence.not_in_group_slot` (422). A session that is part of a joint session keeps the joint
session's time. A write that changes the child's times while keeping `parent_id`, or a child created at another
time, is refused with this code.

## Who must follow

- Clients and the UI: show this code's label (`reason.occurrence.not_in_group_slot`) where they show refusals. The
  fix is to move the joint session, or to move the child out of it.
