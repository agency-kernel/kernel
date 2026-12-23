# Contract vnext

Frozen by the merge queue from v100 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

A message step can reach participants, staff and referents (k-notify-recipients, parts 2 and 3 of 5; v100 has part 1).

- `RecipientSet` gains `related`, `staff` and `through` (`RelatedSet`, `StaffSet`, `ThroughSet`), beside `field` and
  `guardians_of`.
- `Notify.except_actor` is new (default false): the person whose act started the automation is left out.
- Two reasons a delivery is refused with, `messaging.recipient_not_allowed` and `messaging.already_reached` (both 409;
  `party`, `channel`).

## Who must follow

- No pack has to change. An automation's message to someone who may not view its record is refused from now on, a
  person with no membership included. The shipped pack's steps reach people who may.
