# Contract vnext

Frozen by the merge queue from v262 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `GET /v1/occurrences/{id}/assignment` answers `{ version, parts: [{ occurrence_id, provider_id, frozen, now: [party],
  pupils: [{ party_id, because }] }], left: [party], truncated }` for an in-person group session. `provider_id` is who
  gives the part: its substitute when it has one. `because` is `planned_for`, `usual_pair`, `frequent_pair`,
  `even_load` or `closed_part` (the part changes no more and keeps its pupils). It writes nothing. 403 for whoever may
  not change the group session or does not see all of its parts. It does not look at the seats of a room.
- New settings `assignment.rules`, `assignment.frequent_sessions`, `assignment.pupils_max`, `assignment.held_states`
  and `assignment.read_max`.
- New reasons `assignment.not_a_group`, `assignment.in_person_only` and `assignment.too_large` (409).

## Who must follow

Nobody: the routes, settings and reasons are new.
