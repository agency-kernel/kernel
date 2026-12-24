# Contract vnext

Frozen by the merge queue from v127 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Manifest: an access attribute may be `through: { entity, on, to }` (`AttrDecl::through`, `ThroughDecl`): the people
  another entity's rows put on the record, asked by a policy as `resource.<attr> in principal`.
- Tutoring pack: a pupil, a tutor or a referent who takes part in a session or a meeting may view it (never a field
  event), so `GET /v1/occurrences` and the records edge list it for them.

## Who must follow

Nobody. An attribute without `through` loads and reads as before, and no route changes shape. A client that shows "my
sessions" lists more rows for these people.
