# Contract vnext

Frozen by the merge queue from v162 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Access closes with a person's status (k-access-end): `manifest::AccessDecl` gains `person_status:
  Option<PersonStatus>` (`{ by, field, closed, kind, roles }`), checked at load (a `User` attribute, a text field
  with options, closed values among them; a kind field whose every option lists roles of `access.role_order`, and
  every role of the order listed). When all of a person's rows of one kind hold a closed value, that kind's roles
  go and the others stay. A person left with no role gets 403 `identity.access_closed` on every call, and acting
  for them is refused (`auth.acting_for_not_allowed`). The tutoring pack closes `suspended` and `archived`; a tutor
  who is also a parent and is suspended as a tutor keeps the parent role.

## Who must follow

Nobody has to. A client shows `identity.access_closed` as "access closed: ask the agency".
