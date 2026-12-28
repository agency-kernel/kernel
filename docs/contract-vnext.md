# Contract vnext

Frozen by the merge queue from v296 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `PUT /v1/occurrences/{id}/assignment` takes `{ version, parts: [{ occurrence_id, pupils: [party] }] }`, saves that split and answers the
  new state in the shape of its `GET`; `?dry_run=true` answers `{ dry_run: true }`. A part not named keeps its pupils; a pupil
  taken out of a part and put in no other stays on the group session. 409 `record.stale` when another split was saved
  since `version`; adding or removing one participant does not change it. The refusals of the participants routes hold
  here too (`occurrence.room_too_small`, `occurrence.report_validated`, `record.duplicate`), except
  `occurrence.participant_not_a_member`: a pupil already in the group can still change part once their membership has
  ended. 409 `assignment.too_large` when the save would give the group more participations than `assignment.read_max`.
- New reasons `assignment.unknown_part`, `assignment.not_in_group` and `assignment.twice` (422).

## Who must follow

Nobody: the route and the reasons are new.
