# Contract vnext

Frozen by the merge queue from v156 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A role can end (k-access-end): memberships gain `ends_at` (timestamp, null: no end). From that time on the role
  gives no right: the principal, sign-in, reach, a pair's eligibility and the guardians a message reaches read
  live rows only, at the kernel clock, with the token the person already holds. A person whose roles have all ended
  gets `identity.not_member`.
- `POST /v1/memberships/{id}/end` (body `{}`) answers `{ "record" }` with `ends_at` set to now. For a writer who
  could grant the row and reaches it; never one's own role (403 `membership.self_grant`). New refusals 409
  `membership.ended` (already ended) and 409 `membership.last_admin` (the agency's last lasting tenant-wide admin: an admin whose role is set to end does not count).
- Access closes with a person's status (k-access-end): `manifest::AccessDecl` gains `person_status:
  Option<PersonStatus>` (`{ by, field, closed, kind, roles }`), checked at load (a `User` attribute, a text field
  with options, closed values among them; a kind field whose every option lists roles of `access.role_order`, and
  every role of the order listed). When all of a person's rows of one kind hold a closed value, that kind's roles
  go and the others stay. A person left with no role gets 403 `identity.access_closed` on every call, and acting
  for them is refused (`auth.acting_for_not_allowed`). The tutoring pack closes `suspended` and `archived`; a tutor
  who is also a parent and is suspended as a tutor keeps the parent role.

## Who must follow

Nobody has to. A client listing memberships may show `ends_at` and offer the end action to coordinators. A role is
no longer taken away by deleting its row. A client shows `identity.access_closed` as "access closed: ask the agency".
