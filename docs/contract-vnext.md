# Contract vnext

Frozen by the merge queue from v225 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- HTTP: a write to the report, a section, a score or the attendance of an archived session is refused
  (`occurrence.archived`, 409). A session that is part of a joint session is archived after it
  (`occurrence.joint_not_archived`, 409).

## Who must follow

Nobody: two new refusal codes, on a state no session could reach before.
