# Contract vnext

Frozen by the merge queue from v247 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

`manifest::RelatedSet` has an optional `person` (`PersonIs`: `entity`, `by`, `where`): of the people a set finds, only
those whose own record holds one of the values listed for every field. In a pack: `related: { ..., person: { entity:
individual, by: actor_id, where: { volunteer_roles: [civic_service] } } }`. The fields are closed lists that are not
internal, the values are among their options; anything else is refused at load.

`manifest::RelatedSet` has a list `except`: uuid fields of the step's own record, whose people the set leaves out
(`except: [provider_id]`). An unknown, internal or other field is refused at load.

`manifest::RecipientSet` has a set more, `FamilyOf(FamilySet)` (`family_of: { party, except? }`): every guardian of the
Party in the field `party`, or the Party when nobody is their guardian, without the people `except` names.

## Who must follow

Nobody: the keys are optional and absent they change nothing; code that matches every `RecipientSet` takes the new one. Code that builds a `RelatedSet` literal gives
`person: None` and `except: vec![]`.
